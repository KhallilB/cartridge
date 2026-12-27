use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde_json::{json, Value};

use super::*;
use crate::runtime::entities::tests::{build_runtime, TempDir};
use crate::runtime::preview::preview_tests::{DungeonAdapter, Studio};
use crate::sdk::{
    AdapterError, BytePatch, CapabilityDescriptor, CapabilityKind, EntityRecord, EntitySchema,
    EntitySummary, FieldConstraints, FieldDescriptor, FieldDisplay, FieldType, FieldValue,
    GameAdapter, MapMark, MarkKind, ProfileMatch, RecordRef, RomHeader, StagedEdit,
};

/// One byte per square of the deck: 0 is open.
const GROUND_AT: usize = 0x300;

/// A made-up ship whose maps are its deck, a long hold, a tall mast and some broken ones.
#[derive(Default)]
struct ShipAdapter {
    unreadable: bool,
}

fn rom() -> Vec<u8> {
    let mut rom = DungeonAdapter::rom();
    rom[GROUND_AT + 5] = 1;
    rom[GROUND_AT + 6] = 1;
    rom
}

fn mark(kind: MarkKind, name: &str, x: u16, y: u16) -> MapMark {
    MapMark {
        kind,
        name: name.into(),
        x,
        y,
        record: None,
        linked: None,
        picture: None,
        reach: None,
        leads_to: None,
        note: None,
    }
}

fn open_map(id: &str, width: u16, height: u16, marks: Vec<MapMark>) -> MapLook {
    MapLook {
        map: RecordRef {
            schema_id: "decks".into(),
            id: id.into(),
        },
        name: format!("The {id}"),
        width,
        height,
        rows: vec![".".repeat(width.into()); height.into()],
        marks,
    }
}

impl GameAdapter for ShipAdapter {
    fn match_rom(&self, _: &RomHeader, _: &[u8]) -> ProfileMatch {
        if self.unreadable {
            return ProfileMatch::DowngradedToLayer1 {
                reason: "not a ship".into(),
            };
        }
        let cap = |kind| CapabilityDescriptor {
            kind,
            available: true,
            reason: None,
        };
        ProfileMatch::Matched {
            profile_id: "ship".into(),
            title: "Ship".into(),
            capabilities: vec![
                cap(CapabilityKind::EntityRead),
                cap(CapabilityKind::EntityEdit),
                cap(CapabilityKind::MapView),
            ],
        }
    }

    fn schemas(&self) -> &[EntitySchema] {
        static SCHEMAS: std::sync::OnceLock<Vec<EntitySchema>> = std::sync::OnceLock::new();
        SCHEMAS.get_or_init(|| {
            vec![EntitySchema {
                id: "squares".into(),
                label: "Squares".into(),
                fields: vec![FieldDescriptor {
                    name: "solid".into(),
                    label: "Solid".into(),
                    field_type: FieldType::U8,
                    constraints: FieldConstraints::default(),
                    display: FieldDisplay::default(),
                }],
                operations: Vec::new(),
                creation_template: None,
                members: None,
            }]
        })
    }

    fn list_entities(&self, _: &[u8], _: &str) -> Result<Vec<EntitySummary>, AdapterError> {
        Ok(Vec::new())
    }

    fn read_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError> {
        let square: usize = id.as_str().parse().expect("square");
        Ok(EntityRecord {
            schema_id: schema_id.into(),
            id: id.clone(),
            fields: BTreeMap::from([("solid".into(), FieldValue::U8(rom[GROUND_AT + square]))]),
        })
    }

    fn stage_edit(&self, _: &[u8], edit: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        let square: usize = edit.id.as_str().parse().expect("square");
        let Some(FieldValue::U8(solid)) = edit.changes.get("solid") else {
            return Ok(Vec::new());
        };
        Ok(vec![BytePatch {
            offset: GROUND_AT + square,
            bytes: vec![*solid],
        }])
    }

