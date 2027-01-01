//! What one bundle, one batch and one record may do to maps, and what each says when it may not.

use serde_json::{json, Value};

use crate::adapters::gen3::event_bundle_test::*;
use crate::adapters::gen3::pictures::PictureSetConfig;
use crate::adapters::gen3_engine::Gen3Adapter;
use crate::practice_fixture::build_practice_game_for_authoring_with;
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

fn edit(schema: &str, id: &str, fields: Value) -> Value {
    json!({"schema_id": schema, "entity_id": id, "fields": fields})
}

/// `1:0` and `1:1` share a list of two people here.
fn two_on_a_shared_list() -> (Vec<u8>, Gen3Adapter) {
    build_practice_game_for_authoring_with(|rom, _| {
        rom.copy_within(0x2290..0x22A8, 0x22A8);
        rom[0x22A8] = 2;
        rom[0x2250] = 2;
        rom[0x2270] = 2;
    })
}

#[tokio::test]
async fn a_batch_never_splits_a_list_that_two_maps_share() {
    let project = Project::of(two_on_a_shared_list()).await;
    let across = |id| edit("map_events", id, json!({"x": u16_(0)}));
    let height = |id| edit("map_events", id, json!({"elevation": u8_(4)}));
    for (edits, can) in [
        (json!([across("1:0:0"), height("1:0:1")]), false),
        (json!([height("1:0:0"), height("1:0:1")]), false),
        (json!([across("1:0:0"), height("1:1:1")]), false),
        (json!([across("1:0:0"), across("1:0:1")]), true),
        (json!([height("1:0:0")]), true),
    ] {
        let preview = json!({"project_id": "p", "edits": edits});
        let preview = project
            .reg
            .dispatch("change_preview", preview, &project.ctx)
            .await;
        for record in preview.expect("preview")["records"]
            .as_array()
            .expect("records")
        {
            let why = record["error"].as_str();
            assert_eq!(why.is_none(), can, "{edits}: {why:?}");
            assert!(
                why.is_none_or(|why| why.contains("one at a time")),
                "{why:?}"
            );
        }
        let batch = json!({"project_id": "p", "request_id": edits.to_string(), "expected_revision": 0, "edits": edits});
        let asked = project
            .reg
            .dispatch("entity_batch_propose", batch, &project.ctx)
            .await;
        assert_eq!(asked.is_ok(), can, "{edits}");
    }
}

#[tokio::test]
async fn both_names_for_people_mean_the_same_record() {
    let mut project = Project::new().await;
    let flag = |schema, flag| edit(schema, "0:0:0", json!({"flag_id": u16_(flag)}));
    let edits = json!([flag("map_events", 1), flag("map_npcs", 256)]);
    for (command, params) in [
        ("change_preview", json!({"project_id": "p", "edits": edits})),
        (
            "entity_batch_propose",
            json!({"project_id": "p", "request_id": "b", "expected_revision": 0, "edits": edits}),
        ),
    ] {
        let refused = project.reg.dispatch(command, params, &project.ctx).await;
        let why = refused.expect_err(command).to_string();
        assert!(why.contains("twice"), "{command}: {why}");
    }

    let across = json!({"x": u16_(3)});
    let one = json!({"project_id": "p", "request_id": "one", "expected_revision": 0,
        "schema_id": "map_npcs", "entity_id": "0:0:1", "fields": across});
    let batch = json!({"project_id": "p", "request_id": "batch", "expected_revision": 0,
        "edits": [edit("map_npcs", "0:0:1", across.clone())]});
    for (command, params) in [("entity_propose", one), ("entity_batch_propose", batch)] {
        let stored = project
            .reg
            .dispatch(command, params, &project.ctx)
            .await
            .expect(command);
        let stored = stored["patch_json"].as_str().expect("stored");
        assert!(
            stored.contains("map_events") && !stored.contains("map_npcs"),
            "{stored}"
        );
    }

    let get = json!({"project_id": "p", "schema_id": "map_npcs", "entity_id": "0:0:1"});
    let get = project
        .reg
        .dispatch("entity_get", get, &project.ctx)
        .await
        .expect("get");
    assert_eq!(get["record"]["schema_id"], "map_events");
    let many = json!({"project_id": "p", "schema_id": "map_npcs", "entity_ids": ["0:0:1"]});
    let many = project
        .reg
        .dispatch("entity_get_batch", many, &project.ctx)
        .await
        .expect("batch");
    assert_eq!(many["records"][0]["schema_id"], "map_events");
    assert!(many["labels"][0].is_string(), "{many}");
    let search = json!({"project_id": "p", "schema_id": "map_npcs"});
    let search = project
        .reg
        .dispatch("entity_search", search, &project.ctx)
        .await;
    assert_eq!(search.expect("search")["schema_id"], "map_events");

    let made = json!([{"ref": "n", "kind": "entity", "op": "create", "schema_id": "map_npcs",
        "fields": {"map_id": link("0:0"), "x": u16_(1), "y": u16_(1)}}]);
    assert_eq!(
        project.save(made).await.planned_operations[0].schema_id,
        "map_events"
    );
}

