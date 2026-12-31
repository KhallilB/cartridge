//! The last number, place or byte that still counts when people, doors and triggers change.

use std::collections::BTreeMap;

use serde_json::json;

use crate::adapters::gen3::event_bundle_test::*;
use crate::practice_fixture::{build_practice_game_for_authoring_with, PRACTICE_FREE_SPACE};
use crate::sdk::*;

#[tokio::test]
async fn an_id_one_past_the_last_is_nobody() {
    let project = Project::new().await;
    let rom = project.rom().await;
    let original = BaseProvenance {
        sha256: &project.adapter.profile().base_sha256,
        rom: &rom,
    };
    let schema_id = String::from("map_events");
    let id = EntityId::from("0:0:2");
    let changes = BTreeMap::from([("x".into(), FieldValue::U16(1))]);
    for change in [
        AuthoringMutation::Update {
            schema_id: schema_id.clone(),
            id: id.clone(),
            changes,
        },
        AuthoringMutation::Delete { schema_id, id },
    ] {
        let staged = project
            .adapter
            .stage_authoring_mutation(&rom, &change, Some(original));
        let is_nobody = matches!(staged, Err(AdapterError::UnknownEntity { .. }));
        assert!(is_nobody, "{staged:?}");
    }
}

#[tokio::test]
async fn a_value_that_is_already_there_is_never_refused() {
    const OUTSIDE: u16 = 600;
    let game = build_practice_game_for_authoring_with(|rom, _| {
        rom[0x1204..0x1206].copy_from_slice(&OUTSIDE.to_le_bytes());
    });
    let mut project = Project::of(game).await;
    let across = |x| {
        let fields = json!({"x": u16_(x), "elevation": u8_(4)});
        json!([update("a", "map_events", json!("0:0:0"), fields)])
    };
    let refused = project.codes(across(OUTSIDE + 1)).await;
    assert_eq!(refused[0].0, "FIELD_OUT_OF_RANGE");
    project.save(across(OUTSIDE)).await;
    let person = project.read("map_events", "0:0:0").await;
    assert_eq!(person["elevation"], FieldValue::U8(4));
}

#[tokio::test]
async fn nobody_new_gets_number_0() {
    let project = Project::new().await;
    let fields = json!({"map_id": text("0:0"), "x": u16_(1), "y": u16_(1), "local_id": u8_(0)});
    let codes = project.codes(json!([create("a", "map_events", fields)]));
    let path = Some("/fields/local_id".to_owned());
    assert_eq!(codes.await, [("LOCAL_ID_TAKEN".to_owned(), path)]);
}

#[tokio::test]
async fn a_door_can_only_lead_to_itself_when_it_is_there() {
    let project = Project::new().await;
    let to_second = json!({"dest_map": link("0:1"), "dest_warp": u8_(1)});
    let bundle = json!([update("a", "map_warps", json!("0:1:0"), to_second)]);
    assert_eq!(project.codes(bundle).await[0].0, "ENTITY_REF_MISSING");
    let new = |door| {
        let fields = json!({"map_id": text("0:1"), "x": u16_(1), "y": u16_(1),
            "dest_map": link("0:1"), "dest_warp": u8_(door)});
        json!([create("a", "map_warps", fields)])
    };
    assert!(project.dry_run(&new(1)).await.ok, "to itself");
    assert_eq!(project.codes(new(2)).await[0].0, "ENTITY_REF_MISSING");
}

#[tokio::test]
async fn a_list_that_shrank_after_it_moved_doesnt_grow_over_what_came_next() {
    let game = build_practice_game_for_authoring_with(|_, profile| {
        profile.free_space[0].guard_bytes = 0;
    });
    let mut project = Project::of(game).await;
    project.save(json!([person("a", "0:0", (0, 0))])).await;
    let gone = |id: &str| delete(&format!("gone{}", &id[4..]), "map_events", json!(id));
    project.save(json!([gone("0:0:2"), gone("0:0:1")])).await;
    let talk = json!({"script": {"$ref": "talk"}});
    let bundle = json!([
        script("talk", "HELLO"),
        update("b", "map_events", json!("0:1:0"), talk)
    ]);
    let out = project.save(bundle).await;
    let id = &out.resolved_refs["talk"];
    let at = usize::from_str_radix(&id[2..], 16).expect("an address");
    let second = PRACTICE_FREE_SPACE.start + 24;
    assert!((second..second + 24).contains(&at), "{id} follows the list");

    let words = at..at + 8;
    let before = project.rom().await[words.clone()].to_vec();
    project.save(json!([person("c", "0:0", (5, 3))])).await;
    assert_eq!(project.rom().await[words], before);
    assert_eq!(project.ids("map_events", "0:0").await.len(), 2);
}

#[tokio::test]
async fn a_script_in_free_space_is_only_named_by_its_start() {
    let mut project = Project::new().await;
    let out = project.save(json!([script("talk", "HELLO")])).await;
    let id = out.resolved_refs["talk"].clone();
    let at = usize::from_str_radix(&id[2..], 16).expect("an address");
    let runs = |id: &str| {
        let fields = json!({"script": link(id)});
        json!([update("a", "map_events", json!("0:0:0"), fields)])
    };
    // The next byte starts a command too.
    let inside = project.codes(runs(&format!("0x{:06X}", at + 1))).await;
    assert_eq!(inside[0].0, "ENTITY_REF_MISSING");
    assert!(project.dry_run(&runs(&id)).await.ok);
}

#[tokio::test]
async fn a_sprite_has_one_id() {
    let project = Project::new().await;
    let wears = |id: &str| {
        let fields = json!({"sprite": link(id)});
        json!([update("a", "map_events", json!("0:0:0"), fields)])
    };
    assert!(project.dry_run(&wears("2")).await.ok);
    for id in ["02", "+2"] {
        let codes = project.codes(wears(id)).await;
        assert_eq!(codes[0].0, "ENTITY_REF_MISSING", "{id}");
    }
}
