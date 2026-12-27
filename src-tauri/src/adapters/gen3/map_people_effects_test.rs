use std::sync::Arc;
use std::time::Instant;

use serde_json::{json, Value};

use super::tests::{borrowing, person, THE_BYSTANDER, THE_FIGHTER};
use crate::adapters::gba_platform::GbaPlatformAdapter;
use crate::adapters::gen3::events::tests::write_ptr;
use crate::adapters::gen3::events::{MapEventsConfig, PlaceNotesConfig};
use crate::adapters::gen3::map_look::tests::{
    changed, put16, ship, EVENTS, FIGHTS, GRID, RUNTIME_SPRITES_FROM, WIDTH,
};
use crate::adapters::gen3::map_names::tests::{BYSTANDER, FIGHTER, HOLD_PERSON};
use crate::adapters::gen3_engine::tests::retail_emerald;
use crate::adapters::gen3_engine::{Gen3Adapter, ProfileLoadError};
use crate::runtime::preview::preview_tests::Studio;
use crate::sdk::{
    Direction, EntityId, EntityRecord, FieldValue, GameAdapter, Outcome, OutcomePart,
    OutcomePicture, OutcomePiece, OutcomePlace, PlatformAdapter, Reach, RecordRef, RecordView,
};
use FieldValue::{U16, U8};

