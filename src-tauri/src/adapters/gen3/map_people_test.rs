use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde_json::{json, Value};

use crate::adapters::gba_platform::GbaPlatformAdapter;
use crate::adapters::gen3::events::resolve_object_events;
use crate::adapters::gen3::events::tests::write_ptr;
use crate::adapters::gen3::map_look::tests::{
    changed, put16, ship, BYSTANDER_SPRITE, EVENTS, FIGHTS, FIGHTS_ALL_WAYS, GRID, HEIGHT,
    MAX_SIGHT, RUNTIME_SPRITES_FROM, SPRITE_COUNT, WIDTH,
};
use crate::adapters::gen3::map_names::tests::{BYSTANDER, FIGHTER, HOLD_PERSON};
use crate::adapters::gen3_engine::tests::{retail_emerald, ROM_VERIFICATIONS};
use crate::adapters::gen3_engine::{Gen3Adapter, SignatureCheck};
use crate::runtime::preview::preview_tests::{check_against_saving, Studio};
use crate::sdk::{
    AdapterError, BaseProvenance, BytePatch, EntityRecord, EntitySchema, FieldDescriptor,
    FieldLimit, FieldType, FieldValue, GameAdapter, PlatformAdapter, SchemaOperation, StagedEdit,
};
use FieldValue::{EntityRef, Pointer, U16, U8};

/// The fighter stands at 3 across and 2 down, and the bystander at 5 and 1.
pub(super) const THE_FIGHTER: &str = "0:0:0";
pub(super) const THE_BYSTANDER: &str = "0:0:1";
/// The fighter's id once map 0:1 borrows map 0:0's people.
const BORROWED: &str = "0:1:0";
const FULL: (u8, u8) = (WIDTH as u8, HEIGHT as u8);

fn edit(id: &str, changes: &[(&str, FieldValue)]) -> StagedEdit {
    let changes = changes.iter().cloned();
    StagedEdit {
        schema_id: "map_events".into(),
        id: id.into(),
        changes: changes.map(|(f, v)| (f.to_owned(), v)).collect(),
    }
}

/// `rom` may be an edited copy of the ship.
fn stage(
    rom: &[u8],
    adapter: &Gen3Adapter,
    id: &str,
    changes: &[(&str, FieldValue)],
) -> Result<Vec<BytePatch>, AdapterError> {
    let (base, original) = ship();
    let base = BaseProvenance {
        sha256: &original.profile().base_sha256,
        rom: &base,
    };
    adapter.stage_edit_with_base(rom, &edit(id, changes), Some(base))
}