    fn map_look(&self, rom: &[u8], map: &EntityId) -> Result<MapLook, AdapterError> {
        let deck = || {
            let marks = vec![
                mark(MarkKind::Item, "Rope", 0, 0),
                mark(MarkKind::Person, "Scout", 1, 1),
                mark(MarkKind::Sign, "Notice", 2, 2),
                mark(MarkKind::Door, "Hatch", 3, 2),
            ];
            let mut look = open_map("deck", 4, 3, marks);
            look.rows = rom[GROUND_AT..GROUND_AT + 12]
                .chunks(4)
                .map(|row| {
                    row.iter()
                        .map(|&s| if s == 0 { '.' } else { '#' })
                        .collect()
                })
                .collect();
            look
        };
        Ok(match map.as_str() {
            "deck" => deck(),
            "hold" => open_map("hold", 200, 3, vec![mark(MarkKind::Item, "Crate", 150, 1)]),
            "mast" => open_map("mast", 3, 200, Vec::new()),
            "largest" => open_map("largest", 128, 128, Vec::new()),
            "crowd" => {
                let name = "x".repeat(2048);
                let marks = vec![mark(MarkKind::Person, &name, 0, 0); 600];
                open_map("crowd", 1, 1, marks)
            }
            "nothing" => open_map("nothing", 0, 0, Vec::new()),
            "short" => {
                let mut look = deck();
                look.rows.pop();
                look
            }
            "ragged" => {
                let mut look = deck();
                look.rows[2] = "...".into();
                look
            }
            "odd" => {
                let mut look = deck();
                look.rows[0] = "..?.".into();
                look
            }
            "stray" => open_map("stray", 4, 3, vec![mark(MarkKind::Item, "Oar", 4, 0)]),
            "sunk" => open_map("sunk", 4, 3, vec![mark(MarkKind::Item, "Oar", 0, 3)]),
            _ => {
                return Err(AdapterError::UnknownEntity {
                    schema_id: "decks".into(),
                    id: map.clone(),
                })
            }
        })
    }
}

async fn ship(label: &str) -> Studio {
    Studio::open(label, &rom(), Arc::new(ShipAdapter::default())).await
}

async fn look(studio: &Studio, mut params: Value) -> Result<MapLookResponse, RuntimeError> {
    params["project_id"] = json!("p1");
    let reply = studio.call("map_look", params).await?;
    Ok(serde_json::from_value(reply).expect("reply"))
}

fn names(reply: &MapLookResponse) -> Vec<&str> {
    reply.look.marks.iter().map(|m| m.name.as_str()).collect()
}

fn window(x: u16, y: u16, width: u16, height: u16) -> MapWindow {
    MapWindow {
        x,
        y,
        width,
        height,
    }
}

async fn refusal(studio: &Studio, params: Value) -> String {
    let error = look(studio, params.clone()).await.expect_err("refused");
    assert_eq!(error.code(), "INVALID_PARAMS", "{params}");
    error.to_string()
}

#[tokio::test]
async fn map_look_returns_ground_and_marks() {
    let studio = ship("map-ground").await;
    let reply = look(&studio, json!({"map_id": "deck"}))
        .await
        .expect("look");
    assert_eq!((reply.project_id.as_str(), reply.rev), ("p1", 0));
    assert_eq!(reply.look.rows, ["....", ".##.", "...."]);
    assert_eq!(names(&reply), ["Rope", "Scout", "Notice", "Hatch"]);
    assert_eq!((reply.look.width, reply.look.height), (4, 3));
    assert_eq!(reply.window, window(0, 0, 4, 3));
}

#[tokio::test]
async fn a_window_cuts_rows_and_marks_but_keeps_map_coordinates() {
    let studio = ship("map-window").await;
    let asked = json!({"map_id": "deck", "x": 1, "y": 1, "width": 2, "height": 2});
    let reply = look(&studio, asked).await.expect("look");
    assert_eq!(reply.look.rows, ["##", ".."]);
    let at: Vec<_> = reply.look.marks.iter().map(|m| (m.x, m.y)).collect();
    assert_eq!(at, [(1, 1), (2, 2)]);
    assert_eq!((reply.look.width, reply.look.height), (4, 3));
    assert_eq!(reply.window, window(1, 1, 2, 2));
}

#[tokio::test]
async fn what_is_left_out_of_a_window_reaches_to_the_maps_edge() {
    let studio = ship("map-part").await;
    let asked = json!({"map_id": "deck", "x": 3});
    let reply = look(&studio, asked).await.expect("look");
    assert_eq!(reply.window, window(3, 0, 1, 3));
    assert_eq!(names(&reply), ["Hatch"]);
    let asked = json!({"map_id": "deck", "height": 1});
    let reply = look(&studio, asked).await.expect("look");
    assert_eq!(reply.window, window(0, 0, 4, 1));
    let asked = json!({"map_id": "hold", "x": 72});
    let reply = look(&studio, asked).await.expect("look");
    assert_eq!(reply.window, window(72, 0, 128, 3));
    assert_eq!(names(&reply), ["Crate"]);
}