#[tokio::test]
async fn showing_a_person_names_the_kind_the_app_knows() {
    let project = Project::new().await;
    let focus =
        json!({"project_id": "p", "entity_type": "map_npcs", "entity_id": "0:0:0", "summary": "s"});
    let open = json!({"project_id": "p", "pane": "records", "entity_type": "map_npcs", "entity_id": "0:0:0"});
    for (command, params) in [("agent_focus", focus), ("ui_navigate", open)] {
        let event = project
            .reg
            .dispatch(command, params, &project.ctx)
            .await
            .expect(command);
        assert_eq!(
            event["payload"]["entity_type"], "map_events",
            "{command}: {event}"
        );
    }
    let other =
        json!({"project_id": "p", "entity_type": "nothing", "entity_id": "1", "summary": "s"});
    let event = project
        .reg
        .dispatch("agent_focus", other, &project.ctx)
        .await
        .expect("as given");
    assert_eq!(event["payload"]["entity_type"], "nothing");
}

async fn view(project: &Project, schema: &str, id: &str) -> Value {
    let get = json!({"project_id": "p", "schema_id": schema, "entity_id": id});
    project
        .reg
        .dispatch("entity_get", get, &project.ctx)
        .await
        .expect("get")
}

#[tokio::test]
async fn a_record_says_what_a_shared_map_keeps_from_changing() {
    let project = Project::new().await;
    let shared = view(&project, "map_events", "0:2:0").await;
    for name in ["elevation", "movement_type", "trainer_type", "flag_id"] {
        let (limit, held) = (
            &shared["limits"][name],
            &shared["record"]["fields"][name]["value"],
        );
        assert_eq!((&limit["min"], &limit["max"]), (held, held), "{name}");
        assert!(
            limit["reason"]
                .as_str()
                .is_some_and(|why| why.contains("shares")),
            "{name}"
        );
    }
    for name in ["sprite", "script"] {
        let why = shared["availability"][name]["reason"].as_str();
        assert!(why.is_some_and(|why| why.contains("shares")), "{name}");
    }
    // These change for every map that shares the person, and the record says so.
    assert_eq!(shared["limits"]["x"]["reason"], Value::Null);
    let own = view(&project, "map_events", "0:0:0").await;
    assert_eq!(own["limits"].get("elevation"), None);
}

#[tokio::test]
async fn a_record_says_it_cant_move_to_another_map() {
    let project = Project::new().await;
    for (schema, id) in [
        ("map_events", "0:0:0"),
        ("map_warps", "0:1:0"),
        ("map_triggers", "0:1:0"),
    ] {
        let shown = view(&project, schema, id).await;
        let lock = &shown["availability"]["map_id"];
        let why = lock["reason"].as_str().expect(schema);
        assert!(why.contains("another map"), "{why}");
        assert_eq!(lock["state"], "not_stored");
        let edits = json!([edit(schema, id, json!({"map_id": link("0:2")}))]);
        let preview = json!({"project_id": "p", "edits": edits});
        let preview = project
            .reg
            .dispatch("change_preview", preview, &project.ctx)
            .await
            .expect("preview");
        assert!(preview["records"][0]["error"]
            .as_str()
            .is_some_and(|shown| shown.contains(why)));
    }
}