/// The field a refusal names, and why.
fn refusal(answer: Result<Vec<BytePatch>, AdapterError>) -> (String, String) {
    match answer {
        Err(AdapterError::ConstraintViolation { field, message }) => (field, message),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn refused(field: &str, message: &str) -> (String, String) {
    (field.into(), message.into())
}

fn apply(rom: &mut [u8], patches: &[BytePatch]) {
    for patch in patches {
        rom[patch.offset..patch.offset + patch.bytes.len()].copy_from_slice(&patch.bytes);
    }
}

fn bytes_of(patches: &[BytePatch]) -> BTreeSet<usize> {
    let covered = |p: &BytePatch| p.offset..p.offset + p.bytes.len();
    patches.iter().flat_map(covered).collect()
}

fn read(rom: &[u8], adapter: &Gen3Adapter, id: &str) -> EntityRecord {
    let read = adapter.read_entity(rom, "map_events", &id.into());
    read.expect("read a person")
}

fn limits(rom: &[u8], adapter: &Gen3Adapter, id: &str) -> BTreeMap<String, FieldLimit> {
    let view = adapter.view_entity(rom, "map_events", &id.into());
    view.expect("view a person").limits
}

fn people(adapter: &Gen3Adapter) -> &EntitySchema {
    let mut schemas = adapter.schemas().iter();
    schemas.find(|s| s.id == "map_events").expect("schema")
}

#[test]
fn moving_changes_only_the_four_place_bytes() {
    let (rom, adapter) = ship();
    let place = FIGHTER + 4..FIGHTER + 8;
    let moved = [("x", U16(5)), ("y", U16(3))];
    let patches = stage(&rom, &adapter, THE_FIGHTER, &moved).expect("move");
    assert_eq!(bytes_of(&patches), place.clone().collect());

    let mut after = rom.clone();
    apply(&mut after, &patches);
    assert_eq!(after[place], [5, 0, 3, 0]);
    let record = read(&after, &adapter, THE_FIGHTER);
    assert_eq!(
        (&record.fields["x"], &record.fields["y"]),
        (&U16(5), &U16(3))
    );
    let bystander = |rom| read(rom, &adapter, THE_BYSTANDER);
    assert_eq!(bystander(&after), bystander(&rom));

    for (field, at) in [("x", BYSTANDER + 4), ("y", BYSTANDER + 6)] {
        let patches = stage(&rom, &adapter, THE_BYSTANDER, &[(field, U16(0))]);
        let patches = patches.expect("move one way");
        assert_eq!(bytes_of(&patches), (at..at + 2).collect(), "{field}");
    }
}

#[test]
fn moving_keeps_the_game_verified() {
    let (rom, adapter) = ship();
    let moved = [("x", U16(0)), ("y", U16(0))];
    let mut after = rom.clone();
    let patches = stage(&rom, &adapter, THE_FIGHTER, &moved).expect("move");
    apply(&mut after, &patches);
    let header = GbaPlatformAdapter::new().probe_header(&after);
    let base = BaseProvenance {
        sha256: &adapter.profile().base_sha256,
        rom: &rom,
    };
    let matched = adapter.match_rom_with_base(&header.expect("probe"), &after, Some(base));
    assert!(matched.is_matched(), "{matched:?}");
}

#[test]
fn nobody_can_leave_the_map() {
    let (rom, adapter) = ship();
    let limits = limits(&rom, &adapter, THE_FIGHTER);
    for (field, side) in [("x", WIDTH), ("y", HEIGHT)] {
        let last = side - 1;
        assert_eq!(limits[field].min, Some(0));
        assert_eq!(limits[field].max, Some(last.into()));
        for inside in [0, last] {
            assert!(stage(&rom, &adapter, THE_FIGHTER, &[(field, U16(inside))]).is_ok());
        }
        for outside in [side, u16::MAX] {
            let answer = stage(&rom, &adapter, THE_FIGHTER, &[(field, U16(outside))]);
            let why = format!("must be 0 to {last}");
            assert_eq!(refusal(answer), refused(field, &why));
        }
    }
}

#[test]
fn someone_already_outside_is_only_checked_when_they_move() {
    let (mut rom, adapter) = ship();
    put16(&mut rom, FIGHTER + 4, WIDTH + 9);
    assert_eq!(
        read(&rom, &adapter, THE_FIGHTER).fields["x"],
        U16(WIDTH + 9)
    );
    let answer = |changes: &[(&str, FieldValue)]| stage(&rom, &adapter, THE_FIGHTER, changes);
    assert!(answer(&[("trainer_range", U16(1))]).is_ok());
    assert!(answer(&[("x", U16(WIDTH + 9)), ("y", U16(0))]).is_ok());
    assert!(answer(&[("x", U16(0))]).is_ok());
    let further = answer(&[("x", U16(WIDTH + 8))]);
    assert_eq!(refusal(further), refused("x", "must be 0 to 7"));
}

#[test]
fn sees_is_limited_and_only_for_fighters() {
    let (mut rom, adapter) = ship();
    let sees = |rom: &[u8], id, squares| {
        let changes = [("trainer_range", U16(squares))];
        stage(rom, &adapter, id, &changes)
    };
    for fights in [FIGHTS, FIGHTS_ALL_WAYS] {
        put16(&mut rom, FIGHTER + 0x0C, fights);
        let held = &read(&rom, &adapter, THE_FIGHTER).fields["trainer_range"];
        assert_eq!(held, &U16(4));
        for squares in [0, 2, MAX_SIGHT] {
            let patches = sees(&rom, THE_FIGHTER, squares).expect("change sight");
            let bytes = squares.to_le_bytes().to_vec();
            let offset = FIGHTER + 0x0E;
            assert_eq!(patches, [BytePatch { offset, bytes }]);
        }
        let too_far = refusal(sees(&rom, THE_FIGHTER, MAX_SIGHT + 1));
        assert_eq!(too_far, refused("trainer_range", "must be 0 to 4"));
    }

    let nobody = refused("trainer_range", "only someone who fights on sight has this");
    assert_eq!(refusal(sees(&rom, THE_BYSTANDER, 1)), nobody);
    for peaceful in [0, FIGHTS - 1, FIGHTS_ALL_WAYS + 1] {
        put16(&mut rom, FIGHTER + 0x0C, peaceful);
        let record = read(&rom, &adapter, THE_FIGHTER);
        assert!(!record.fields.contains_key("trainer_range"));
        for squares in [1, 4] {
            assert_eq!(refusal(sees(&rom, THE_FIGHTER, squares)), nobody);
        }
    }
}

#[test]
fn a_sprite_picked_while_running_cannot_be_changed() {
    let (mut rom, adapter) = ship();
    let why = "The game picks this while running";
    for sprite in [RUNTIME_SPRITES_FROM, u8::MAX] {
        rom[FIGHTER + 1] = sprite;
        let limit = FieldLimit {
            min: Some(sprite.into()),
            max: Some(sprite.into()),
            reason: Some(why.into()),
        };
        assert_eq!(limits(&rom, &adapter, THE_FIGHTER)["graphics_id"], limit);
        for look in [7, sprite ^ 1] {
            let answer = stage(&rom, &adapter, THE_FIGHTER, &[("graphics_id", U8(look))]);
            assert_eq!(refusal(answer), refused("graphics_id", why));
        }
        assert!(stage(&rom, &adapter, THE_FIGHTER, &[("x", U16(0))]).is_ok());
        let kept = [("graphics_id", U8(sprite)), ("x", U16(0))];
        let mut after = rom.clone();
        let patches = stage(&rom, &adapter, THE_FIGHTER, &kept).expect("a move that keeps it");
        apply(&mut after, &patches);
        let after = read(&after, &adapter, THE_FIGHTER).fields;
        assert_eq!((&after["graphics_id"], &after["x"]), (&U8(sprite), &U16(0)));
    }
    rom[FIGHTER + 1] = RUNTIME_SPRITES_FROM - 1;
    assert!(!limits(&rom, &adapter, THE_FIGHTER).contains_key("graphics_id"));
    assert!(stage(&rom, &adapter, THE_FIGHTER, &[("graphics_id", U8(7))]).is_ok());
}

#[test]
fn a_look_must_be_a_sprite_the_game_has() {
    let (rom, adapter) = ship();
    let count = u8::try_from(SPRITE_COUNT).expect("count");
    let from = |first: Option<u8>| {
        changed(|p| {
            let events = p.tables.map_events.as_mut().expect("events");
            events.runtime_sprites_from = first;
        })
        .expect("load")
    };
    // The first number out of reach is where the game starts picking, or else the set's end.
    for (adapter, end) in [
        (&adapter, RUNTIME_SPRITES_FROM),
        (&from(Some(count + 9)), count),
        (&from(None), count),
    ] {
        let look = |sprite| stage(&rom, adapter, THE_FIGHTER, &[("graphics_id", U8(sprite))]);
        for sprite in [0, end - 1] {
            let patches = look(sprite).expect("change the look");
            let bytes = vec![sprite];
            let offset = FIGHTER + 1;
            assert_eq!(patches, [BytePatch { offset, bytes }]);
        }
        let why = format!("must be 0 to {}", end - 1);
        for sprite in [end, u8::MAX] {
            assert_eq!(refusal(look(sprite)), refused("graphics_id", &why));
        }
    }
}

#[test]
fn a_sprite_that_cannot_be_drawn_can_still_be_chosen() {
    let (mut rom, adapter) = ship();
    put16(&mut rom, BYSTANDER_SPRITE + 2, 99);
    assert!(adapter.picture(&rom, "crew", 3).is_err());
    assert!(stage(&rom, &adapter, THE_FIGHTER, &[("graphics_id", U8(3))]).is_ok());
}

#[test]
fn a_game_whose_sprites_are_unknown_keeps_every_look() {
    let (rom, _) = ship();
    let adapter = changed(|p| {
        let events = p.tables.map_events.as_mut().expect("events");
        events.sprite_picture = None;
    });
    let adapter = adapter.expect("load");
    let answer = stage(&rom, &adapter, THE_FIGHTER, &[("graphics_id", U8(3))]);
    assert_eq!(refusal(answer), refused("graphics_id", "can't be changed"));
}

#[test]
fn a_person_has_four_values_to_change_and_the_rest_are_technical() {
    let (_, adapter) = ship();
    let schema = people(&adapter);
    assert_eq!(schema.operations, [SchemaOperation::Update]);
    let (open, closed) = schema.fields.split_at(4);
    let shown = open.iter().map(|f| {
        assert!(!f.constraints.readonly && !f.display.technical);
        assert_eq!(f.display.group.as_deref(), Some("On the map"));
        (&*f.name, &*f.label, f.constraints.min, f.constraints.max)
    });
    let shown: Vec<_> = shown.collect();
    let last_look = i64::from(RUNTIME_SPRITES_FROM) - 1;
    assert_eq!(
        shown,
        [
            ("graphics_id", "Look", Some(0), Some(last_look)),
            ("x", "Across", Some(0), None),
            ("y", "Down", Some(0), None),
            ("trainer_range", "Sees", Some(0), Some(MAX_SIGHT.into())),
        ]
    );
    assert_eq!(open[0].display.names.as_deref(), Some("crew_looks"));
    assert_eq!(open[0].display.picture.as_deref(), Some("crew"));
    let is_closed = |f: &FieldDescriptor| f.constraints.readonly && f.display.technical;
    assert!(closed.iter().all(is_closed));
    let link = closed.iter().find(|f| f.name == "linked_trainer");
    let target_schema = "trainers".into();
    assert_eq!(
        link.expect("link").field_type,
        FieldType::EntityRef { target_schema }
    );
}

#[test]
fn other_values_stay_read_only() {
    let (rom, adapter) = ship();
    let record = read(&rom, &adapter, THE_FIGHTER);
    assert_eq!(record.fields["linked_trainer"], EntityRef("1".into()));
    let closed = people(&adapter).fields.iter().skip(4);
    let closed: Vec<_> = closed.map(|f| &*f.name).collect();
    assert!(["script_ptr", "movement_type"]
        .iter()
        .all(|f| closed.contains(f)));
    for field in closed {
        // Its own value, so only being read-only can be the reason.
        let value = record.fields[field].clone();
        let answer = stage(&rom, &adapter, THE_FIGHTER, &[(field, value)]);
        assert_eq!(refusal(answer), refused(field, "can't be changed"));
    }
    let both = [("x", U16(0)), ("script_ptr", Pointer(0))];
    assert!(stage(&rom, &adapter, THE_FIGHTER, &both).is_err());

    let unknown = stage(&rom, &adapter, THE_FIGHTER, &[("nope", U8(1))]);
    assert!(matches!(unknown, Err(AdapterError::UnknownField { .. })));
    let wrong_kind = stage(&rom, &adapter, THE_FIGHTER, &[("x", U8(1))]);
    let expected = "u16";
    assert_eq!(
        wrong_kind,
        Err(AdapterError::TypeMismatch {
            field: "x".into(),
            expected
        })
    );
    let nothing = refusal(stage(&rom, &adapter, THE_FIGHTER, &[]));
    assert_eq!(nothing, refused("*", "There is nothing to change"));
}

#[test]
fn a_person_has_one_id() {
    let (rom, adapter) = ship();
    for id in ["0:0:00", "0:0:+0", "00:0:0", "0:0:2", "0:0", "0:3:0"] {
        let answer = stage(&rom, &adapter, id, &[("x", U16(0))]);
        assert!(
            matches!(answer, Err(AdapterError::UnknownEntity { .. })),
            "{id}"
        );
        let read = adapter.read_entity(&rom, "map_events", &id.into());
        assert!(read.is_err(), "{id}");
    }
}

#[test]
fn a_move_cannot_change_what_recognises_the_game() {
    let (rom, _) = ship();
    let adapter = changed(|p| {
        p.signatures.checks.push(SignatureCheck {
            name: "stands_here".into(),
            offset: FIGHTER + 6,
            expected_hex: "0200".into(),
        });
    });
    let adapter = adapter.expect("load");
    let answer = stage(&rom, &adapter, THE_FIGHTER, &[("y", U16(3))]);
    let why = "would overwrite a part Cartridge uses to recognise the game";
    assert_eq!(refusal(answer), refused("y", why));
    assert!(stage(&rom, &adapter, THE_FIGHTER, &[("x", U16(4))]).is_ok());
}

async fn studio(label: &str) -> Studio {
    let (rom, adapter) = ship();
    Studio::open(label, &rom, Arc::new(adapter)).await
}

pub(super) fn person(id: &str, fields: Value) -> Value {
    json!({"schema_id": "map_events", "entity_id": id, "fields": fields})
}

fn moved_to(x: u16, y: u16) -> Value {
    json!({"x": U16(x), "y": U16(y)})
}

/// Map 0:1 with squares of its own and map 0:0's people. Sizes are across and down.
pub(super) fn borrowing(lender: (u8, u8), borrower: (u8, u8)) -> (Vec<u8>, Gen3Adapter) {
    let (mut rom, adapter) = ship();
    let (header, lent, layout) = (0x1340, 0x0640, 0x1900);
    rom.copy_within(lent..lent + 0x18, layout);
    (rom[lent], rom[lent + 4]) = lender;
    (rom[layout], rom[layout + 4]) = borrower;
    write_ptr(&mut rom, layout + 0x0C, GRID);
    write_ptr(&mut rom, header, layout);
    write_ptr(&mut rom, header + 4, EVENTS);
    let mut profile = adapter.profile().clone();
    let probed = GbaPlatformAdapter::new().probe_header(&rom);
    profile.base_sha256 = probed.expect("probe").sha256;
    let adapter = Gen3Adapter::from_profile(profile).expect("load");
    (rom, adapter)
}

#[test]
fn nobody_moves_on_a_map_whose_size_cannot_be_read() {
    let (rom, adapter) = borrowing(FULL, (0, 2));
    assert!(limits(&rom, &adapter, BORROWED).is_empty());
    let answer = |field, value| adapter.stage_edit(&rom, &edit(BORROWED, &[(field, value)]));
    let why = "can't be changed, as this map's size can't be read";
    assert_eq!(refusal(answer("x", U16(0))), refused("x", why));
    assert!(answer("graphics_id", U8(3)).is_ok());
}

#[tokio::test]
async fn a_small_map_that_borrows_people_lets_them_be_changed() {
    let (rom, adapter) = borrowing(FULL, (2, 2));
    let studio = Studio::open("people-borrowed", &rom, Arc::new(adapter)).await;

    let shown = async |fields: Value| {
        let preview = studio.preview(json!([person(BORROWED, fields)])).await;
        preview["records"][0].clone()
    };
    let look = shown(json!({"graphics_id": U8(3), "x": U16(3)})).await;
    assert_eq!(look["error"], Value::Null);
    let kept = &look["after"]["record"]["fields"];
    assert_eq!(
        (&kept["x"]["value"], &kept["y"]["value"]),
        (&json!(3), &json!(2))
    );
    assert_eq!(shown(moved_to(1, 1)).await["error"], Value::Null);
    let outside = shown(json!({"x": U16(2)})).await;
    assert_eq!(outside["error"], "Across: must be 0 to 1");

    let sight = person(BORROWED, json!({"trainer_range": U16(1)}));
    studio.save(0, json!([sight])).await;
}

#[tokio::test]
async fn a_move_and_a_trainer_change_save_as_one_version_or_not_at_all() {
    let studio = studio("people-together").await;
    let edits = |level: u8| {
        let level = json!({"party_0_lvl": U8(level)});
        let trainer = json!({"schema_id": "trainers", "entity_id": "1", "fields": level});
        json!([person(THE_FIGHTER, moved_to(5, 3)), trainer])
    };
    let versions = async || {
        let versions = studio.ctx.writer.list_revisions("p1").await;
        versions.expect("versions").len()
    };
    let read = async || {
        let read = json!([person(THE_FIGHTER, json!({})), {"schema_id": "trainers", "entity_id": "1", "fields": {}}]);
        let shown = studio.preview(read).await;
        let held = |nth: usize, field: &str| {
            shown["records"][nth]["before"]["record"]["fields"][field]["value"].clone()
        };
        [held(0, "x"), held(0, "y"), held(1, "party_0_lvl")]
    };

    let before = read().await;
    let answer = studio.propose(0, edits(101)).await;
    let why = answer.expect_err("a level past 100").to_string();
    assert!(why.contains("must be 1 to 100"), "{why}");
    assert_eq!((versions().await, read().await), (1, before));

    studio.save(0, edits(40)).await;
    let after = [json!(5), json!(3), json!(40)];
    assert_eq!((versions().await, read().await), (2, after));
}

#[tokio::test]
async fn after_equals_what_saving_produces_for_a_person() {
    // Two maps share this list, and both people on it fight the same trainer.
    let (mut rom, adapter) = borrowing(FULL, FULL);
    rom.copy_within(FIGHTER + 0x10..FIGHTER + 0x14, BYSTANDER + 0x10);
    let mut profile = adapter.profile().clone();
    let header = GbaPlatformAdapter::new().probe_header(&rom);
    profile.base_sha256 = header.expect("probe").sha256;
    let adapter = Arc::new(Gen3Adapter::from_profile(profile).expect("load"));
    let studio = Studio::open("people-saves", &rom, adapter.clone()).await;
    let fighter = ("map_events", THE_FIGHTER);
    assert_eq!(
        check_against_saving(&studio, &*adapter, fighter, 1).await,
        4
    );

    let edits = json!([
        person(THE_FIGHTER, moved_to(6, 3)),
        {"schema_id": "trainers", "entity_id": "1", "fields": {"party_0_lvl": U8(40)}}
    ]);
    let shown = studio.preview(edits.clone()).await;
    studio.save(4, edits).await;
    let nothing = json!([
        person(THE_FIGHTER, json!({})),
        {"schema_id": "trainers", "entity_id": "1", "fields": {}}
    ]);
    let saved = studio.preview(nothing).await;
    for nth in [0, 1] {
        let after = &shown["records"][nth]["after"];
        assert_eq!(after, &saved["records"][nth]["before"]);
        assert_ne!(after["shared"], Value::Null);
    }
    let person = &shown["records"][0]["after"]["outcome"];
    let place = &person["place"];
    assert_eq!([&place["x"], &place["y"]], [6, 3]);
    assert_eq!(
        person["linked"],
        json!({"schema_id": "trainers", "id": "1"})
    );
}

#[tokio::test]
async fn a_saved_move_is_named_in_the_version_list_and_in_rom_diff() {
    let studio = studio("people-named").await;
    studio
        .save(0, json!([person(THE_FIGHTER, moved_to(5, 3))]))
        .await;
    let look = person(THE_BYSTANDER, json!({"graphics_id": U8(7)}));
    studio.save(1, json!([look])).await;

    let versions = studio.call("revision_list", json!({"project_id": "p1"}));
    let versions = versions.await.expect("versions");
    let versions = versions.as_array().expect("list").iter();
    let names: Vec<_> = versions.map(|v| v["name"].clone()).collect();
    assert_eq!(
        names[1..],
        [
            "NELL, Deck One: Across 3 to 5 and 1 more",
            "Person 3, Deck One: Look Diver to Cook"
        ]
    );

    let compare = json!({"project_id": "p1", "from_rev": 0, "to_rev": 2});
    let diff = studio.call("rom_diff", compare).await.expect("diff");
    let changes = diff["fields"]["changes"].as_array().expect("changes");
    let changes: Vec<Value> = changes
        .iter()
        .map(|c| {
            let (before, after) = (&c["before"]["value"], &c["after"]["value"]);
            json!([c["entity_label"], c["field_label"], before, after])
        })
        .collect();
    assert_eq!(
        changes,
        [
            json!(["NELL, Deck One", "Across", 3, 5]),
            json!(["NELL, Deck One", "Down", 2, 3]),
            json!(["Person 3, Deck One", "Look", 3, 7]),
        ]
    );
    assert_eq!(diff["fields"]["unnamed"], json!([]));
}

/// Each byte is given with its place.
async fn suggest_bytes(studio: &Studio, bytes: &[(usize, u8)]) -> Result<Value, String> {
    let part = |(at, byte): &(usize, u8)| json!({"offset": at, "bytes": [byte], "name": "Someone on the deck"});
    let id = format!("{bytes:?}");
    let params = json!({
        "id": id, "project_id": "p1", "request_id": id, "expected_revision": 0,
        "what_changes": "Someone on the deck changes",
        "patches": bytes.iter().map(part).collect::<Vec<_>>()
    });
    let answer = studio.call("changes_propose", params).await;
    answer.map_err(|e| e.to_string())
}

#[tokio::test]
async fn bytes_that_move_someone_are_refused_by_name() {
    let studio = studio("people-bytes").await;
    let why = suggest_bytes(&studio, &[(FIGHTER + 4, 5)]).await;
    let why = why.expect_err("a move");
    assert!(
        why.contains("This changes Across on NELL, Deck One. Suggest it with entity_propose"),
        "{why}"
    );
}

#[tokio::test]
async fn bytes_can_still_change_whether_someone_fights_on_sight() {
    // No record edit can do either of these, so pointing to one would be a dead end.
    let studio = studio("people-bytes-fight").await;
    let stops = suggest_bytes(&studio, &[(FIGHTER + 0x0C, 0)]).await;
    let starts = suggest_bytes(&studio, &[(BYSTANDER + 0x0C, 5)]).await;
    assert_eq!(stops.expect("stops fighting")["status"], "pending");
    assert_eq!(starts.expect("starts fighting")["status"], "pending");
}

#[tokio::test]
async fn bytes_cannot_make_someone_see_further_than_the_game_allows() {
    let studio = studio("people-bytes-sight").await;
    let sees = async |squares: u16| {
        let fights = (BYSTANDER + 0x0C, FIGHTS as u8);
        suggest_bytes(&studio, &[fights, (BYSTANDER + 0x0E, squares as u8)]).await
    };
    let furthest = sees(MAX_SIGHT).await;
    assert_eq!(furthest.expect("in range")["status"], "pending");
    for too_far in [MAX_SIGHT + 1, 255] {
        let why = sees(too_far).await.expect_err("too far");
        assert_eq!(why, "Person 3, Deck One: Sees: must be 0 to 4");
    }
}

#[tokio::test]
async fn the_game_is_checked_no_more_often_for_two_new_fighters_than_for_one() {
    let studio = studio("people-bytes-cost").await;
    let fights = |person: usize| (person + 0x0C, FIGHTS as u8);
    let mut costs = Vec::new();
    for bytes in [
        &[fights(BYSTANDER)][..],
        &[fights(BYSTANDER), fights(HOLD_PERSON)],
    ] {
        ROM_VERIFICATIONS.set(0);
        let answer = suggest_bytes(&studio, bytes).await;
        assert_eq!(answer.expect("in range")["status"], "pending");
        costs.push(ROM_VERIFICATIONS.get());
    }
    assert_eq!(costs[1], costs[0]);
}

#[tokio::test]
async fn bytes_point_to_the_map_where_the_move_fits() {
    let (rom, adapter) = borrowing((2, 2), FULL);
    let listed = adapter.list_entities(&rom, "map_events").expect("list");
    let label = |id: &str| &listed.iter().find(|p| p.id.as_str() == id).expect(id).label;
    let bigger = label(BORROWED).clone();
    assert_ne!(&bigger, label(THE_FIGHTER));
    let studio = Studio::open("people-bytes-lent", &rom, Arc::new(adapter)).await;
    let why = suggest_bytes(&studio, &[(FIGHTER + 4, 5)]).await;
    assert_eq!(
        why.expect_err("a move"),
        format!("This changes Across on {bigger}, which 1 more record shares. Suggest it with entity_propose on {bigger} alone, so the person sees it before and after.")
    );
    // The advice works, and the smaller map's couldn't.
    let across = json!({"x": U16(5)});
    let refused = studio.propose(0, json!([person(THE_FIGHTER, across.clone())]));
    assert!(refused.await.is_err());
    studio.save(0, json!([person(BORROWED, across)])).await;
}

#[tokio::test]
async fn two_people_change_in_one_suggestion() {
    let studio = studio("people-two").await;
    let look = json!({"graphics_id": U8(7)});
    let both = json!([
        person(THE_FIGHTER, moved_to(5, 3)),
        person(THE_BYSTANDER, look)
    ]);
    let shown = studio.preview(both.clone()).await;
    studio.save(0, both).await;

    let nothing = json!({});
    let read = json!([
        person(THE_FIGHTER, nothing.clone()),
        person(THE_BYSTANDER, nothing)
    ]);
    let saved = studio.preview(read).await;
    let held = |nth: usize, field: &str| {
        saved["records"][nth]["before"]["record"]["fields"][field]["value"].clone()
    };
    assert_eq!([held(0, "x"), held(0, "y")], [5, 3]);
    assert_eq!([held(1, "x"), held(1, "graphics_id")], [5, 7]);
    for nth in [0, 1] {
        assert_eq!(
            saved["records"][nth]["before"],
            shown["records"][nth]["after"]
        );
    }
}

#[tokio::test]
async fn someone_two_maps_share_can_be_changed_through_both() {
    let (rom, adapter) = borrowing(FULL, FULL);
    let studio = Studio::open("people-both-maps", &rom, Arc::new(adapter)).await;
    let across = |x: u16| json!({"x": U16(x)});
    let same = json!([person(THE_FIGHTER, across(5)), person(BORROWED, across(6))]);
    let why = studio.propose(0, same).await.expect_err("one value twice");
    let why = why.to_string();
    assert!(
        why.ends_with("change the same part of the game. Keep only one of them."),
        "{why}"
    );

    let look = json!({"graphics_id": U8(3)});
    let apart = json!([person(THE_FIGHTER, across(5)), person(BORROWED, look)]);
    studio.save(0, apart).await;
    let nothing = json!({});
    let read = json!([
        person(THE_FIGHTER, nothing.clone()),
        person(BORROWED, nothing)
    ]);
    let saved = studio.preview(read).await;
    for nth in [0, 1] {
        let fields = &saved["records"][nth]["before"]["record"]["fields"];
        assert_eq!(
            [&fields["x"]["value"], &fields["graphics_id"]["value"]],
            [5, 3]
        );
    }
}

#[test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
fn every_retail_person_can_be_moved_and_most_can_look_different() {
    let (rom, adapter) = retail_emerald();
    let maps = adapter.profile().tables.maps.as_ref().expect("maps");
    // One square on, or back from the far edge, or in from outside.
    let step = |at: u16, side: u16| match at + 1 < side {
        true => at + 1,
        false => at.min(side).saturating_sub(1),
    };
    let (mut moves, mut looks, mut no_room, mut picked_later) = (vec![], vec![], 0, 0);
    let look_of = people(&adapter).fields.iter();
    let look_of = look_of.clone().find(|f| f.name == "graphics_id");
    let last_look = look_of.and_then(|f| f.constraints.max).expect("last look");
    for (bank, index) in maps.places() {
        let map = format!("{bank}:{index}");
        let size = adapter.map_look(&rom, &map.as_str().into()).expect(&map);
        let (start, stored) = resolve_object_events(&rom, maps, bank, index).expect(&map);
        for nth in 0..stored.len() / 24 {
            let id = format!("{map}:{nth}");
            let entry = start + nth * 24;
            let record = read(&rom, &adapter, &id);
            let number = |field: &str| match record.fields[field] {
                U16(v) => v,
                U8(v) => v.into(),
                ref other => panic!("{field} is {other:?}"),
            };
            let place = (number("x"), number("y"));
            let next = (step(place.0, size.width), step(place.1, size.height));
            assert!(next.0 < size.width && next.1 < size.height, "{id}");
            if next == place {
                no_room += 1;
            }
            moves.push((edit(&id, &[("x", U16(next.0)), ("y", U16(next.1))]), entry));

            let look = number("graphics_id");
            if limits(&rom, &adapter, &id).contains_key("graphics_id") {
                picked_later += 1;
                continue;
            }
            let other = if i64::from(look) < last_look {
                look + 1
            } else {
                0
            };
            let other = U8(other.try_into().expect("look"));
            looks.push((edit(&id, &[("graphics_id", other)]), entry));
        }
    }

    let check = |edits: &[(StagedEdit, usize)], own: std::ops::Range<usize>| {
        let asked: Vec<_> = edits.iter().map(|(edit, _)| edit.clone()).collect();
        let staged = adapter.stage_each_with_base(&rom, &asked, None);
        let mut after = rom.clone();
        for (patches, (edit, entry)) in staged.expect("verified").iter().zip(edits) {
            let patches = patches
                .as_ref()
                .unwrap_or_else(|e| panic!("{}: {e}", edit.id));
            let expected = (entry + own.start..entry + own.end).collect();
            assert_eq!(bytes_of(patches), expected, "{}", edit.id);
            apply(&mut after, patches);
        }
        let header = GbaPlatformAdapter::new().probe_header(&after);
        let base = BaseProvenance {
            sha256: &adapter.profile().base_sha256,
            rom: &rom,
        };
        let matched = adapter.match_rom_with_base(&header.expect("probe"), &after, Some(base));
        assert!(matched.is_matched(), "{matched:?}");
    };
    check(&moves, 4..8);
    check(&looks, 1..2);
    println!("{} moved, {no_room} with no square to go to", moves.len());
    println!(
        "{} given another look, {picked_later} whose look the game picks",
        looks.len()
    );
    assert!(!looks.is_empty() && no_room * 20 < moves.len());
}
