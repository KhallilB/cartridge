use serde_json::{json, Value};

use super::event_bundle_test::*;
use crate::runtime::registry::RuntimeError;
use crate::sdk::FieldValue;

/// A suggestion as the app reads it, but for its times. `src/approvals/bundles.test.tsx` reads it too.
const SUGGESTION: &str = include_str!("../../../../fixtures/shared/bundle-suggestion.json");

async fn call(project: &Project, command: &str, params: Value) -> Result<Value, RuntimeError> {
    let mut params = params;
    params["project_id"] = json!("p");
    project.reg.dispatch(command, params, &project.ctx).await
}

#[tokio::test]
async fn a_bundle_goes_from_the_agent_to_the_app_and_into_the_saved_game() {
    let project = Project::new().await;
    let bundle = project.bundle(
        "propose",
        &json!([
            delete("Take Person 1 away", "map_events", json!("0:0:0")),
            update(
                "Move Person 2",
                "map_events",
                json!("0:0:1"),
                json!({"x": u16_(5)})
            ),
            person("Add a guard", "0:0", (0, 0)),
        ]),
    );
    let answer = call(&project, "authoring_reconcile", bundle).await;
    assert_eq!(answer.expect("suggested")["ok"], true);

    let listed = call(&project, "proposal_list", json!({})).await;
    let mut listed = listed.expect("list");
    let [suggestion] = listed.as_array_mut().expect("a list").as_mut_slice() else {
        panic!("one suggestion");
    };
    let id = suggestion["id"].clone();
    for time in ["created_at", "expires_at"] {
        assert!(suggestion[time].as_i64().is_some_and(|at| at > 0), "{time}");
        suggestion[time] = json!(0);
    }
    let known: Value = serde_json::from_str(SUGGESTION).expect("fixture");
    assert!(
        *suggestion == known,
        "Put this in fixtures/shared/bundle-suggestion.json:\n{suggestion:#}"
    );

    let saved = call(&project, "changes_commit", json!({"proposal_id": id})).await;
    assert_eq!(saved.expect("saved")["rev"], 1);

    let mut again = Project::opened(project.dir.clone(), project.adapter.clone());
    again.rev = 1;
    let opened = call(&again, "project_open", json!({})).await;
    assert_eq!(opened.expect("opens")["project"]["head_rev"], 1);
    assert!(again.is_known().await);
    assert_eq!(again.ids("map_events", "0:0").await, ["0:0:0", "0:0:1"]);
    let moved = again.read("map_events", "0:0:0").await;
    assert_eq!(
        (&moved["local_id"], &moved["x"]),
        (&FieldValue::U8(2), &FieldValue::U16(5))
    );
    let guard = json!({"schema_id": "map_events", "entity_id": "0:0:1"});
    let guard = call(&again, "entity_get", guard).await.expect("the guard");
    assert_eq!(guard["record"]["fields"]["x"]["value"], 0);
}