#[tokio::test]
async fn a_door_the_game_aims_while_running_holds_no_other_door_in_place() {
    let mut project = Project::new().await;
    let aimed = json!({"map_id": link("0:1"), "x": u16_(1), "y": u16_(1), "dest_map": link("0:0"), "dest_warp": u8_(127)});
    let away = json!({"dest_map": link("127:127"), "dest_warp": u8_(127)});
    project
        .save(json!([
            create("d", "map_warps", aimed),
            update("e", "map_warps", json!("0:1:0"), away)
        ]))
        .await;
    project
        .save(json!([delete("g", "map_warps", json!("0:0:0"))]))
        .await;
    assert_eq!(project.ids("map_warps", "0:0").await, Vec::<String>::new());
}

#[tokio::test]
async fn a_door_only_says_it_cant_change_where_it_cant() {
    let mut project = Project::new().await;
    let note = |rom: Vec<u8>, map: &str| {
        let look = project.adapter.map_look(&rom, &map.into()).expect("look");
        let door = look
            .marks
            .into_iter()
            .find(|m| m.kind == MarkKind::Door)
            .expect("door");
        assert_eq!(door.record, None);
        door.note
    };
    assert_eq!(
        note(project.rom().await, "0:1").as_deref(),
        Some("Goes to Courtyard (0:0).")
    );
    let away = json!({"dest_map": link("127:127"), "dest_warp": u8_(127)});
    project
        .save(json!([update("e", "map_warps", json!("0:1:0"), away)]))
        .await;
    let rom = project.rom().await;
    let look = project.adapter.map_look(&rom, &"0:1".into()).expect("look");
    let door = look
        .marks
        .iter()
        .find(|m| m.kind == MarkKind::Door)
        .expect("door");
    assert_eq!(door.note, None);

    // Two maps share this door, so it can't be changed.
    let (rom, adapter) = build_practice_game_for_authoring_with(|rom, _| {
        rom[0x20C1] = 1;
        rom.copy_within(0x2028..0x202C, 0x20C8);
    });
    let look = adapter.map_look(&rom, &"0:2".into()).expect("look");
    let door = look
        .marks
        .iter()
        .find(|m| m.kind == MarkKind::Door)
        .expect("door");
    assert_eq!(
        door.note.as_deref(),
        Some("Goes to Courtyard (0:0). Doors can't be changed yet.")
    );
}

#[tokio::test]
async fn ids_in_the_answer_are_the_ones_after_every_delete() {
    let mut project = Project::new().await;
    let out = project
        .save(json!([
            update(
                "second",
                "map_events",
                json!("0:0:1"),
                json!({"x": u16_(5)})
            ),
            person("new", "0:0", (0, 0)),
            delete("gone", "map_events", json!("0:0:0")),
            update(
                "later",
                "map_events",
                json!({"$ref": "new"}),
                json!({"elevation": u8_(4)})
            ),
        ]))
        .await;
    // Each asked value is looked for where its record is now, so the last one isn't refused.
    assert_eq!(out.resolved_refs["second"], "0:0:0");
    assert_eq!(out.resolved_refs["new"], "0:0:1");
    let ids: Vec<_> = out
        .planned_operations
        .iter()
        .map(|op| &*op.resolved_id)
        .collect();
    assert_eq!(ids, ["0:0:0", "0:0:1", "0:0:0", "0:0:1"]);
    assert_eq!(
        project.read("map_events", "0:0:0").await["x"],
        FieldValue::U16(5)
    );
}

#[tokio::test]
async fn a_value_is_still_kept_once_its_record_has_moved() {
    let project = Project::new().await;
    let x = |name, x| update(name, "map_events", json!("0:0:1"), json!({"x": u16_(x)}));
    let bundle = json!([
        x("a", 5),
        delete("gone", "map_events", json!("0:0:0")),
        x("b", 4)
    ]);
    assert_eq!(project.codes(bundle).await[0].0, "CONFLICTING_CHANGE");
}

