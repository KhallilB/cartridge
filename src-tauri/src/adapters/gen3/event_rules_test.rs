//! What one bundle, one batch and one record may do to maps, and what each says when it may not.

use serde_json::{json, Value};

use crate::adapters::gen3::event_bundle_test::*;
use crate::sdk::*;

#[tokio::test]
async fn one_value_set_twice_is_refused_whatever_bytes_it_takes() {
    let project = Project::new().await;
    let trigger = |name, value| {
        update(
            name,
            "map_triggers",
            json!("0:1:0"),
            json!({"value": u16_(value)}),
        )
    };
    let across = |name, x| update(name, "map_events", json!("0:0:0"), json!({"x": u16_(x)}));
    let to = |name, map| {
        update(
            name,
            "map_warps",
            json!("0:1:0"),
            json!({"dest_map": link(map)}),
        )
    };
    let FieldValue::U16(here) = project.read("map_events", "0:0:0").await["x"] else {
        panic!("across is a number");
    };
    for (what, bundle) in [
        // Only the high byte differs once the first is in.
        ("two bytes", json!([trigger("a", 1), trigger("b", 257)])),
        (
            "first is already so",
            json!([across("a", here), across("b", 4)]),
        ),
        (
            "a link that is already so",
            json!([to("a", "0:0"), to("b", "127:127")]),
        ),
    ] {
        let codes = project.codes(bundle).await;
        assert_eq!(codes[0].0, "CONFLICTING_CHANGE", "{what}");
    }
    let sight = |name, fields| update(name, "map_events", json!("0:0:0"), fields);
    // Someone who doesn't fight has no sight to read back.
    let unseen = json!([
        sight(
            "a",
            json!({"trainer_type": u16_(0), "trainer_range": u16_(0)})
        ),
        sight(
            "b",
            json!({"trainer_type": u16_(1), "trainer_range": u16_(3)})
        ),
    ]);
    assert_eq!(project.codes(unseen).await[0].0, "CONFLICTING_CHANGE");
    let same = project
        .dry_run(&json!([trigger("a", 257), trigger("b", 257)]))
        .await;
    assert!(same.ok, "{:?}", same.diagnostics);
}

fn upsert(name: &str, key: Value, fields: Value) -> Value {
    json!({"ref": name, "kind": "entity", "op": "upsert", "schema_id": "map_events",
        "match_key": key, "fields": fields})
}

#[tokio::test]
async fn nothing_reaches_whoever_moves_into_a_deleted_place() {
    let project = Project::new().await;
    let gone = || delete("gone", "map_events", json!("0:0:0"));
    let x = || json!({"x": u16_(5)});
    for (what, second) in [
        ("id", upsert("u", json!({"id": text("0:0:0")}), x())),
        ("map", upsert("u", json!({"map_id": link("0:0")}), x())),
        (
            "map and number",
            upsert("u", json!({"map_id": link("0:0"), "local_id": u8_(1)}), x()),
        ),
        (
            "update by ref",
            update("u", "map_events", json!({"$ref": "gone"}), x()),
        ),
        (
            "delete by ref",
            delete("u", "map_events", json!({"$ref": "gone"})),
        ),
        (
            "upsert by ref",
            upsert("u", json!({"id": {"$ref": "gone"}}), x()),
        ),
    ] {
        let bundle = json!([gone(), second]);
        let codes = match project
            .call("authoring_reconcile", project.bundle("dry_run", &bundle))
            .await
        {
            // A bundle that can't be read in order is refused before anything is tried.
            Err(problems) => problems.into_iter().map(|d| d.code).collect::<Vec<_>>(),
            Ok(_) => project
                .codes(bundle)
                .await
                .into_iter()
                .map(|(code, _)| code)
                .collect(),
        };
        assert_eq!(codes, ["ENTITY_DELETED_IN_BUNDLE"], "{what}");
    }
}

#[tokio::test]
async fn a_key_still_finds_the_others_after_a_delete() {
    let mut project = Project::new().await;
    let second = |x| {
        upsert(
            "u",
            json!({"map_id": link("0:0"), "local_id": u8_(2)}),
            json!({"x": u16_(x)}),
        )
    };
    let out = project
        .save(json!([
            delete("gone", "map_events", json!("0:0:0")),
            second(5)
        ]))
        .await;
    assert_eq!(out.resolved_refs["u"], "0:0:0");
    let stayed = project.read("map_events", "0:0:0").await;
    assert_eq!(
        (&stayed["local_id"], &stayed["x"]),
        (&FieldValue::U8(2), &FieldValue::U16(5))
    );
}

#[tokio::test]
async fn a_key_finds_a_link_that_was_sent_as_text() {
    let mut project = Project::new().await;
    let guard = || {
        json!([upsert(
            "g",
            json!({"map_id": text("0:0"), "local_id": u8_(9)}),
            json!({"x": u16_(3), "y": u16_(3)})
        )])
    };
    assert_eq!(
        project.save(guard()).await.planned_operations[0].resolved_op,
        "create"
    );
    let again = project.dry_run(&guard()).await;
    assert_eq!(again.planned_operations[0].resolved_op, "update");
    assert_eq!((again.ok, again.patch_count), (true, 0));
    assert_eq!(project.ids("map_events", "0:0").await.len(), 3);
}
