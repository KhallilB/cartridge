use serde_json::{json, Value};

use super::event_bundle_test::*;
use crate::adapters::gen3_script::{disassemble_script, Gen3ScriptConfig};
use crate::runtime::authoring::AuthoringReconcileResponse;
use crate::sdk::{DiagnosticSeverity, ScriptOp};

fn steps(name: &str, ops: &Value) -> Value {
    json!({"ref": name, "kind": "script", "schema_id": "map_scripts",
        "program": {"entry": "main", "blocks": [{"label": "main", "ops": ops}]}})
}

fn walk(actor: Value) -> Value {
    steps(
        "walk",
        &json!([
            {"op": "move_actor", "actor": actor, "steps": [{"direction": "up", "count": 2}]},
            {"op": "end"}
        ]),
    )
}

/// A trigger on `map` that runs the walk.
fn runs_it(map: &str) -> Value {
    create(
        "runs",
        "map_triggers",
        json!({"map_id": link(map), "x": u16_(1), "y": u16_(1), "var": u16_(0x4001),
            "script": {"$ref": "walk"}}),
    )
}

/// Who the saved walk moves, as the script itself says.
async fn moved(project: &Project, out: &AuthoringReconcileResponse) -> String {
    let id = &out.resolved_refs["walk"];
    let at = usize::from_str_radix(id.trim_start_matches("0x"), 16).expect("an address");
    let config = Gen3ScriptConfig::default();
    let program = disassemble_script(&project.rom().await, at, &config).expect("reads back");
    let mut ops = program.blocks.into_iter().flat_map(|block| block.ops);
    ops.find_map(|op| match op {
        ScriptOp::MoveActor { actor, .. } => Some(actor),
        _ => None,
    })
    .expect("moves someone")
}

fn warnings(out: &AuthoringReconcileResponse) -> Vec<&str> {
    let all = out.diagnostics.iter();
    all.filter(|d| d.severity == DiagnosticSeverity::Warning)
        .map(|d| d.code.as_str())
        .collect()
}

#[tokio::test]
async fn a_bundle_adds_someone_and_a_script_that_moves_them() {
    let mut project = Project::new().await;
    let guard = || json!({"$ref": "guard"});
    let out = project
        .save(json!([
            create(
                "guard",
                "map_npcs",
                json!({"map_id": link("0:0"), "x": u16_(0), "y": u16_(0)})
            ),
            walk(guard()),
            update(
                "talk",
                "map_events",
                guard(),
                json!({"script": {"$ref": "walk"}})
            ),
        ]))
        .await;
    assert_eq!(warnings(&out), [""; 0]);
    let id = &out.resolved_refs["guard"];
    assert_eq!(id, "0:0:2");
    let guard = project.read("map_events", id).await;
    assert_eq!(guard["local_id"], crate::sdk::FieldValue::U8(3));
    assert_eq!(moved(&project, &out).await, "actors:3");
}

#[tokio::test]
async fn a_persons_id_means_who_had_it_before_the_bundle() {
    let mut project = Project::new().await;
    let gone = || delete("gone", "map_events", json!("0:0:0"));
    let out = project
        .save(json!([gone(), walk(json!("0:0:1")), runs_it("0:0")]))
        .await;
    assert_eq!(moved(&project, &out).await, "actors:2");
    assert_eq!(warnings(&out), [""; 0]);

    let project = Project::new().await;
    let path = Some("/blocks/0/ops/0/actor".to_owned());
    for (what, bundle, code) in [
        (
            "gone before",
            json!([gone(), walk(json!("0:0:0"))]),
            "ENTITY_DELETED_IN_BUNDLE",
        ),
        (
            "gone after",
            json!([walk(json!("0:0:0")), gone()]),
            "ENTITY_DELETED_IN_BUNDLE",
        ),
        (
            "only in the bundle",
            json!([person("guard", "0:0", (0, 0)), walk(json!("0:0:2"))]),
            "ENTITY_REF_MISSING",
        ),
        (
            "nobody",
            json!([walk(json!("0:0:9"))]),
            "INVALID_ENTITY_REF",
        ),
        ("a map", json!([walk(json!("0:1"))]), "INVALID_ENTITY_REF"),
    ] {
        assert_eq!(
            project.codes(bundle).await,
            [(code.to_owned(), path.clone())],
            "{what}"
        );
    }
}