#[tokio::test]
async fn a_saved_suggestion_that_names_a_map_as_text_still_loads() {
    let mut project = Project::new().await;
    let fields = json!({"map_id": text("0:0"), "x": u16_(3)});
    let one = json!({"project_id": "p", "request_id": "one", "expected_revision": 0,
        "schema_id": "map_events", "entity_id": "0:0:1", "fields": {"x": u16_(3)}});
    let asked = project
        .reg
        .dispatch("entity_propose", one, &project.ctx)
        .await
        .expect("ask");
    let mut stored: Value =
        serde_json::from_str(asked["patch_json"].as_str().expect("json")).expect("json");
    stored["fields"] = fields.clone();
    let draft = crate::runtime::writer::ProposalDraft {
        id: "old".into(),
        project_id: "p".into(),
        request_id: "old".into(),
        expected_revision: 0,
        patch_json: stored.to_string(),
        replaces: None,
    };
    let old = project.ctx.writer.propose(draft).await.expect("stored");
    let read = project
        .ctx
        .writer
        .get_proposal_with_now("p", &old.id)
        .await
        .expect("loads")
        .0;
    let read: Value = serde_json::from_str(&read.patch_json).expect("json");
    assert_eq!(read["fields"], fields);
    project.rev = project
        .ctx
        .writer
        .commit_proposal("p", &old.id)
        .await
        .expect("saves")
        .rev;
    assert_eq!(
        project.read("map_events", "0:0:1").await["x"],
        FieldValue::U16(3)
    );
}

#[tokio::test]
#[ignore = "only prints a time"]
async fn time_a_full_bundle() {
    let project = Project::new().await;
    let crowd: Vec<_> = (0..62)
        .map(|n| person(&format!("n{n}"), "0:0", (n % 6, n % 4)))
        .collect();
    let mut bundle = crowd;
    bundle.push(script("s", "HELLO"));
    bundle.push(delete("gone", "map_events", json!("0:0:0")));
    let start = std::time::Instant::now();
    let out = project.dry_run(&json!(bundle)).await;
    println!(
        "{} resources in {:.1?}, ok {}",
        bundle.len(),
        start.elapsed(),
        out.ok
    );
}

async fn four_doors(project: &mut Project) {
    let door = |name, x| {
        let ends = json!({"map_id": link("0:1"), "x": u16_(x), "y": u16_(0), "dest_map": link("0:0"), "dest_warp": u8_(0)});
        create(name, "map_warps", ends)
    };
    project
        .save(json!([door("a", 1), door("b", 2), door("c", 3)]))
        .await;
}

#[tokio::test]
async fn a_door_number_that_a_delete_could_shift_is_refused() {
    let mut project = Project::new().await;
    four_doors(&mut project).await;
    let gone = |nth: u8| delete("gone", "map_warps", json!(format!("0:1:{nth}")));
    let aim = |fields| update("aim", "map_warps", json!("0:0:0"), fields);
    let at = |nth| json!({"dest_map": link("0:1"), "dest_warp": u8_(nth)});
    let new = json!({"map_id": link("0:0"), "x": u16_(1), "y": u16_(1), "dest_map": link("0:1"), "dest_warp": u8_(2)});
    for (what, bundle, code) in [
        ("after", json!([gone(0), aim(at(2))]), "DOOR_NUMBER_UNCLEAR"),
        (
            "the one that is gone",
            json!([gone(2), aim(at(2))]),
            "DOOR_NUMBER_UNCLEAR",
        ),
        (
            "a number it had",
            json!([gone(0), aim(json!({"dest_map": link("0:1")}))]),
            "DOOR_NUMBER_UNCLEAR",
        ),
        (
            "a new door",
            json!([gone(1), create("n", "map_warps", new)]),
            "DOOR_NUMBER_UNCLEAR",
        ),
        ("before", json!([aim(at(2)), gone(0)]), "DOOR_STILL_USED"),
    ] {
        let out = project.dry_run(&bundle).await;
        let errors: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.severity == DiagnosticSeverity::Error)
            .collect();
        let [error] = &errors[..] else {
            panic!("{what}: {errors:?}");
        };
        assert_eq!(error.code, code, "{what}");
        let fix = error.suggested_fix.as_deref().expect("a fix");
        assert!(fix.contains("second suggestion"), "{what}: {fix}");
    }

    // Doors before the one that goes keep their numbers, and 127 is not a number of one.
    let away = json!({"map_id": link("0:0"), "x": u16_(1), "y": u16_(1), "dest_map": link("0:1"), "dest_warp": u8_(127)});
    let kept = json!([gone(2), aim(at(1)), create("n", "map_warps", away)]);
    project.save(kept).await;
    assert_eq!(
        project.read("map_warps", "0:0:0").await["dest_warp"],
        FieldValue::U8(1)
    );
    assert_eq!(
        project.read("map_warps", "0:1:1").await["x"],
        FieldValue::U16(1)
    );
}

