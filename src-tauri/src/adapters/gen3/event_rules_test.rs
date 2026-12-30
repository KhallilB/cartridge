//! What one bundle, one batch and one record may do to maps, and what each says when it may not.

use serde_json::json;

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