thread_local! {
    /// How often everyone on every map was read on this thread.
    pub(super) static WHOLE_GAME_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

const BANKS: usize = 4;
const MAPS_IN_BANK: usize = 150;
const PEOPLE_ON_MAP: usize = 6;
const TRAINERS: usize = 1000;

/// Many copies of the ship's deck and people. Every fifth person fights.
fn fleet() -> (Vec<u8>, Gen3Adapter) {
    let (mut rom, adapter) = ship();
    let mut profile = adapter.profile().clone();
    rom.resize(16 << 20, 0);
    let (groups, headers, events) = (0x10000, 0x11000, 0x20000);
    let (people, scripts, trainers, parties) = (0x30000, 0x80000, 0x100000, 0x110000);
    for map in 0..BANKS * MAPS_IN_BANK {
        let (bank, index) = (map / MAPS_IN_BANK, map % MAPS_IN_BANK);
        let slots = groups + 0x100 + bank * MAPS_IN_BANK * 4;
        write_ptr(&mut rom, groups + bank * 4, slots);
        let (header, own_events) = (headers + map * 28, events + map * 20);
        write_ptr(&mut rom, slots + index * 4, header);
        rom.copy_within(0x0620..0x0620 + 28, header);
        write_ptr(&mut rom, header + 4, own_events);
        rom[own_events] = PEOPLE_ON_MAP as u8;
        let first = people + map * PEOPLE_ON_MAP * 24;
        write_ptr(&mut rom, own_events + 4, first);
        for nth in 0..PEOPLE_ON_MAP {
            let (entry, all) = (first + nth * 24, map * PEOPLE_ON_MAP + nth);
            let fights = all.is_multiple_of(5);
            let like = if fights { FIGHTER } else { BYSTANDER };
            rom.copy_within(like..like + 24, entry);
            rom[entry] = nth as u8 + 1;
            put16(&mut rom, entry + 4, nth as u16);
            let script = scripts + all * 64;
            write_ptr(&mut rom, entry + 0x10, script);
            if fights {
                put16(&mut rom, entry + 0x0C, FIGHTS);
                let trainer = (1 + all / 5 % 500) as u16;
                rom[script..script + 4].copy_from_slice(&[0x6A, 0x5A, 0x5C, 0]);
                put16(&mut rom, script + 4, trainer);
            } else {
                rom[script..script + 3].copy_from_slice(&[0x6A, 0x5A, 0x02]);
            }
        }
    }
    for trainer in 0..TRAINERS {
        let (record, party) = (trainers + trainer * 40, parties + trainer * 8);
        rom.copy_within(0x0400 + 40..0x0400 + 80, record);
        rom.copy_within(0x0500..0x0508, party);
        write_ptr(&mut rom, record + 36, party);
    }
    let tables = &mut profile.tables;
    let table = tables.records.get_mut("trainers").expect("trainers");
    (table.offset, table.count) = (trainers, TRAINERS);
    let maps = tables.maps.as_mut().expect("maps");
    (maps.groups_offset, maps.bank_sizes) = (groups, vec![MAPS_IN_BANK; BANKS]);
    profile.signatures.rom_size = rom.len();
    let header = GbaPlatformAdapter::new().probe_header(&rom).expect("probe");
    profile.base_sha256 = header.sha256;
    let adapter = Gen3Adapter::from_profile(profile).expect("load");
    (rom, adapter)
}

fn trainer(id: usize, fields: Value) -> Value {
    json!({"schema_id": "trainers", "entity_id": id.to_string(), "fields": fields})
}

/// Run with `--release`; a debug build is several times slower.
#[tokio::test]
#[ignore = "takes a while, and only prints times"]
async fn time_views_of_a_large_made_up_game() {
    let (rom, adapter) = fleet();
    let show = |what: &str, mut times: Vec<std::time::Duration>| {
        times.sort_unstable();
        let (median, slowest) = (times[times.len() / 2], times[times.len() - 1]);
        println!("{what}: median {median:.1?}, slowest {slowest:.1?}");
    };
    let one = [EntityId::from("5")];
    let hundred: Vec<EntityId> = (1..=100).map(|n| n.to_string().into()).collect();
    let on_maps: Vec<EntityId> = (0..100).map(|n| format!("0:{n}:0").into()).collect();
    for (what, kind, ids) in [
        ("1 trainer's view", "trainers", &one[..]),
        ("100 trainers' views", "trainers", &hundred),
        ("1 person's view", "map_events", &on_maps[..1]),
        ("100 people's views", "map_events", &on_maps),
    ] {
        let times = (0..50).map(|_| {
            let start = Instant::now();
            assert!(adapter.view_entities(&rom, kind, ids).all(|v| v.is_ok()));
            start.elapsed()
        });
        show(what, times.collect());
    }

    let studio = Studio::open("fleet-timing", &rom, Arc::new(adapter)).await;
    let level = |n| trainer(n, json!({"party_0_lvl": U8(50)}));
    let moved = |n: usize| person(&format!("0:{n}:0"), json!({"y": U16(0)}));
    let pair = |n: usize| [moved(n), level(n + 1)];
    for (what, edits) in [
        ("open a trainer", json!([trainer(5, json!({}))])),
        ("one level", json!([level(5)])),
        ("100 levels", Value::Array((1..=100).map(level).collect())),
        ("open a person", json!([person("0:5:0", json!({}))])),
        ("one move", json!([moved(5)])),
        ("100 moves", Value::Array((0..100).map(moved).collect())),
        (
            "50 moves and levels in turn",
            Value::Array((0..50).flat_map(pair).collect()),
        ),
    ] {
        let mut times = Vec::new();
        for _ in 0..20 {
            let start = Instant::now();
            let shown = studio.preview(edits.clone()).await;
            times.push(start.elapsed());
            let records = shown["records"].as_array().expect("records");
            assert!(records.iter().all(|r| r["error"].is_null()), "{what}");
        }
        show(what, times);
    }
}

/// The fighter's script, which starts the fight with trainer 1.
const FIGHT_SCRIPT: usize = 0x0E00;
/// Where the headers of maps 0:0 and 0:2 say what is on them.
const DECK_EVENTS_AT: usize = 0x0624;
const ATTIC_EVENTS_AT: usize = 0x1364;

const SOLID: &str = "A crate is in the way.";
const DOOR: &str = "This is a hatch.";
const LOOK_ONLY: &str = "Fights in the old outfit.";

fn events_changed(change: impl Fn(&mut MapEventsConfig)) -> Result<Gen3Adapter, ProfileLoadError> {
    changed(|p| change(p.tables.map_events.as_mut().expect("events")))
}

fn words() -> PlaceNotesConfig {
    PlaceNotesConfig {
        solid: SOLID.into(),
        door: DOOR.into(),
        taken: "{name} is on watch here.".into(),
        look_only: LOOK_ONLY.into(),
    }
}

/// The ship with these words, and solid squares given as across and down.
fn ship_with(words: Option<PlaceNotesConfig>, solid: &[(usize, usize)]) -> (Vec<u8>, Gen3Adapter) {
    let (mut rom, adapter) = ship();
    for &(x, y) in solid {
        make_solid(&mut rom, x, y);
    }
    let mut profile = adapter.profile().clone();
    let events = profile.tables.map_events.as_mut().expect("events");
    events.place_notes = words;
    let header = GbaPlatformAdapter::new().probe_header(&rom);
    profile.base_sha256 = header.expect("probe").sha256;
    (rom, Gen3Adapter::from_profile(profile).expect("load"))
}

fn make_solid(rom: &mut [u8], x: usize, y: usize) {
    put16(rom, GRID + (y * usize::from(WIDTH) + x) * 2, 0x0400);
}

fn view(rom: &[u8], adapter: &Gen3Adapter, kind: &str, id: &str) -> RecordView {
    let view = adapter.view_entity(rom, kind, &id.into());
    view.unwrap_or_else(|e| panic!("{kind} {id}: {e}"))
}

fn outcome(rom: &[u8], adapter: &Gen3Adapter, id: &str) -> Outcome {
    let outcome = view(rom, adapter, "map_events", id).outcome;
    outcome.expect("an outcome")
}

fn record(schema_id: &str, id: &str) -> RecordRef {
    RecordRef {
        schema_id: schema_id.into(),
        id: id.into(),
    }
}

/// The text, then the records it is about.
fn shared(
    rom: &[u8],
    adapter: &Gen3Adapter,
    kind: &str,
    id: &str,
) -> Option<(String, Vec<String>)> {
    let shared = view(rom, adapter, kind, id).shared?;
    let kinds = shared.records.iter().map(|r| &*r.schema_id);
    let expected = if kind == "trainers" {
        "map_events"
    } else {
        "maps"
    };
    assert!(kinds.into_iter().all(|k| k == expected));
    let ids = shared.records.iter().map(|r| r.id.as_str().to_owned());
    Some((shared.text, ids.collect()))
}

fn says(text: &str, ids: &[&str]) -> Option<(String, Vec<String>)> {
    Some((text.into(), ids.iter().map(|id| (*id).into()).collect()))
}

/// The field and text of each note, for each record of one preview.
async fn notes(studio: &Studio, edits: Value) -> Vec<Vec<(String, String)>> {
    let shown = studio.preview(edits).await;
    let records = shown["records"].as_array().expect("records").iter();
    let said = |note: &Value| {
        assert_eq!(note["offer"], Value::Null);
        let part = |part: &str| note[part].as_str().expect("text").to_owned();
        (part("field"), part("text"))
    };
    let of = |record: &Value| {
        assert_eq!(record["error"], Value::Null);
        let notes = record["notes"].as_array().expect("notes").iter();
        notes.map(said).collect()
    };
    records.map(of).collect()
}

fn note(field: &str, text: &str) -> (String, String) {
    (field.into(), text.into())
}

fn to(x: u16, y: u16) -> Value {
    json!({"x": U16(x), "y": U16(y)})
}

#[tokio::test]
async fn notes_warn_about_solid_doorway_and_taken_squares_after_a_move() {
    let (rom, adapter) = ship_with(Some(words()), &[(1, 1), (3, 0)]);
    let studio = Studio::open("effects-moves", &rom, Arc::new(adapter)).await;
    let after = async |place: Value| {
        let mut notes = notes(&studio, json!([person(THE_FIGHTER, place)])).await;
        notes.remove(0)
    };
    assert_eq!(after(to(1, 1)).await, [note("x", SOLID)]);
    assert_eq!(after(to(7, 3)).await, [note("x", DOOR)]);
    let taken = note("x", "Person 3 is on watch here.");
    assert_eq!(after(to(5, 1)).await, [taken]);
    assert_eq!(after(json!({"y": U16(0)})).await, [note("y", SOLID)]);
    // A sign is on the first square, and the second is empty.
    for free in [to(0, 0), to(4, 2)] {
        assert_eq!(after(free).await, []);
    }

    let swap = json!([
        person(THE_FIGHTER, to(5, 1)),
        person(THE_BYSTANDER, to(3, 2))
    ]);
    assert_eq!(notes(&studio, swap).await, [vec![], vec![]]);
    let together = json!([
        person(THE_FIGHTER, to(0, 0)),
        person(THE_BYSTANDER, to(0, 0))
    ]);
    assert_eq!(
        notes(&studio, together).await,
        [
            [note("x", "Person 3 is on watch here.")],
            [note("x", "NELL is on watch here.")]
        ]
    );
}

#[tokio::test]
async fn a_solid_doorway_gets_both_notes() {
    let (rom, adapter) = ship_with(Some(words()), &[(7, 3)]);
    let studio = Studio::open("effects-both", &rom, Arc::new(adapter)).await;
    let notes = notes(&studio, json!([person(THE_FIGHTER, to(7, 3))])).await;
    assert_eq!(notes, [[note("x", SOLID), note("x", DOOR)]]);
}

#[test]
fn people_outside_a_small_map_take_no_square_on_it() {
    // The bystander, at 5 across, is outside the borrower. The fighter is inside both.
    let (mut rom, adapter) = borrowing((8, 4), (4, 4));
    let mut profile = adapter.profile().clone();
    let events = profile.tables.map_events.as_mut().expect("events");
    events.place_notes = Some(words());
    make_solid(&mut rom, 5, 1);
    let adapter = Gen3Adapter::from_profile(profile).expect("load");
    let read = |rom: &[u8], id: &str| adapter.read_entity(rom, "map_events", &id.into());
    let before = read(&rom, "0:1:0").expect("before");
    put16(&mut rom, FIGHTER + 4, 5);
    put16(&mut rom, FIGHTER + 6, 1);
    let after = read(&rom, "0:1:0").expect("after");
    assert_eq!(adapter.notes(&rom, &before, &after), []);
    let after = read(&rom, "0:0:0").expect("after");
    let before = EntityRecord {
        id: after.id.clone(),
        ..before
    };
    assert_eq!(adapter.notes(&rom, &before, &after).len(), 2);
}

#[tokio::test]
async fn an_unmoved_person_on_a_solid_square_has_no_note() {
    let (rom, adapter) = ship_with(Some(words()), &[(3, 2)]);
    let studio = Studio::open("effects-unmoved", &rom, Arc::new(adapter)).await;
    let same_place = json!({"x": U16(3), "y": U16(2), "trainer_range": U16(1)});
    for fields in [json!({}), json!({"trainer_range": U16(1)}), same_place] {
        let edits = json!([person(THE_FIGHTER, fields)]);
        assert_eq!(notes(&studio, edits).await, [[]]);
    }
}

#[tokio::test]
async fn changing_only_one_look_leaves_a_note() {
    let (rom, adapter) = ship_with(Some(words()), &[(1, 1)]);
    let studio = Studio::open("effects-looks", &rom, Arc::new(adapter)).await;
    let look = || person(THE_FIGHTER, json!({"graphics_id": U8(3)}));
    let still = || vec![note("graphics_id", LOOK_ONLY)];
    assert_eq!(notes(&studio, json!([look()])).await, [still()]);
    let nobody_to_fight = person(THE_BYSTANDER, json!({"graphics_id": U8(7)}));
    assert_eq!(notes(&studio, json!([nobody_to_fight])).await, [[]]);

    // Both looks change, in either order.
    let picture = |id| trainer(id, json!({"trainer_pic": U8(9)}));
    for both in [[look(), picture(1)], [picture(1), look()]] {
        assert_eq!(notes(&studio, json!(both)).await, [vec![], vec![]]);
    }
    // Another value of theirs, or another trainer's picture, leaves the battle look as it was.
    let level = trainer(1, json!({"party_0_lvl": U8(40)}));
    for other in [level, picture(2)] {
        let edits = json!([look(), other]);
        assert_eq!(notes(&studio, edits).await, [still(), vec![]]);
    }

    let mut moved = person(THE_FIGHTER, to(1, 1));
    moved["fields"]["graphics_id"] = json!(U8(3));
    let both = [note("x", SOLID), note("graphics_id", LOOK_ONLY)];
    assert_eq!(notes(&studio, json!([moved])).await, [both]);
}

#[tokio::test]
async fn a_profile_without_words_gives_no_notes() {
    let (rom, adapter) = ship_with(None, &[(1, 1)]);
    let studio = Studio::open("effects-wordless", &rom, Arc::new(adapter)).await;
    let mut edit = person(THE_FIGHTER, to(1, 1));
    edit["fields"]["graphics_id"] = json!(U8(3));
    assert_eq!(notes(&studio, json!([edit])).await, [[]]);
}

#[test]
fn a_note_that_is_blank_or_has_a_placeholder_nothing_fills_is_refused() {
    let loads = |change: &dyn Fn(&mut PlaceNotesConfig)| {
        let mut notes = words();
        change(&mut notes);
        events_changed(|e| e.place_notes = Some(notes.clone())).is_ok()
    };
    assert!(loads(&|n| n.taken = "Taken.".into()));
    assert!(!loads(&|n| n.taken = "{name} is at {square}.".into()));
    assert!(!loads(&|n| n.taken = "{nmae} is here.".into()));
    assert!(!loads(&|n| n.solid = "{name} hits a wall.".into()));
    assert!(!loads(&|n| n.door = "To {map}.".into()));
    assert!(!loads(&|n| n.look_only = "{name} looks the same.".into()));
    for blank in ["", "  "] {
        let refused = [
            !loads(&|n| n.solid = blank.into()),
            !loads(&|n| n.door = blank.into()),
            !loads(&|n| n.taken = blank.into()),
            !loads(&|n| n.look_only = blank.into()),
        ];
        assert_eq!(refused, [true; 4], "{blank:?}");
    }
}

#[test]
fn a_person_shows_who_and_where_they_are() {
    let (mut rom, adapter) = ship();
    let part = |text: &str| OutcomePart {
        text: text.into(),
        field: None,
        label: None,
    };
    let looks = |id, label: &str| {
        Some(OutcomePicture {
            set: "crew".into(),
            id,
            label: label.into(),
            field: Some("graphics_id".into()),
        })
    };
    let place = |x, y| OutcomePlace {
        map: record("maps", "0:0"),
        map_name: "Deck One".into(),
        x,
        y,
        x_field: "x".into(),
        y_field: "y".into(),
        reach: None,
        reach_field: None,
    };
    let reach = Some(Reach {
        squares: 4,
        directions: vec![Direction::Up, Direction::Left],
    });
    let fighter = Outcome {
        main: OutcomePiece {
            picture: looks(7, "Cook"),
            title: part("NELL"),
            details: vec![],
            summary: None,
        },
        members: vec![],
        place: Some(OutcomePlace {
            reach,
            reach_field: Some("trainer_range".into()),
            ..place(3, 2)
        }),
        linked: Some(record("trainers", "1")),
        link_problem: None,
    };
    assert_eq!(outcome(&rom, &adapter, THE_FIGHTER), fighter);
    let bystander = Outcome {
        main: OutcomePiece {
            picture: looks(3, "Diver"),
            title: part("Person 3"),
            details: vec![],
            summary: None,
        },
        members: vec![],
        place: Some(place(5, 1)),
        linked: None,
        link_problem: None,
    };
    assert_eq!(outcome(&rom, &adapter, THE_BYSTANDER), bystander);

    // Seeing nobody draws no line, but how far they see can still be changed.
    put16(&mut rom, FIGHTER + 0x0E, 0);
    rom[FIGHTER + 1] = RUNTIME_SPRITES_FROM;
    let fighter = outcome(&rom, &adapter, THE_FIGHTER);
    assert_eq!(fighter.main.picture, None);
    let place = fighter.place.expect("a place");
    assert_eq!(place.reach, None);
    assert_eq!(place.reach_field.as_deref(), Some("trainer_range"));
}

#[test]
fn says_when_a_fighters_trainer_cannot_be_found() {
    let (base, adapter) = ship();
    let fight = |rom: &[u8]| {
        let outcome = outcome(rom, &adapter, THE_FIGHTER);
        (outcome.linked, outcome.link_problem)
    };
    let problem = Some("This person's fight can't be read".to_owned());
    // A script that starts no fight, a trainer the game doesn't have, and no script.
    for (at, bytes) in [
        (FIGHT_SCRIPT, &[0x02][..]),
        (FIGHT_SCRIPT + 4, &[200, 0]),
        (FIGHTER + 0x10, &[0; 4]),
    ] {
        let mut rom = base.clone();
        rom[at..at + bytes.len()].copy_from_slice(bytes);
        assert_eq!(fight(&rom), (None, problem.clone()));
        put16(&mut rom, FIGHTER + 0x0C, 0);
        assert_eq!(fight(&rom), (None, None));
    }
    // Some people fight only when spoken to.
    let mut rom = base.clone();
    put16(&mut rom, FIGHTER + 0x0C, 0);
    assert_eq!(fight(&rom), (Some(record("trainers", "1")), None));
}

#[test]
fn says_when_a_change_reaches_other_people_or_maps() {
    let (mut rom, adapter) = ship();
    let trainer = |rom: &[u8], id: &str| shared(rom, &adapter, "trainers", id);
    assert_eq!((trainer(&rom, "1"), trainer(&rom, "2")), (None, None));
    // Later maps first, so the order can't come from when they were added.
    write_ptr(&mut rom, HOLD_PERSON + 0x10, FIGHT_SCRIPT);
    let both = ["0:0:0", "0:1:0"];
    let text = "Also changes 1 other person";
    assert_eq!(trainer(&rom, "1"), says(text, &both));
    write_ptr(&mut rom, BYSTANDER + 0x10, FIGHT_SCRIPT);
    let all = ["0:0:0", "0:0:1", "0:1:0"];
    let text = "Also changes 2 other people";
    assert_eq!(trainer(&rom, "1"), says(text, &all));
    assert_eq!(trainer(&rom, "2"), None);
    let person = |rom: &[u8], id: &str| shared(rom, &adapter, "map_events", id);
    assert_eq!(person(&rom, THE_FIGHTER), None);

    // One list on two maps is one set of people.
    let (mut rom, adapter) = borrowing((8, 4), (8, 4));
    let trainer = |rom: &[u8], id: &str| shared(rom, &adapter, "trainers", id);
    let person = |rom: &[u8], id: &str| shared(rom, &adapter, "map_events", id);
    assert_eq!(trainer(&rom, "1"), None);
    let one = "Also changes 1 other map";
    assert_eq!(person(&rom, THE_FIGHTER), says(one, &["0:1"]));
    assert_eq!(person(&rom, "0:1:0"), says(one, &["0:0"]));
    write_ptr(&mut rom, BYSTANDER + 0x10, FIGHT_SCRIPT);
    let text = "Also changes 1 other person";
    let both = ["0:0:0", "0:0:1"];
    assert_eq!(trainer(&rom, "1"), says(text, &both));

    // The third map lists only the first of them.
    let shorter = 0x1A00;
    rom.copy_within(EVENTS..EVENTS + 20, shorter);
    rom[shorter] = 1;
    write_ptr(&mut rom, ATTIC_EVENTS_AT, shorter);
    let two = "Also changes 2 other maps";
    assert_eq!(person(&rom, THE_FIGHTER), says(two, &["0:1", "0:2"]));
    assert_eq!(person(&rom, THE_BYSTANDER), says(one, &["0:1"]));
}

#[test]
fn a_map_whose_people_cannot_be_read_is_not_counted() {
    let (mut rom, adapter) = borrowing((8, 4), (8, 4));
    let end = rom.len() - 4;
    write_ptr(&mut rom, ATTIC_EVENTS_AT, end);
    let one = "Also changes 1 other map";
    let person = shared(&rom, &adapter, "map_events", THE_FIGHTER);
    assert_eq!(person, says(one, &["0:1"]));
    write_ptr(&mut rom, DECK_EVENTS_AT, end);
    write_ptr(&mut rom, BYSTANDER + 0x10, FIGHT_SCRIPT);
    let trainer = shared(&rom, &adapter, "trainers", "1");
    let text = "Also changes 1 other person";
    assert_eq!(trainer, says(text, &["0:1:0", "0:1:1"]));
    assert_eq!(shared(&rom, &adapter, "map_events", "0:1:0"), None);
}

#[test]
fn everyone_is_read_once_however_many_records_are_asked_for() {
    let (rom, adapter) = ship_with(Some(words()), &[(1, 1)]);
    let reads = |work: &dyn Fn()| {
        WHOLE_GAME_READS.set(0);
        work();
        WHOLE_GAME_READS.get()
    };
    for (kind, ids) in [
        ("trainers", ["0", "1", "2"]),
        ("map_events", [THE_FIGHTER, THE_BYSTANDER, "0:1:0"]),
    ] {
        let ids = ids.map(EntityId::from);
        let views = || assert_eq!(adapter.view_entities(&rom, kind, &ids).count(), 3);
        assert_eq!(reads(&views), 1, "{kind}");
    }
    let before = [THE_FIGHTER, THE_BYSTANDER].map(|id| view(&rom, &adapter, "map_events", id));
    let mut after = before.clone();
    for view in &mut after {
        view.record.fields.insert("x".into(), U16(1));
        view.record.fields.insert("y".into(), U16(1));
    }
    let changes = [0, 1].map(|nth| (&before[nth].record, &after[nth].record));
    let notes = || {
        let notes = adapter.notes_for_each(&rom, &changes);
        assert!(notes.iter().all(|n| n.len() == 1), "{notes:?}");
    };
    assert_eq!(reads(&notes), 1);
}

#[test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
fn every_retail_person_says_where_they_are_and_who_they_fight() {
    let (rom, adapter) = retail_emerald();
    let views = |kind: &str| -> Vec<RecordView> {
        let listed = adapter.list_entities(&rom, kind).expect("list");
        let ids: Vec<EntityId> = listed.into_iter().map(|e| e.id).collect();
        let start = Instant::now();
        let views = adapter.view_entities(&rom, kind, &ids).zip(&ids);
        let views = views.map(|(view, id)| view.unwrap_or_else(|e| panic!("{kind} {id}: {e}")));
        let views: Vec<_> = views.collect();
        println!("{} {kind} opened in {:.1?}", views.len(), start.elapsed());
        views
    };

    let people = views("map_events");
    let (mut on_sight, mut found, mut unreadable, mut when_spoken_to) = (0, 0, 0, 0);
    for view in &people {
        let id = &view.record.id;
        let outcome = view.outcome.as_ref().expect("an outcome");
        assert!(outcome.place.is_some(), "{id}");
        assert!(!outcome.main.title.text.trim().is_empty(), "{id}");
        let (linked, problem) = (outcome.linked.is_some(), outcome.link_problem.is_some());
        if view.record.fields.contains_key("trainer_range") {
            on_sight += 1;
            assert_ne!(linked, problem, "{id}");
            found += usize::from(linked);
            unreadable += usize::from(problem);
        } else {
            assert!(!problem, "{id}");
            when_spoken_to += usize::from(linked);
        }
    }
    let on_shared_lists = people.iter().filter(|v| v.shared.is_some()).count();
    println!("{on_sight} fight on sight: {found} with a trainer, {unreadable} unreadable");
    println!("{when_spoken_to} more fight when spoken to, {on_shared_lists} are on shared lists");

    let trainers = views("trainers");
    let shared: Vec<_> = trainers.iter().filter_map(|v| v.shared.as_ref()).collect();
    assert!(shared.iter().all(|s| s.records.len() > 1));
    println!("{} trainers are shared", shared.len());
    assert!(found > unreadable && !shared.is_empty() && on_shared_lists > 0);
}