#[tokio::test]
async fn a_map_that_shares_a_door_list_keeps_its_doors_when_another_loses_one() {
    let mut project = Project::of(build_practice_game_for_authoring_with(|rom, _| {
        // `1:0` lists the door of `0:1` too.
        rom[0x2251] = 1;
        rom.copy_within(0x2028..0x202C, 0x2258);
    }))
    .await;
    let to_other = json!({"dest_map": link("1:0"), "dest_warp": u8_(0)});
    project
        .save(json!([
            delete("gone", "map_warps", json!("0:1:0")),
            update("aim", "map_warps", json!("0:0:0"), to_other),
        ]))
        .await;
    assert_eq!(project.ids("map_warps", "0:1").await, Vec::<String>::new());
    assert_eq!(
        project.read("map_warps", "1:0:0").await["x"],
        FieldValue::U16(5)
    );
}

fn trigger(name: &str, x: u16) -> Value {
    create(
        name,
        "map_triggers",
        json!({"map_id": link("0:0"), "x": u16_(x), "y": u16_(1), "var": u16_(0x4001), "script": link("0x002078")}),
    )
}

/// Finds the trigger at `x` and sets the value it runs at.
fn keyed(x: u16) -> Value {
    json!({"ref": "k", "kind": "entity", "op": "upsert", "schema_id": "map_triggers",
        "match_key": {"map_id": link("0:0"), "x": u16_(x), "y": u16_(1)}, "fields": {"value": u16_(9)}})
}

#[tokio::test]
async fn a_key_means_the_record_that_fitted_it_before_the_bundle() {
    let mut project = Project::new().await;
    project
        .save(json!([trigger("a", 0), trigger("b", 1), trigger("c", 2)]))
        .await;
    let moved = |id: &str| update("m", "map_triggers", json!(id), json!({"x": u16_(2)}));
    let out = project.save(json!([moved("0:0:0"), keyed(2)])).await;
    assert_eq!(out.resolved_refs["k"], "0:0:2");
    assert_eq!(
        project.read("map_triggers", "0:0:0").await["value"],
        FieldValue::U16(0)
    );
    assert_eq!(
        project.read("map_triggers", "0:0:2").await["value"],
        FieldValue::U16(9)
    );

    // The same once a delete has moved the record up.
    let mut project = Project::new().await;
    project
        .save(json!([trigger("a", 0), trigger("b", 1), trigger("c", 2)]))
        .await;
    let gone = delete("gone", "map_triggers", json!("0:0:0"));
    let out = project.save(json!([gone, moved("0:0:1"), keyed(2)])).await;
    assert_eq!(out.resolved_refs["k"], "0:0:1");
    assert_eq!(
        project.read("map_triggers", "0:0:0").await["value"],
        FieldValue::U16(0)
    );
    assert_eq!(
        project.read("map_triggers", "0:0:1").await["value"],
        FieldValue::U16(9)
    );
}

#[tokio::test]
async fn a_key_that_only_fits_because_of_the_bundle_is_refused() {
    let mut project = Project::new().await;
    project.save(json!([trigger("a", 0)])).await;
    let moved = update("m", "map_triggers", json!("0:0:0"), json!({"x": u16_(2)}));
    for first in [trigger("new", 2), moved] {
        let codes = project.codes(json!([first, keyed(2)])).await;
        assert_eq!(
            codes,
            [(
                "KEY_FITS_ONLY_THIS_BUNDLE".into(),
                Some("/match_key".into())
            )]
        );
    }
    let added = json!({"ref": "u", "kind": "entity", "op": "update", "schema_id": "map_triggers",
        "id": {"$ref": "new"}, "fields": {"value": u16_(9)}});
    let out = project.dry_run(&json!([trigger("new", 2), added])).await;
    assert!(out.ok, "a $ref reaches it: {:?}", out.diagnostics);
}