#[tokio::test]
async fn a_window_is_at_most_128_by_128_and_inside_the_map() {
    let studio = ship("map-limits").await;
    for (map, size) in [("hold", "200 by 3"), ("mast", "3 by 200")] {
        let why = refusal(&studio, json!({"map_id": map})).await;
        assert_eq!(
            why,
            format!("This map is {size} squares, and you can see at most 128 by 128 at once. Ask for a window with x, y, width and height.")
        );
    }
    for asked in [
        json!({"map_id": "deck", "width": 129}),
        json!({"map_id": "deck", "height": 129}),
        json!({"map_id": "hold", "width": 129}),
    ] {
        let why = refusal(&studio, asked).await;
        assert_eq!(why, "width and height can be at most 128");
    }
    let asked = json!({"map_id": "hold", "height": 3});
    let why = refusal(&studio, asked).await;
    assert!(
        why.ends_with("Ask for a window with x, y, width and height."),
        "{why}"
    );
    let asked = json!({"map_id": "largest"});
    let reply = look(&studio, asked).await.expect("look");
    assert_eq!(reply.window, window(0, 0, 128, 128));

    for outside in [
        json!({"x": 4}),
        json!({"y": 3}),
        json!({"x": 3, "width": 2}),
        json!({"y": 1, "height": 3}),
        json!({"x": 65535, "width": 65535}),
    ] {
        let mut asked = outside;
        asked["map_id"] = json!("deck");
        let why = refusal(&studio, asked).await;
        assert!(
            why.contains("4 by 3") || why.contains("at most 128"),
            "{why}"
        );
    }
    for empty in ["width", "height"] {
        let why = refusal(&studio, json!({"map_id": "deck", empty: 0})).await;
        assert_eq!(why, "width and height must be at least 1");
    }
}

#[tokio::test]
async fn an_older_version_can_be_looked_at() {
    let studio = ship("map-older").await;
    let edits = json!([{"schema_id": "squares", "entity_id": "0",
        "fields": {"solid": {"kind": "u8", "value": 1}}}]);
    let proposal = studio.propose(0, edits).await.expect("propose");
    let commit = json!({"project_id": "p1", "proposal_id": proposal["id"]});
    studio.call("changes_commit", commit).await.expect("commit");
    let now = look(&studio, json!({"map_id": "deck"})).await.expect("now");
    assert_eq!((now.rev, now.look.rows[0].as_str()), (1, "#..."));
    let asked = json!({"map_id": "deck", "rev": 0});
    let before = look(&studio, asked).await.expect("before");
    assert_eq!((before.rev, before.look.rows[0].as_str()), (0, "...."));
}

#[tokio::test]
async fn an_answer_that_does_not_fit_its_own_size_is_refused() {
    let studio = ship("map-broken").await;
    for map in ["short", "ragged", "odd", "stray", "sunk", "nothing"] {
        let asked = json!({"map_id": map, "width": 1, "height": 1});
        let error = look(&studio, asked).await.expect_err(map);
        assert_eq!(error.code(), "INTERNAL", "{map}");
    }
}

#[tokio::test]
async fn a_map_that_is_not_there_or_not_readable_says_so() {
    let studio = ship("map-missing").await;
    let why = refusal(&studio, json!({"map_id": "bilge"})).await;
    assert_eq!(why, "There is no record bilge in decks");
    for (params, wanted) in [
        (json!({"map_id": " "}), "map_id can't be empty"),
        (json!({"map_id": "deck", "rev": -1}), "rev can't be below 0"),
    ] {
        assert_eq!(refusal(&studio, params).await, wanted);
    }

    let dungeon = Arc::new(DungeonAdapter::default());
    let studio = Studio::open("map-none", &DungeonAdapter::rom(), dungeon).await;
    let why = refusal(&studio, json!({"map_id": "deck"})).await;
    assert!(
        why.ends_with("Cartridge can't show maps for this game"),
        "{why}"
    );

    let unread = Arc::new(ShipAdapter { unreadable: true });
    let studio = Studio::open("map-unread", &rom(), unread).await;
    let error = look(&studio, json!({"map_id": "deck"})).await;
    assert_eq!(error.expect_err("no adapter").to_string(), "not a ship");
}

#[tokio::test]
async fn more_marks_than_one_reply_holds_are_refused() {
    let studio = ship("map-crowd").await;
    let why = refusal(&studio, json!({"map_id": "crowd"})).await;
    assert_eq!(
        why,
        "This part of the map holds too much to show at once. Ask for a smaller window."
    );
}

#[test]
fn agents_are_offered_map_look_as_a_read() {
    let dir = TempDir::new("map-agents");
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let _entered = runtime.enter();
    let (reg, _) = build_runtime(&dir.0, Arc::new(ShipAdapter::default()));
    let offered = reg.list_commands(&BTreeSet::new());
    let command = offered.iter().find(|c| c.name == "map_look");
    assert_eq!(command.map(|c| c.risk), Some(RiskLevel::ReadOnly));
}