#[tokio::test]
async fn a_number_still_means_whoever_has_it_where_the_script_runs() {
    for (actor, number) in [
        ("actors:2", "actors:2"),
        ("2", "actors:2"),
        ("actors:255", "actors:255"),
    ] {
        let mut project = Project::new().await;
        let out = project
            .save(json!([walk(json!(actor)), runs_it("0:1")]))
            .await;
        assert_eq!(moved(&project, &out).await, number, "{actor}");
        assert_eq!(warnings(&out), [""; 0], "{actor}");
    }
}

#[tokio::test]
async fn a_script_that_may_run_on_another_map_comes_with_a_warning() {
    let project = Project::new().await;
    // Moved twice, and warned of once.
    let step =
        json!({"op": "move_actor", "actor": "0:0:1", "steps": [{"direction": "up", "count": 2}]});
    let by_id = || steps("walk", &json!([step, step, {"op": "end"}]));
    for (bundle, wanted) in [
        (json!([by_id(), runs_it("0:0")]), None),
        (
            json!([by_id(), runs_it("0:1")]),
            Some("ACTOR_ON_ANOTHER_MAP"),
        ),
        (json!([by_id()]), Some("ACTOR_MAP_UNKNOWN")),
    ] {
        let out = project.dry_run(&bundle).await;
        assert!(out.ok, "{:?}", out.diagnostics);
        assert_eq!(warnings(&out), Vec::from_iter(wanted));
        for warning in &out.diagnostics {
            assert_eq!(warning.resource_ref.as_deref(), Some("walk"));
            assert_eq!(warning.field_path.as_deref(), Some("/blocks/0/ops/0/actor"));
            assert!(
                warning.message.contains("Person 2 on Courtyard (0:0)"),
                "{}",
                warning.message
            );
        }
    }
}

#[tokio::test]
async fn a_script_step_only_takes_a_ref_to_the_kind_it_works_on() {
    let project = Project::new().await;
    let near = |schema: &str, id: &str| update("a", schema, json!(id), json!({"x": u16_(1)}));
    let by_ref = || json!({"$ref": "a"});
    let warp = steps(
        "walk",
        &json!([{"op": "warp", "map_ref": by_ref(), "x": 1, "y": 1}, {"op": "end"}]),
    );
    let fight = steps(
        "walk",
        &json!([{"op": "start_trainer_battle", "trainer_ref": by_ref()}, {"op": "end"}]),
    );
    let wild = steps(
        "walk",
        &json!([{"op": "start_wild_encounter", "species_ref": by_ref(), "level": 5}, {"op": "end"}]),
    );
    for (what, first, script, at) in [
        (
            "a door",
            near("map_warps", "0:0:0"),
            walk(by_ref()),
            "actor",
        ),
        (
            "a trigger",
            near("map_triggers", "0:1:0"),
            walk(by_ref()),
            "actor",
        ),
        (
            "a door as a map",
            near("map_warps", "0:0:0"),
            warp,
            "map_ref",
        ),
        (
            "a person as a trainer",
            near("map_events", "0:0:1"),
            fight,
            "trainer_ref",
        ),
        (
            "a person as a species",
            near("map_events", "0:0:1"),
            wild,
            "species_ref",
        ),
    ] {
        assert_eq!(
            project.codes(json!([first, script])).await,
            [(
                "REF_WRONG_KIND".to_owned(),
                Some(format!("/blocks/0/ops/0/{at}"))
            )],
            "{what}"
        );
    }
}

#[tokio::test]
async fn no_step_takes_the_last_part_of_a_longer_id() {
    let project = Project::new().await;
    for (op, at) in [
        (
            json!({"op": "start_trainer_battle", "trainer_ref": "0:0:1"}),
            "trainer_ref",
        ),
        (
            json!({"op": "start_trainer_battle", "trainer_ref": "0:1"}),
            "trainer_ref",
        ),
        (
            json!({"op": "start_wild_encounter", "species_ref": "0:0:1", "level": 5}),
            "species_ref",
        ),
        (
            json!({"op": "warp", "map_ref": "0:0:1", "x": 1, "y": 1}),
            "map_ref",
        ),
        (json!({"op": "set_flag", "flag": "0:0:1"}), "flag"),
    ] {
        let bundle = json!([steps("walk", &json!([op, {"op": "end"}]))]);
        assert_eq!(
            project.codes(bundle).await,
            [(
                "INVALID_SCRIPT_OPERAND".to_owned(),
                Some(format!("/blocks/0/ops/0/{at}"))
            )],
            "{op}"
        );
    }
}