#[tokio::test]
async fn a_ref_only_means_a_record_of_the_kind_asked_for() {
    let project = Project::new().await;
    let door = || update("door", "map_warps", json!("0:0:0"), json!({"x": u16_(1)}));
    let by_ref = || json!({"$ref": "door"});
    let x = || json!({"x": u16_(5)});
    for second in [
        update("u", "map_events", by_ref(), x()),
        delete("u", "map_events", by_ref()),
        upsert("u", json!({"id": by_ref()}), x()),
    ] {
        let codes = project.codes(json!([door(), second])).await;
        assert_eq!(codes[0].0, "REF_WRONG_KIND");
        assert_eq!(codes.len(), 1);
    }
    // Both names for people are one kind.
    let person = json!({"ref": "n", "kind": "entity", "op": "create", "schema_id": "map_npcs",
        "fields": {"map_id": link("0:0"), "x": u16_(1), "y": u16_(1)}});
    let out = project
        .dry_run(&json!([
            person,
            update(
                "u",
                "map_events",
                json!({"$ref": "n"}),
                json!({"elevation": u8_(4)})
            )
        ]))
        .await;
    assert!(out.ok, "{:?}", out.diagnostics);
}

/// A game whose first trainer picture can be replaced.
fn with_a_portrait() -> (Vec<u8>, Gen3Adapter) {
    const PACKED: usize = 0x3000;
    build_practice_game_for_authoring_with(|rom, profile| {
        // 32 bytes of nothing, stored as they are.
        rom[PACKED..PACKED + 4].copy_from_slice(&[0x10, 32, 0, 0]);
        let PictureSetConfig::CompressedTiles(tiles) = &profile.picture_sets["trainers"] else {
            panic!("packed pictures");
        };
        let packed = (0x0800_0000 + PACKED as u32).to_le_bytes();
        for slot in 0..3u8 {
            // Where it is, then its size for a picture, and its number.
            let (picture, colours) = ([32, 0, slot, 0], [slot, 0, 0, 0]);
            for (table, rest) in [(tiles.pictures, picture), (tiles.palettes, colours)] {
                let entry = table + usize::from(slot) * 8;
                rom[entry..entry + 8].copy_from_slice(&[packed, rest].concat());
            }
        }
    })
}

/// A picture for slot 0 of a set that isn't people's.
fn portrait(name: &str) -> Value {
    let mut picture = sprite(name, "0");
    picture["schema_id"] = json!("trainers");
    let red = [24u8, 0, 0, 255].repeat(8 * 8);
    picture["spec"]["input"]["data"] = json!({"width": 8, "height": 8, "bytes": red});
    picture
}

#[tokio::test]
async fn a_value_only_links_to_a_ref_of_its_own_kind() {
    let project = Project::of(with_a_portrait()).await;
    let out = project.dry_run(&json!([portrait("a")])).await;
    assert!(out.ok, "{:?}", out.diagnostics);
    let door = || update("a", "map_warps", json!("0:1:0"), json!({"x": u16_(1)}));
    let on_its_own = || json!({"$ref": "a"});
    let tagged = |kind: &str| json!({"kind": kind, "value": {"$ref": "a"}});
    let new = |field: &str, value: Value| {
        let mut new = person("b", "0:0", (1, 1));
        new["fields"][field] = value;
        new
    };
    let matched = |value: Value| {
        let key = json!({"map_id": link("0:0"), "sprite": value});
        upsert("b", key, json!({"x": u16_(1), "y": u16_(1)}))
    };
    for (first, second, at) in [
        (portrait("a"), new("sprite", on_its_own()), "/fields/sprite"),
        (
            portrait("a"),
            new("sprite", tagged("entity_ref")),
            "/fields/sprite/value",
        ),
        (
            portrait("a"),
            update(
                "b",
                "map_events",
                json!("0:0:0"),
                json!({"sprite": on_its_own()}),
            ),
            "/fields/sprite",
        ),
        (portrait("a"), matched(on_its_own()), "/match_key/sprite"),
        (
            sprite("a", "2"),
            new("script", on_its_own()),
            "/fields/script",
        ),
        (
            door(),
            new("map_id", tagged("text")),
            "/fields/map_id/value",
        ),
    ] {
        let codes = project.codes(json!([first, second])).await;
        let wrong = ("REF_WRONG_KIND".to_owned(), Some(at.to_owned()));
        assert_eq!(codes, [wrong], "{second}");
    }
    for value in [on_its_own(), tagged("entity_ref")] {
        let bundle = json!([sprite("a", "2"), new("sprite", value)]);
        let out = project.dry_run(&bundle).await;
        assert!(out.ok, "{:?}", out.diagnostics);
    }
}

#[tokio::test]
async fn links_on_a_map_come_with_names() {
    let project = Project::new().await;
    let edits = json!([
        edit("map_triggers", "0:1:0", json!({"script": link("0x001280")})),
        edit("map_events", "0:1:0", json!({"script": link("0x001280")})),
        edit(
            "map_warps",
            "0:1:0",
            json!({"dest_map": link("127:127"), "dest_warp": u8_(127)})
        ),
        edit("map_events", "0:0:1", json!({"sprite": link("1")})),
    ]);
    let preview = json!({"project_id": "p", "edits": edits});
    let preview = project
        .reg
        .dispatch("change_preview", preview, &project.ctx)
        .await
        .expect("preview");
    let names = |nth: usize, when: &str| preview["records"][nth][when]["names"].clone();
    for nth in [0, 1] {
        assert_eq!(
            names(nth, "before")["script"],
            "Person 1's script, Courtyard (0:1)"
        );
        assert_eq!(
            names(nth, "after")["script"],
            "Person 1's script, Courtyard (0:0)"
        );
        assert_eq!(names(nth, "after")["map_id"], "Courtyard (0:1)");
    }
    assert_eq!(names(2, "before")["dest_map"], "Courtyard (0:0)");
    assert_eq!(names(2, "after")["dest_map"], "A place the game picks");

    // A sprite goes by the name it has in a search.
    let person = &preview["records"][3];
    let schemas = project.adapter.schemas().iter();
    let mut fields = schemas.clone().flat_map(|schema| &schema.fields);
    let sprite = fields.find(|f| f.name == "sprite").expect("sprite");
    let FieldType::EntityRef { target_schema } = &sprite.field_type else {
        panic!("a link");
    };
    let rom = project.rom().await;
    let searched = |when: &str| {
        let sprite = &person[when]["record"]["fields"]["sprite"]["value"];
        let sprites = project
            .adapter
            .list_entities(&rom, target_schema)
            .expect("sprites");
        let found = sprites.into_iter().find(|s| *sprite == *s.id.as_str());
        found.expect("listed").label
    };
    assert_ne!(searched("before"), searched("after"));
    for when in ["before", "after"] {
        assert_eq!(names(3, when)["sprite"], searched(when), "{when}");
    }
}

#[tokio::test]
async fn a_batch_never_splits_lists_that_overlap() {
    let game = build_practice_game_for_authoring_with(|rom, _| {
        // `1:0` lists two people, and `1:1` only the second of them.
        rom.copy_within(0x2290..0x22A8, 0x22A8);
        rom[0x22A8] = 2;
        rom[0x2250] = 2;
        rom[0x2274..0x2278].copy_from_slice(&[0xA8, 0x22, 0, 0x08]);
    });
    let project = Project::of(game).await;
    let height = |id| edit("map_events", id, json!({"elevation": u8_(4)}));
    let across = |id| edit("map_events", id, json!({"x": u16_(0)}));
    for (edits, can) in [
        (json!([height("1:0:0"), height("1:0:1")]), false),
        (json!([height("1:0:1"), across("1:1:0")]), false),
        (json!([height("1:0:0"), height("0:0:0")]), true),
        (json!([across("1:0:0"), across("1:0:1")]), true),
    ] {
        let batch = json!({"project_id": "p", "request_id": edits.to_string(), "expected_revision": 0, "edits": edits});
        let asked = project
            .reg
            .dispatch("entity_batch_propose", batch, &project.ctx)
            .await;
        assert_eq!(asked.is_ok(), can, "{edits}: {asked:?}");
        if let Err(why) = asked {
            let why = why.to_string();
            assert!(
                why.contains("one at a time") && !why.contains("0x"),
                "{why}"
            );
        }
    }
}
