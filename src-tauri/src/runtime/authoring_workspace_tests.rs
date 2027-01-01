//! End-to-end dry runs on a made-up folder on disk.

use std::fs;
use std::path::Path;

use super::*;
use crate::adapters::decomp_gen3::tests::{
    emerald, expansion, moves, scripts, sprites, Folder as Memory, HOLLOW,
};
use crate::adapters::decomp_gen3::DecompGen3Adapter;
use crate::adapters::gba_platform::GbaPlatformAdapter;
use crate::homebrew_fixture::build_homebrew_rom;
use crate::persistence::store::ProjectStore;
use crate::runtime::events::EventBus;
use crate::runtime::registry::CallerKind;
use crate::runtime::writer::ProjectWriter;

const SCRIPTS: &str = "data/maps/HollowFen/scripts.inc";

struct Studio {
    /// Holds the project store and the folder, which are deleted with it.
    dir: tempfile::TempDir,
    commands: CommandRegistry,
    context: CommandContext,
}

impl Studio {
    async fn with(folder: Memory) -> Self {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path().join("game");
        for (path, bytes) in &folder.files {
            let at = root.join(path);
            fs::create_dir_all(at.parent().expect("parent")).expect("folders");
            fs::write(at, bytes).expect("write");
        }
        let store = ProjectStore::open_unchecked(&dir.path().join("store")).expect("store");
        let events = EventBus::default();
        let writer = ProjectWriter::spawn(store, events.clone()).expect("writer");
        let rom = build_homebrew_rom();
        writer
            .create_project("p1", "Fen", &rom)
            .await
            .expect("project");
        let workspaces =
            SourceWorkspaceRegistry::new().with_adapters(vec![Arc::new(DecompGen3Adapter)]);
        workspaces
            .register_workspace("p1", root, Vec::new())
            .expect("register");
        let mut commands = CommandRegistry::new();
        register_authoring_commands_with_workspaces(
            &mut commands,
            Arc::new(GbaPlatformAdapter::new()),
            AdapterCatalog::new(Vec::new()),
            Arc::new(workspaces),
        )
        .expect("commands");
        let context = CommandContext {
            caller: CallerKind::Ui,
            active_capabilities: BTreeSet::new(),
            writer,
            events,
        };
        Self {
            dir,
            commands,
            context,
        }
    }

    fn root(&self) -> std::path::PathBuf {
        self.dir.path().join("game")
    }

    async fn ask(&self, mode: &str, resources: Value) -> Result<Value, Vec<AuthoringDiagnostic>> {
        let params = json!({"project_id": "p1", "expected_revision": 0, "mode": mode, "resources": resources});
        let answer = self
            .commands
            .dispatch("authoring_reconcile", params, &self.context)
            .await;
        answer.map_err(|e| match e {
            RuntimeError::AuthoringValidation { diagnostics, .. } => diagnostics,
            other => panic!("{other:?}"),
        })
    }

    async fn dry_run(&self, resources: Value) -> Value {
        let before = on_disk(&self.root());
        let answer = self.ask("dry_run", resources).await.expect("answer");
        assert_eq!(
            on_disk(&self.root()),
            before,
            "a dry run wrote to the folder"
        );
        answer
    }

    /// The codes of the problems that stop a request.
    async fn refusals(&self, resources: Value) -> Vec<String> {
        let answer = self.dry_run(resources).await;
        assert_eq!(
            (&answer["ok"], &answer["file_changes"]),
            (&json!(false), &json!([]))
        );
        codes(&answer)
    }
}

fn codes(answer: &Value) -> Vec<String> {
    let all = answer["diagnostics"].as_array().expect("diagnostics");
    let errors = all.iter().filter(|d| d["severity"] == "error");
    errors
        .map(|d| d["code"].as_str().expect("code").to_string())
        .collect()
}

fn on_disk(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut all = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).expect("list") {
            let path = entry.expect("entry").path();
            if path.is_dir() && !path.is_symlink() {
                folders.push(path);
            } else {
                let name = path
                    .strip_prefix(root)
                    .expect("inside")
                    .to_string_lossy()
                    .into_owned();
                all.insert(name, fs::read(&path).unwrap_or_default());
            }
        }
    }
    all
}

fn person(name: &str, x: i16, look: Value) -> Value {
    json!({
        "ref": name, "kind": "entity", "op": "create", "schema_id": "map_npcs",
        "fields": {
            "map_id": {"kind": "entity_ref", "value": "MAP_HOLLOW_FEN"},
            "x": {"kind": "i16", "value": x},
            "y": {"kind": "i16", "value": 1},
            "sprite": look
        }
    })
}

fn change(name: &str, id: &str, field: &str, value: Value) -> Value {
    json!({"ref": name, "kind": "entity", "op": "update", "schema_id": "map_events", "id": id, "fields": {field: value}})
}

fn delete(name: &str, id: &str) -> Value {
    json!({"ref": name, "kind": "entity", "op": "delete", "schema_id": "map_events", "id": id})
}

fn keeper() -> Value {
    json!({"kind": "text", "value": "OBJ_EVENT_GFX_MOTH_KEEPER"})
}

#[tokio::test]
async fn two_changes_to_one_file_become_one_change_from_what_is_on_disk() {
    let studio = Studio::with(emerald()).await;
    let answer = studio
        .dry_run(json!([
            change(
                "a",
                "MAP_HOLLOW_FEN:0",
                "x",
                json!({"kind": "i16", "value": 6})
            ),
            person("b", 2, keeper()),
            change(
                "c",
                "MAP_HOLLOW_FEN:1",
                "y",
                json!({"kind": "i16", "value": 3})
            ),
        ]))
        .await;
    assert_eq!(answer["ok"], true, "{answer:#}");
    let files = answer["file_changes"].as_array().expect("files");
    assert_eq!(files.len(), 1);
    let old = fs::read(studio.root().join(HOLLOW)).expect("map");
    assert_eq!(files[0]["expected_sha256"], sha256_hex(&old));
    let diff = files[0]["diff"].as_str().expect("diff");
    for line in [
        "-      \"x\": 3,",
        "+      \"x\": 6,",
        "+      \"y\": 3,",
        "+      \"x\": 2,",
    ] {
        assert!(diff.contains(line), "{line} isn't in {diff}");
    }
}

#[tokio::test]
async fn resources_that_undo_each_other_are_refused() {
    let studio = Studio::with(emerald()).await;
    let x = |n: i16| json!({"kind": "i16", "value": n});
    let lamp = json!({"kind": "text", "value": "OBJ_EVENT_GFX_LAMP_GIRL"});
    let (first, last) = ("MAP_HOLLOW_FEN:0", "MAP_HOLLOW_FEN:1");
    let conflict = ["CONFLICTING_CHANGE"];
    for bundle in [
        json!([change("a", first, "x", x(5)), change("b", first, "x", x(6))]),
        json!([
            change("a", first, "sprite", lamp.clone()),
            change("b", first, "graphics_id", keeper())
        ]),
        json!([change("a", last, "x", x(5)), delete("b", last)]),
        json!([delete("a", last), delete("b", last)]),
    ] {
        assert_eq!(studio.refusals(bundle.clone()).await, conflict, "{bundle}");
    }
    let agree = json!([
        change("a", first, "x", x(5)),
        change("b", first, "x", json!({"kind": "u8", "value": 5}))
    ]);
    assert_eq!(studio.dry_run(agree).await["ok"], true);
    let mut points = person("a", 2, keeper());
    points["fields"]["script"] = json!({"$ref": "b"});
    let problems = studio
        .ask("dry_run", json!([points, delete("b", last)]))
        .await
        .expect_err("refused");
    assert_eq!(problems[0].code, "ENTITY_DELETED_IN_BUNDLE");

    let mut both = change("a", first, "sprite", lamp.clone());
    both["fields"]["graphics_id"] = lamp;
    assert_eq!(studio.dry_run(json!([both.clone()])).await["ok"], true);
    both["fields"]["graphics_id"] = keeper();
    assert_eq!(studio.refusals(json!([both])).await, ["CONFLICTING_FIELDS"]);
}

fn trigger(name: &str, x: i16) -> Value {
    json!({
        "ref": name, "kind": "entity", "op": "create", "schema_id": "map_triggers",
        "fields": {
            "map_id": {"kind": "entity_ref", "value": "MAP_HOLLOW_FEN"},
            "x": {"kind": "i16", "value": x},
            "y": {"kind": "i16", "value": 1},
            "var": {"kind": "text", "value": "VAR_FEN_STATE"},
            "script": {"kind": "entity_ref", "value": "HollowFen_EventScript_Keeper"}
        }
    })
}

/// A bundle entry about something already on the map.
fn on(schema: &str, mut entry: Value) -> Value {
    entry["schema_id"] = json!(schema);
    entry
}

fn upsert(name: &str, schema: &str, key: Value, fields: Value) -> Value {
    json!({"ref": name, "kind": "entity", "op": "upsert", "schema_id": schema, "match_key": key, "fields": fields})
}

/// Hollow Fen with a second trigger, at 6 across.
fn two_triggers() -> Memory {
    let mut folder = emerald();
    let one = "\"script\": \"HollowFen_EventScript_Keeper\"\n    }\n  ],\n  \"bg_events\"";
    let two = one.replace(
        "    }\n  ]",
        "    },\n    {\n      \"type\": \"trigger\",\n      \"x\": 6,\n      \"y\": 6,\n      \"elevation\": 3,\n      \"var\": \"VAR_FEN_STATE\",\n      \"var_value\": \"0\",\n      \"script\": \"HollowFen_EventScript_Keeper\"\n    }\n  ]",
    );
    folder.edit(HOLLOW, one, &two);
    folder
}

#[tokio::test]
async fn ids_and_keys_mean_the_records_as_they_were_before_the_bundle() {
    let studio = Studio::with(emerald()).await;
    let x = |n: i16| json!({"kind": "i16", "value": n});
    let y = || json!({"y": {"kind": "i16", "value": 2}});
    let (first, new) = ("MAP_HOLLOW_FEN:0", "MAP_HOLLOW_FEN:1");
    let changes = on("map_triggers", change("b", new, "x", x(4)));
    let removes = on("map_triggers", delete("b", new));
    for second in [changes, removes] {
        let bundle = json!([trigger("a", 2), second]);
        assert_eq!(studio.refusals(bundle).await, ["ENTITY_REF_MISSING"]);
    }
    let fits = upsert("b", "map_triggers", json!({"x": x(2)}), y());
    let bundle = json!([trigger("a", 2), fits]);
    assert_eq!(studio.refusals(bundle).await, ["KEY_FITS_ONLY_THIS_BUNDLE"]);
    for by_ref in [
        json!({"ref": "b", "kind": "entity", "op": "update", "schema_id": "map_triggers", "id": {"$ref": "a"}, "fields": {"value": {"kind": "text", "value": "1"}}}),
        upsert(
            "b",
            "map_triggers",
            json!({"id": {"$ref": "a"}}),
            json!({"value": {"kind": "text", "value": "1"}}),
        ),
    ] {
        let answer = studio.dry_run(json!([trigger("a", 2), by_ref])).await;
        assert_eq!(answer["resolved_refs"]["b"], new, "{answer:#}");
    }

    // The key fits who stood there before, whatever the bundle has done to them since.
    let moved = on("map_triggers", change("a", first, "x", x(2)));
    let keyed = upsert("b", "map_triggers", json!({"x": x(5)}), y());
    for bundle in [json!([moved, keyed]), json!([keyed, moved])] {
        let answer = studio.dry_run(bundle).await;
        assert_eq!(answer["ok"], true, "{answer:#}");
        assert_eq!(answer["resolved_refs"]["b"], first);
        assert_eq!(answer["planned_operations"][1]["resolved_op"], "update");
    }
}

#[tokio::test]
async fn a_ref_only_means_a_record_of_the_kind_asked_for() {
    let studio = Studio::with(emerald()).await;
    let fields = json!({"y": {"kind": "i16", "value": 2}});
    let by_ref = |schema: &str| {
        let mut change = change("b", "", "y", fields["y"].clone());
        change["id"] = json!({"$ref": "a"});
        let key = json!({"id": {"$ref": "a"}});
        [on(schema, change), upsert("b", schema, key, fields.clone())]
    };
    for second in by_ref("map_triggers") {
        let bundle = json!([person("a", 2, keeper()), second]);
        assert_eq!(studio.refusals(bundle).await, ["REF_WRONG_KIND"]);
    }
    // Both names for people mean the same kind.
    let mut same = person("a", 2, keeper());
    same["fields"]["y"] = fields["y"].clone();
    for second in by_ref("map_events") {
        let answer = studio.dry_run(json!([same, second])).await;
        assert_eq!(answer["ok"], true, "{answer:#}");
        assert_eq!(answer["planned_operations"][0]["schema_id"], "map_events");
    }
}

#[tokio::test]
async fn a_ref_inside_a_tagged_value_is_treated_like_a_plain_one() {
    let studio = Studio::with(two_triggers()).await;
    let y = json!({"kind": "i16", "value": 2});
    let first = "MAP_HOLLOW_FEN:0";
    let mut taken = Vec::new();
    for tag in ["entity_ref", "text", "enum"] {
        let inside = json!({"kind": tag, "value": {"$ref": "a"}});
        let keyed = |schema: &str| {
            let key = json!({"id": inside});
            upsert("b", schema, key, json!({"y": y}))
        };
        for (from, to) in [
            ("map_warps", "map_events"),
            ("map_events", "map_triggers"),
            ("map_triggers", "map_warps"),
        ] {
            let bundle = json!([on(from, change("a", first, "y", y.clone())), keyed(to)]);
            if codes(&studio.dry_run(bundle).await) != ["REF_WRONG_KIND"] {
                taken.push((tag, from, to));
            }
        }
        let mut same = keyed("map_triggers");
        same["fields"] = json!({"value": {"kind": "text", "value": "1"}});
        let answer = studio.dry_run(json!([trigger("a", 2), same])).await;
        assert_eq!(answer["ok"], true, "{tag}: {answer:#}");
        assert_eq!(answer["resolved_refs"]["b"], "MAP_HOLLOW_FEN:2");

        let mut by_id = on("map_triggers", change("b", "", "y", y.clone()));
        by_id["id"] = inside;
        let bundle = json!([on("map_warps", change("a", first, "y", y.clone())), by_id]);
        assert_eq!(studio.refusals(bundle).await, ["INVALID_ENTITY_ID"]);
    }
    assert_eq!(taken, []);
}

#[tokio::test]
async fn a_link_only_takes_a_ref_to_the_kind_it_links_to() {
    let studio = Studio::with(emerald()).await;
    let one = || json!({"kind": "i16", "value": 1});
    let here = "MAP_HOLLOW_FEN:0";
    let to = |target: Value| json!({"dest_map": {"kind": "entity_ref", "value": "MAP_HOLLOW_FEN"}, "dest_warp": target});
    let new_door = |name: &str, target: Value| {
        let mut fields = to(target);
        fields["map_id"] = fields["dest_map"].clone();
        (fields["x"], fields["y"]) = (one(), one());
        json!({"ref": name, "kind": "entity", "op": "create", "schema_id": "map_warps", "fields": fields})
    };
    let old_door = |target: Value| {
        let mut door = on("map_warps", change("door", here, "x", one()));
        door["fields"] = to(target);
        door
    };
    let keyed_door = |target: Value| {
        let mut door = new_door("door", json!({"kind": "text", "value": "0"}));
        door["op"] = json!("upsert");
        door["match_key"] = json!({"dest_warp": target});
        door["fields"]
            .as_object_mut()
            .expect("fields")
            .remove("dest_warp");
        door
    };
    let by_ref = || json!({"$ref": "a"});
    let inside = || json!({"kind": "text", "value": {"$ref": "a"}});
    let mut taken = Vec::new();
    for kind in ["map_events", "map_triggers"] {
        for (what, door) in [
            ("new", new_door("door", by_ref())),
            ("new, inside a value", new_door("door", inside())),
            ("existing", old_door(by_ref())),
            ("by key", keyed_door(by_ref())),
        ] {
            let bundle = json!([on(kind, change("a", here, "y", one())), door]);
            if codes(&studio.dry_run(bundle).await) != ["REF_WRONG_KIND"] {
                taken.push((kind, what));
            }
        }
    }
    assert_eq!(taken, []);
    let mut talks = trigger("b", 2);
    talks["fields"]["script"] = by_ref();
    let bundle = json!([person("a", 2, keeper()), talks]);
    assert_eq!(studio.refusals(bundle).await, ["REF_WRONG_KIND"]);

    let first = new_door("a", json!({"kind": "text", "value": "0"}));
    for (door, id) in [
        (new_door("door", by_ref()), "MAP_HOLLOW_FEN:2"),
        (old_door(by_ref()), here),
    ] {
        let answer = studio.dry_run(json!([first, door])).await;
        assert_eq!(answer["resolved_refs"]["door"], id, "{answer:#}");
        let diff = answer["file_changes"][0]["diff"].as_str().expect("diff");
        let mut lines = diff
            .lines()
            .filter(|l| l.contains("\"dest_warp_id\": \"1\""));
        assert!(lines.any(|line| !line.starts_with('-')), "{diff}");
    }
}

#[tokio::test]
async fn ids_in_the_answer_are_the_ones_after_every_delete() {
    let studio = Studio::with(two_triggers()).await;
    let gone = on("map_triggers", delete("gone", "MAP_HOLLOW_FEN:0"));
    let x = json!({"kind": "i16", "value": 7});
    let later = on("map_triggers", change("later", "MAP_HOLLOW_FEN:1", "x", x));
    let new = trigger("new", 2);
    let someone = change(
        "someone",
        "MAP_HOLLOW_FEN:1",
        "y",
        json!({"kind": "i16", "value": 3}),
    );
    let answer = studio.dry_run(json!([gone, later, new, someone])).await;
    assert_eq!(answer["ok"], true, "{answer:#}");
    assert_eq!(
        answer["resolved_refs"],
        json!({
            "gone": "MAP_HOLLOW_FEN:0", "later": "MAP_HOLLOW_FEN:0",
            "new": "MAP_HOLLOW_FEN:1", "someone": "MAP_HOLLOW_FEN:1"
        })
    );
    for planned in answer["planned_operations"].as_array().expect("planned") {
        let name = planned["resource_ref"].as_str().expect("name");
        assert_eq!(planned["resolved_id"], answer["resolved_refs"][name]);
    }
    let diff = answer["file_changes"][0]["diff"].as_str().expect("diff");
    for line in [
        "-      \"x\": 5,",
        "-      \"x\": 6,",
        "+      \"x\": 7,",
        "+      \"x\": 2,",
    ] {
        assert!(diff.contains(line), "{line} isn't in {diff}");
    }
    let reordered = studio.dry_run(json!([later, new, someone, gone])).await;
    assert_eq!(reordered["file_changes"], answer["file_changes"]);

    let gone = || on("map_triggers", delete("gone", "MAP_HOLLOW_FEN:0"));
    let key = json!({"x": {"kind": "i16", "value": 5}});
    let keyed = upsert(
        "u",
        "map_triggers",
        key,
        json!({"y": {"kind": "i16", "value": 2}}),
    );
    let bundle = json!([gone(), keyed]);
    assert_eq!(studio.refusals(bundle).await, ["CONFLICTING_CHANGE"]);
}

#[tokio::test]
async fn a_door_number_that_a_delete_would_shift_is_refused() {
    let studio = Studio::with(emerald()).await;
    let to = |n: &str| json!({"kind": "text", "value": n});
    let lead = |n| {
        on(
            "map_warps",
            change("lead", "MAP_HOLLOW_FEN:0", "dest_warp", to(n)),
        )
    };
    let gone = |id| on("map_warps", delete("gone", id));
    for bundle in [
        json!([gone("MAP_TIDAL_TOWER:0"), lead("0")]),
        json!([lead("0"), gone("MAP_TIDAL_TOWER:0")]),
    ] {
        assert_eq!(studio.refusals(bundle).await, ["DOOR_STILL_USED"]);
    }
    let bundle = json!([gone("MAP_TIDAL_TOWER:1"), lead("0")]);
    assert_eq!(studio.dry_run(bundle).await["ok"], true);
}

#[tokio::test]
async fn deletes_are_done_from_the_end_so_ids_keep_their_meaning() {
    let studio = Studio::with(emerald()).await;
    let answer = studio
        .dry_run(json!([
            delete("first", "MAP_HOLLOW_FEN:0"),
            delete("last", "MAP_HOLLOW_FEN:1")
        ]))
        .await;
    assert_eq!(answer["ok"], true, "{answer:#}");
    assert_eq!(answer["resolved_order"], json!(["last", "first"]));
}

#[tokio::test]
async fn upsert_finds_the_one_record_that_matches_or_makes_it() {
    let studio = Studio::with(emerald()).await;
    let upsert = |key: Value| {
        let mut all = person("a", 2, keeper());
        all["op"] = json!("upsert");
        all["match_key"] = key;
        json!([all])
    };
    let op = |answer: Value| {
        assert_eq!(answer["ok"], true, "{answer:#}");
        let did = &answer["planned_operations"][0];
        (did["resolved_op"].clone(), did["resolved_id"].clone())
    };
    let map = json!({"kind": "text", "value": "MAP_HOLLOW_FEN"});
    let found = studio
        .dry_run(upsert(
            json!({"map_id": map, "x": {"kind": "text", "value": "7"}}),
        ))
        .await;
    // The map can't be changed, so an upsert that names it again must still work.
    assert_eq!(op(found), (json!("update"), json!("MAP_HOLLOW_FEN:1")));
    let made = studio
        .dry_run(upsert(
            json!({"map_id": map, "y": {"kind": "i16", "value": 1}}),
        ))
        .await;
    assert_eq!(op(made), (json!("create"), json!("MAP_HOLLOW_FEN:2")));
    let mut again = upsert(json!({"map_id": map, "x": {"kind": "i16", "value": 3}}));
    for (name, value) in [("x", json!(3)), ("y", json!(4))] {
        again[0]["fields"][name]["value"] = value;
    }
    let same = studio.dry_run(again).await;
    assert_eq!(same["file_changes"], json!([]));
    assert_eq!(same["diagnostics"][0]["code"], "NOTHING_TO_CHANGE");
    assert_eq!(same["diagnostics"][0]["severity"], "info");
    assert_eq!(op(same), (json!("update"), json!("MAP_HOLLOW_FEN:0")));
    assert_eq!(
        studio.refusals(upsert(json!({"map_id": map}))).await,
        ["AMBIGUOUS_MATCH"]
    );
    assert_eq!(
        studio.refusals(upsert(json!({"mood": map}))).await,
        ["UNKNOWN_FIELD"]
    );
}

#[tokio::test]
async fn saving_to_a_folder_is_refused_and_says_what_works() {
    let studio = Studio::with(emerald()).await;
    let problems = studio
        .ask("propose", json!([person("a", 2, keeper())]))
        .await
        .expect_err("refused");
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].code, "UNSUPPORTED_CAPABILITY");
    assert!(problems[0]
        .suggested_fix
        .as_deref()
        .is_some_and(|fix| fix.contains("dry_run")));
}

#[tokio::test]
async fn an_older_version_of_the_game_is_refused() {
    let studio = Studio::with(emerald()).await;
    let params = json!({"project_id": "p1", "rev": 7});
    for command in ["authoring_capabilities", "script_verbs"] {
        let answer = studio
            .commands
            .dispatch(command, params.clone(), &studio.context)
            .await;
        assert_eq!(answer.expect_err("refused").code(), "REVISION_CONFLICT");
    }
}

#[tokio::test]
async fn one_bad_file_is_named_with_its_line_and_every_resource_still_answers() {
    let mut folder = emerald();
    folder.edit(HOLLOW, "\"y\": 4,", "\"y\": 4 oops,");
    let studio = Studio::with(folder).await;
    let answer = studio.dry_run(json!([person("a", 2, keeper())])).await;
    let problem = &answer["diagnostics"][0];
    assert_eq!(problem["resource_ref"], "a");
    assert_eq!(problem["constraints"]["file"], HOLLOW, "{problem:#}");
    assert_eq!(problem["constraints"]["line"], "15", "{problem:#}");
}

#[tokio::test]
async fn a_folder_with_an_unknown_layout_says_why() {
    let mut folder = Memory::default();
    folder.put("Makefile", "all:\n");
    let studio = Studio::with(folder).await;
    let problems = studio
        .ask("dry_run", json!([person("a", 2, keeper())]))
        .await
        .expect_err("refused");
    assert_eq!(problems[0].code, "UNKNOWN_SOURCE_LAYOUT");
    let params = json!({"project_id": "p1"});
    let answer = studio
        .commands
        .dispatch("authoring_capabilities", params, &studio.context)
        .await;
    let answer = answer.expect("answer");
    assert_eq!(
        (&answer["profile_id"], &answer["schemas"]),
        (&Value::Null, &json!([]))
    );
    assert!(answer["capabilities"][0]["reason"].is_string());
}

#[tokio::test]
async fn a_folder_lists_what_can_be_made() {
    let studio = Studio::with(emerald()).await;
    let params = json!({"project_id": "p1"});
    let kinds = studio
        .commands
        .dispatch("authoring_capabilities", params, &studio.context)
        .await
        .expect("capabilities");
    let people = kinds["schemas"]
        .as_array()
        .expect("schemas")
        .iter()
        .find(|s| s["schema_id"] == "map_events");
    assert_eq!(
        people.expect("people")["operations"],
        json!(["read", "update", "create", "delete"])
    );
    let fields = people.expect("people")["fields"]
        .as_array()
        .expect("fields");
    let named = |name: &str| fields.iter().any(|f| f["name"] == name);
    assert!(named("graphics_id") && named("movement_type"), "{fields:?}");
}

#[cfg(unix)]
#[tokio::test]
async fn links_are_not_followed_out_of_the_folder_or_written_through() {
    let outside = tempfile::tempdir().expect("dir");
    let secret = outside.path().join("map.json");
    let studio = Studio::with(emerald()).await;
    let map = studio.root().join(HOLLOW);
    fs::rename(&map, &secret).expect("move");
    std::os::unix::fs::symlink(&secret, &map).expect("link");
    let refused = studio.refusals(json!([person("a", 2, keeper())])).await;
    assert_eq!(refused, ["PATH_OUTSIDE_FOLDER"]);

    let inside = studio.root().join("shared.json");
    fs::rename(&secret, &inside).expect("move");
    fs::remove_file(&map).expect("unlink");
    std::os::unix::fs::symlink(&inside, &map).expect("link");
    let refused = studio.refusals(json!([person("a", 2, keeper())])).await;
    assert_eq!(refused, ["LINKED_FILE"]);
}

#[tokio::test]
async fn names_in_files_and_requests_cannot_lead_out_of_the_folder() {
    let mut folder = emerald();
    folder.edit(
        "data/maps/map_groups.json",
        "\"HollowFen\"",
        "\"../../../HollowFen\"",
    );
    let studio = Studio::with(folder).await;
    assert_eq!(
        studio
            .refusals(json!([person("a", 2, keeper())]))
            .await
            .len(),
        1
    );

    let files = FolderFiles::new(studio.root());
    for path in ["../store", "/etc/hosts", "data/../../store", ""] {
        assert!(files.read(path).is_err(), "{path}");
        assert!(!files.exists(path), "{path}");
    }
}

#[cfg(unix)]
#[test]
fn a_pipe_or_a_huge_file_is_refused_without_reading_it() {
    let dir = tempfile::tempdir().expect("dir");
    let made = std::process::Command::new("mkfifo")
        .arg(dir.path().join("pipe"))
        .status()
        .expect("mkfifo");
    assert!(made.success());
    let huge = fs::File::create(dir.path().join("huge")).expect("create");
    huge.set_len(1 << 40).expect("size");
    let files = FolderFiles::new(dir.path().canonicalize().expect("root"));
    for path in ["pipe", "huge"] {
        assert_eq!(
            files.read(path).expect_err("refused")[0].code,
            "SOURCE_READ_FAILED"
        );
    }
    assert_eq!(files.read("absent"), Ok(None));
}

#[tokio::test]
async fn a_diff_that_is_cut_short_says_so() {
    let mut folder = emerald();
    // A line this long beside the change is part of its diff.
    let long = format!("\"note\": \"{}\",\n      \"x\": 3,", "a".repeat(70_000));
    folder.edit(HOLLOW, "\"x\": 3,", &long);
    let studio = Studio::with(folder).await;
    let moved = |id: &str| json!([change("a", id, "x", json!({"kind": "i16", "value": 6}))]);
    let answer = studio.dry_run(moved("MAP_HOLLOW_FEN:0")).await;
    assert_eq!(answer["ok"], true, "{answer:#}");
    assert_eq!(answer["file_changes"][0]["truncated"], true);
    let notes = answer["diagnostics"].as_array().expect("diagnostics");
    let cut: Vec<_> = notes
        .iter()
        .filter(|d| d["code"] == "DIFF_TRUNCATED")
        .collect();
    assert_eq!(cut.len(), 1, "{notes:?}");
    assert_eq!(cut[0]["severity"], "warning");
    assert_eq!(cut[0]["constraints"]["file"], HOLLOW);

    let whole = studio.dry_run(moved("MAP_HOLLOW_FEN:1")).await;
    assert_eq!(whole["file_changes"][0]["truncated"], false);
    assert!(!whole.to_string().contains("DIFF_TRUNCATED"), "{whole:#}");
}

/// A new person at `x` across, whom `next` changes and `last` changes again.
fn chain(x: i16) -> Value {
    let height = || json!({"kind": "u8", "value": 4});
    let by_ref = |name: &str, to: &str| {
        let mut entry = change(name, "", "elevation", height());
        entry["id"] = json!({"$ref": to});
        entry
    };
    let mut first = person("first", x, keeper());
    first["fields"]["elevation"] = height();
    json!([first, by_ref("next", "first"), by_ref("last", "next")])
}

#[tokio::test]
async fn only_the_first_of_a_chain_says_why_it_failed() {
    let studio = Studio::with(emerald()).await;
    let answer = studio.dry_run(chain(99)).await;
    assert_eq!(codes(&answer), ["OUTSIDE_THE_MAP"], "{answer:#}");
    assert_eq!(answer["diagnostics"][0]["resource_ref"], "first");
    assert_eq!(answer["resolved_order"], json!(["first", "next", "last"]));
    let fine = studio.dry_run(chain(2)).await;
    assert_eq!(
        (&fine["ok"], &fine["diagnostics"]),
        (&json!(true), &json!([]))
    );
}

#[tokio::test]
async fn a_value_that_cannot_be_read_is_refused_with_its_place() {
    let studio = Studio::with(emerald()).await;
    let bad = change(
        "a",
        "MAP_HOLLOW_FEN:0",
        "x",
        json!({"kind": "i16", "value": "six"}),
    );
    let answer = studio.dry_run(json!([bad])).await;
    assert_eq!(codes(&answer), ["INVALID_FIELD_VALUE"]);
    assert_eq!(
        answer["diagnostics"][0]["field_path"],
        "/resources/0/fields/x"
    );
}

#[tokio::test]
async fn a_change_to_one_record_leaves_the_ids_of_later_ones() {
    let studio = Studio::with(emerald()).await;
    let y = || json!({"kind": "i16", "value": 3});
    let bundle = json!([
        person("new", 2, keeper()),
        change("last", "MAP_HOLLOW_FEN:1", "y", y()),
        change("first", "MAP_HOLLOW_FEN:0", "y", y()),
    ]);
    let answer = studio.dry_run(bundle).await;
    assert_eq!(
        answer["resolved_refs"],
        json!({"new": "MAP_HOLLOW_FEN:2", "last": "MAP_HOLLOW_FEN:1", "first": "MAP_HOLLOW_FEN:0"})
    );
}

#[tokio::test]
async fn a_delete_moves_only_the_ids_after_it_on_the_same_map() {
    let mut folder = two_triggers();
    let list = "\"coord_events\": [\n";
    let third = "    {\"type\": \"trigger\", \"x\": 9, \"y\": 9},\n";
    folder.edit(HOLLOW, list, &format!("{list}{third}"));
    let studio = Studio::with(folder).await;
    let ids = |answer: &Value| answer["resolved_refs"].clone();
    let gone = |name: &str, n: u8| on("map_triggers", delete(name, &format!("MAP_HOLLOW_FEN:{n}")));

    let y = json!({"kind": "i16", "value": 3});
    let kept = on("map_triggers", change("kept", "MAP_HOLLOW_FEN:1", "y", y));
    let answer = studio
        .dry_run(json!([kept, trigger("moved", 2), gone("gone", 2)]))
        .await;
    let want = json!({"kept": "MAP_HOLLOW_FEN:1", "moved": "MAP_HOLLOW_FEN:2", "gone": "MAP_HOLLOW_FEN:2"});
    assert_eq!(ids(&answer), want, "{answer:#}");

    let on_tower = |name: &str, x| {
        let mut new = trigger(name, x);
        new["fields"]["map_id"]["value"] = json!("MAP_TIDAL_TOWER");
        new
    };
    let bundle = json!([on_tower("one", 1), on_tower("two", 2), gone("gone", 0)]);
    let answer = studio.dry_run(bundle).await;
    let want =
        json!({"one": "MAP_TIDAL_TOWER:0", "two": "MAP_TIDAL_TOWER:1", "gone": "MAP_HOLLOW_FEN:0"});
    assert_eq!(ids(&answer), want, "another map's list");

    let answer = studio.dry_run(json!([gone("a", 0), gone("b", 1)])).await;
    let want = json!({"a": "MAP_HOLLOW_FEN:0", "b": "MAP_HOLLOW_FEN:1"});
    assert_eq!(ids(&answer), want, "deleted ones keep their ids");
}

#[tokio::test]
async fn an_upsert_sends_only_what_differs_from_the_record() {
    let mut folder = emerald();
    let echo = "{\"id\": \"MAP_ECHO\", \"layout\": \"LAYOUT_HOLLOW_FEN\", \"shared_events_map\": \"HollowFen\"}";
    folder.put("data/maps/Echo/map.json", echo);
    let groups = "data/maps/map_groups.json";
    folder.edit(groups, "\"TidalTower\"", "\"TidalTower\", \"Echo\"");
    let studio = Studio::with(folder).await;
    let at = |x: i16, y: i16| {
        let key = json!({"x": {"kind": "i16", "value": x}});
        let fields =
            json!({"y": {"kind": "i16", "value": y}, "elevation": {"kind": "u8", "value": 3}});
        json!([upsert("a", "map_events", key, fields)])
    };
    let codes = |answer: &Value| {
        let notes = answer["diagnostics"].as_array().expect("notes").iter();
        notes.map(|d| d["code"].clone()).collect::<Vec<_>>()
    };
    let same = studio.dry_run(at(7, 2)).await;
    assert_eq!(
        codes(&same),
        ["NOTHING_TO_CHANGE"],
        "nothing else is touched"
    );
    let moved = studio.dry_run(at(7, 3)).await;
    assert_eq!(codes(&moved), ["SHARED_MAP_EVENTS"]);
    let diff = moved["file_changes"][0]["diff"].as_str().expect("diff");
    let changed = diff.lines().skip(2).filter(|l| l.starts_with(['+', '-']));
    assert_eq!(
        changed.collect::<Vec<_>>(),
        ["-      \"y\": 2,", "+      \"y\": 3,"]
    );
    assert_eq!(moved["planned_operations"][0]["bytes_changed"], 1);
}

#[tokio::test]
async fn a_key_that_fits_the_same_record_before_and_after_a_change_finds_it() {
    let studio = Studio::with(emerald()).await;
    let n = |n: i16| json!({"kind": "i16", "value": n});
    let first = "MAP_HOLLOW_FEN:0";
    let changed = on("map_triggers", change("a", first, "y", n(6)));
    let keyed = upsert(
        "b",
        "map_triggers",
        json!({"x": n(5)}),
        json!({"elevation": {"kind": "u8", "value": 4}}),
    );
    let answer = studio.dry_run(json!([changed, keyed])).await;
    assert_eq!(answer["resolved_refs"]["b"], first, "{answer:#}");

    // A key nothing fits makes a second one, though the bundle has just made another.
    let mut other = trigger("b", 4);
    other["op"] = json!("upsert");
    other["match_key"] = json!({"x": n(4)});
    let answer = studio.dry_run(json!([trigger("a", 2), other])).await;
    assert_eq!(
        answer["resolved_refs"]["b"], "MAP_HOLLOW_FEN:2",
        "{answer:#}"
    );
}

#[tokio::test]
async fn a_key_no_record_can_have_is_named() {
    let studio = Studio::with(emerald()).await;
    let word = || json!({"kind": "text", "value": "calm"});
    let bundle = |schema: &str| {
        json!([upsert(
            "a",
            schema,
            json!({"mood": word()}),
            json!({"x": {"kind": "i16", "value": 2}})
        )])
    };
    let answer = studio.dry_run(bundle("map_events")).await;
    let found = &answer["diagnostics"][0];
    assert_eq!(found["code"], "UNKNOWN_FIELD");
    assert_eq!(found["field_path"], "/match_key/mood");
    assert_eq!(studio.refusals(bundle("moods")).await, ["UNKNOWN_SCHEMA"]);
}

#[test]
fn the_changed_length_leaves_out_what_is_the_same_at_both_ends() {
    for (before, after, want) in [
        ("abcd", "abxd", 1),
        ("abcd", "abcd", 0),
        ("ad", "abcd", 2),
        ("abcd", "ad", 2),
        ("aaa", "aa", 1),
        ("ab", "xyz", 3),
        ("", "abc", 3),
    ] {
        let found = changed_len(before.as_bytes(), after.as_bytes());
        assert_eq!(found, want, "{before} to {after}");
    }
}

fn patch(path: &str, text: &str) -> crate::sdk::FilePatch {
    crate::sdk::FilePatch {
        rel_path: path.into(),
        expected_sha256: None,
        content: text.into(),
    }
}

#[test]
fn a_staged_file_is_there_for_what_comes_next_and_only_a_real_change_is_shown() {
    let dir = tempfile::tempdir().expect("dir");
    fs::write(dir.path().join("a.txt"), "one").expect("write");
    let mut files = FolderFiles::new(dir.path().canonicalize().expect("root"));
    let patches = vec![patch("a.txt", "one"), patch("new/b.txt", "two")];
    files.stage(patches).expect("stage");
    assert!(files.exists("new/b.txt") && !files.before().exists("new/b.txt"));
    assert_eq!(files.list("new"), Ok(vec!["b.txt".to_string()]));
    assert_eq!(files.before().list("new"), Ok(Vec::new()));
    let changed: Vec<_> = files.changes().expect("changes");
    assert_eq!(changed, [("new/b.txt", None, "two".as_bytes())]);
}

#[test]
fn a_path_below_a_file_and_too_many_files_are_refused() {
    let dir = tempfile::tempdir().expect("dir");
    fs::write(dir.path().join("a.txt"), "one").expect("write");
    let files = FolderFiles::new(dir.path().canonicalize().expect("root"));
    assert!(files.read("a.txt/b").is_err());
    assert!(files.list("a.txt").is_err());
    for n in 0..20_000 {
        assert_eq!(files.read(&format!("missing{n}")), Ok(None), "{n}");
    }
    let problems = files.read("one_more").expect_err("too many");
    assert_eq!(problems[0].code, "SOURCE_READ_FAILED");
}

#[tokio::test]
async fn a_folder_lists_which_script_actions_work() {
    let studio = Studio::with(emerald()).await;
    let params = json!({"project_id": "p1"});
    let verbs = studio
        .commands
        .dispatch("script_verbs", params, &studio.context)
        .await
        .expect("verbs");
    let text = verbs["verbs"].to_string();
    assert!(text.contains("FLAG_") && text.contains("SPECIES_") && text.contains("MAP_"));
    // Numbered ids are how a built game names things.
    for numbered in ["flags:0x", "trainers:42", "species:1", "<bank>", "actors:1"] {
        assert!(!text.contains(numbered), "{numbered}");
    }
}

#[tokio::test]
async fn a_script_step_only_takes_a_ref_to_the_kind_it_works_on() {
    let studio = Studio::with(emerald()).await;
    let walk = json!([
        {"op": "move_actor", "actor": {"$ref": "a"}, "steps": [{"direction": "down", "count": 1}]},
        {"op": "end"}
    ]);
    let walk = json!({"ref": "walk", "kind": "script", "schema_id": "map_scripts",
        "id": "MAP_HOLLOW_FEN:HollowFen_EventScript_Walk",
        "program": {"entry": "main", "blocks": [{"label": "main", "ops": walk}]}});
    let moved = |schema: &str| {
        let y = json!({"kind": "i16", "value": 1});
        on(schema, change("a", "MAP_HOLLOW_FEN:0", "y", y))
    };
    let answer = studio
        .dry_run(json!([moved("map_npcs"), walk.clone()]))
        .await;
    assert_eq!(answer["ok"], true, "{answer:#}");
    for schema in ["map_triggers", "map_warps"] {
        let bundle = json!([moved(schema), walk.clone()]);
        assert_eq!(
            studio.refusals(bundle).await,
            ["REF_WRONG_KIND"],
            "{schema}"
        );
    }
}

#[tokio::test]
async fn a_script_step_names_someone_new_by_ref_and_not_by_the_id_they_will_have() {
    let studio = Studio::with(emerald()).await;
    let walk = |actor: Value| {
        let ops = json!([
            {"op": "move_actor", "actor": actor, "steps": [{"direction": "down", "count": 1}]},
            {"op": "end"}
        ]);
        json!({"ref": "walk", "kind": "script", "schema_id": "map_scripts",
            "id": "MAP_HOLLOW_FEN:HollowFen_EventScript_Walk",
            "program": {"entry": "main", "blocks": [{"label": "main", "ops": ops}]}})
    };
    let new = || person("a", 2, keeper());
    let answer = studio
        .dry_run(json!([new(), walk(json!("MAP_HOLLOW_FEN:2"))]))
        .await;
    let problem = &answer["diagnostics"][0];
    assert_eq!(answer["ok"], false, "{answer:#}");
    assert_eq!(problem["code"], "ENTITY_REF_MISSING");
    assert_eq!(problem["resource_ref"], "walk");
    assert_eq!(problem["field_path"], "/blocks/0/ops/0/actor");
    let fix = problem["suggested_fix"].as_str().expect("fix");
    assert!(fix.contains("$ref"), "{fix}");
    let odd = json!([new(), walk(json!("MAP_HOLLOW_FEN:02"))]);
    assert_eq!(studio.refusals(odd).await, ["ACTOR_NOT_FOUND"]);

    for actor in [json!({"$ref": "a"}), json!("MAP_HOLLOW_FEN:1")] {
        let answer = studio.dry_run(json!([new(), walk(actor)])).await;
        assert_eq!(answer["ok"], true, "{answer:#}");
    }
}

#[tokio::test]
async fn a_script_change_shows_only_its_own_lines() {
    let studio = Studio::with(emerald()).await;
    let talk = scripts::program(vec![
        crate::sdk::ScriptOp::FacePlayer,
        crate::sdk::ScriptOp::End,
    ]);
    let answer = studio
        .dry_run(json!([{"ref": "a", "kind": "script", "schema_id": "map_scripts", "id": "HollowFen_EventScript_Keeper", "program": talk}]))
        .await;
    assert_eq!(answer["ok"], true, "{answer:#}");
    assert_eq!(answer["file_changes"][0]["path"], SCRIPTS);
    let diff = answer["file_changes"][0]["diff"].as_str().expect("diff");
    let changed = diff
        .lines()
        .skip(2)
        .filter(|l| l.starts_with(['+', '-']))
        .count();
    assert!((1..12).contains(&changed), "{diff}");
}

#[tokio::test]
async fn a_new_person_with_their_own_picture_and_script_is_shown_as_file_diffs() {
    let studio = Studio::with(sprites::with_pictures(emerald())).await;
    let talk = scripts::program(vec![
        crate::sdk::ScriptOp::LockPlayer,
        crate::sdk::ScriptOp::End,
    ]);
    let mut warden = person("warden", 2, json!({"$ref": "look"}));
    warden["fields"]["script"] = json!({"$ref": "talk"});
    let answer = studio
        .dry_run(json!([
            warden,
            {"ref": "talk", "kind": "script", "schema_id": "map_scripts", "id": "MAP_HOLLOW_FEN:HollowFen_EventScript_Warden", "program": talk},
            {"ref": "look", "kind": "asset", "schema_id": "overworld_sprites", "id": "OBJ_EVENT_GFX_FEN_WARDEN", "spec": sprites::picture(144, 32)},
        ]))
        .await;
    assert_eq!(answer["ok"], true, "{answer:#}");
    assert_eq!(answer["resolved_order"], json!(["talk", "look", "warden"]));
    assert_eq!(answer["resolved_refs"]["warden"], "MAP_HOLLOW_FEN:2");
    let files = answer["file_changes"].as_array().expect("files");
    let file = |path: &str| {
        files
            .iter()
            .find(|f| f["path"] == path)
            .unwrap_or_else(|| panic!("{path}"))
    };
    let map = file(HOLLOW)["diff"].as_str().expect("diff");
    assert!(
        map.contains("+      \"graphics_id\": \"OBJ_EVENT_GFX_FEN_WARDEN\""),
        "{map}"
    );
    assert!(
        map.contains("+      \"script\": \"HollowFen_EventScript_Warden\""),
        "{map}"
    );
    let old = fs::read(studio.root().join(HOLLOW)).expect("map");
    assert_eq!(file(HOLLOW)["expected_sha256"], sha256_hex(&old));
    let picture = files
        .iter()
        .find(|f| f["path"].as_str().is_some_and(|p| p.ends_with(".png")))
        .expect("png");
    assert_eq!(
        (&picture["created"], &picture["diff"]),
        (&json!(true), &Value::Null)
    );

    // The diffs are what `git apply` needs, and give the promised files.
    let all: String = files.iter().filter_map(|f| f["diff"].as_str()).collect();
    fs::write(studio.dir.path().join("all.patch"), all).expect("patch");
    let out = std::process::Command::new("git")
        .args(["apply", "--whitespace=nowarn", "../all.patch"])
        .env("GIT_CEILING_DIRECTORIES", studio.dir.path())
        .current_dir(studio.root())
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for change in files.iter().filter(|f| f["diff"].is_string()) {
        let now =
            fs::read(studio.root().join(change["path"].as_str().expect("path"))).expect("read");
        assert_eq!(change["sha256"], sha256_hex(&now), "{}", change["path"]);
    }
}

#[tokio::test]
async fn a_new_pictures_name_cannot_lead_out_of_the_folder() {
    let studio = Studio::with(sprites::with_pictures(emerald())).await;
    let look = json!([{"ref": "a", "kind": "asset", "schema_id": "overworld_sprites", "id": "OBJ_EVENT_GFX_../../X", "spec": sprites::picture(144, 32)}]);
    assert_eq!(studio.refusals(look).await.len(), 1);
}

#[tokio::test]
async fn a_new_move_with_its_own_animation_is_one_bundle() {
    let studio = Studio::with(moves::expansion_with_moves()).await;
    let step = |name: &str, args: Value| json!({"op": "verb", "name": name, "args": args});
    let named = |value: &str| json!({"kind": "text", "value": value});
    let anim = json!({"entry": "main", "blocks": [{"label": "main", "ops": [
        step("loadspritegfx", json!([named("ANIM_TAG_REEDS")])),
        step("delay", json!([{"kind": "int", "value": 4}])),
        {"op": "end"}
    ]}]});
    let answer = studio
        .dry_run(json!([
            {"ref": "dart", "kind": "entity", "op": "create", "schema_id": "moves", "id": "MOVE_FEN_DART", "fields": {
                "name": named("Fen Dart"), "description": named("Darts."), "effect": named("EFFECT_HIT"),
                "power": {"kind": "u8", "value": 70}, "accuracy": {"kind": "u8", "value": 90},
                "pp": {"kind": "u8", "value": 10}, "move_type": named("TYPE_MARSH"),
                "category": named("DAMAGE_CATEGORY_BODY"), "animation": {"$ref": "look"}
            }},
            {"ref": "look", "kind": "script", "schema_id": "battle_anims", "id": "gBattleAnimMove_FenDart", "program": anim}
        ]))
        .await;
    assert_eq!(answer["ok"], true, "{answer:#}");
    let files = answer["file_changes"].as_array().expect("files");
    let paths: Vec<_> = files.iter().filter_map(|f| f["path"].as_str()).collect();
    assert_eq!(
        paths,
        [
            "data/battle_anim_scripts.s",
            "include/battle_anim_scripts.h",
            "include/constants/moves.h",
            "src/data/moves_info.h"
        ]
    );
}

/// Reads a real checkout and stages a change to it in memory. Nothing is written.

#[test]
#[ignore = "needs a source folder in CARTRIDGE_DECOMP_DIR"]
fn a_real_checkout_can_be_read_and_edited_in_memory() {
    let root = std::env::var("CARTRIDGE_DECOMP_DIR").expect("CARTRIDGE_DECOMP_DIR");
    let root = std::path::PathBuf::from(root)
        .canonicalize()
        .expect("folder");
    let files = FolderFiles::new(root);
    let adapter = DecompGen3Adapter;
    let found = adapter.detect(&files);
    assert!(matches!(found, ProfileMatch::Matched { .. }), "{found:?}");
    let mut failed = Vec::new();
    for schema in adapter.schemas(&files).expect("schemas") {
        let started = std::time::Instant::now();
        match adapter.read_entities(&files, &schema.id) {
            Ok(all) => println!("{}: {} in {:?}", schema.id, all.len(), started.elapsed()),
            Err(problems) => failed.push((schema.id, problems)),
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
    for (schema, field, value) in [
        ("map_events", "x", FieldValue::I16(1)),
        ("moves", "accuracy", FieldValue::U8(77)),
        ("trainers", "double_battle", FieldValue::Bool(true)),
    ] {
        let id = adapter.list_entities(&files, schema).expect("list")[1]
            .id
            .0
            .clone();
        let staged = adapter
            .stage_file_patches(
                &files,
                &AuthoringMutation::Update {
                    schema_id: schema.into(),
                    id: id.clone().into(),
                    changes: [(field.to_string(), value)].into(),
                },
            )
            .unwrap_or_else(|problems| panic!("{schema} {id}: {problems:#?}"));
        for patch in &staged.patches {
            let old = files.read(&patch.rel_path).expect("read").expect("file");
            let (old, new) = (
                String::from_utf8_lossy(&old),
                String::from_utf8_lossy(&patch.content),
            );
            assert_eq!(
                old.lines().count(),
                new.lines().count(),
                "{}",
                patch.rel_path
            );
            let changed = old.lines().zip(new.lines()).filter(|(a, b)| a != b).count();
            assert!(changed <= 1, "{}", patch.rel_path);
        }
    }
}

fn walks(actor: &Value) -> Value {
    let ops = json!([
        {"op": "move_actor", "actor": actor, "steps": [{"direction": "down", "count": 1}]},
        {"op": "end"}
    ]);
    json!({"ref": "walk", "kind": "script", "schema_id": "map_scripts",
        "id": "MAP_HOLLOW_FEN:HollowFen_EventScript_Walk",
        "program": {"entry": "main", "blocks": [{"label": "main", "ops": ops}]}})
}

/// Scripts can use a person's name here, and `LOCALID_POST` is a number.
fn named_people(post: u8) -> Memory {
    let mut folder = expansion();
    let look = "\"graphics_id\": \"OBJ_EVENT_GFX_LAMP_GIRL\"";
    let named = format!("\"local_id\": \"LOCALID_LAMP\",\n      {look}");
    folder.edit(HOLLOW, look, &named);
    let post = format!("#define LOCALID_POST {post}\n");
    folder.put("include/constants/posts.h", post);
    folder
}

#[tokio::test]
async fn a_number_in_a_script_step_means_someone_there_before_the_bundle() {
    let new = || person("a", 2, keeper());
    let studio = Studio::with(emerald()).await;
    let named = Studio::with(named_people(3)).await;
    for (studio, actor) in [
        (&studio, "3"),
        (&studio, "actors:3"),
        (&named, "3"),
        (&named, "LOCALID_POST"),
    ] {
        let bundle = json!([new(), walks(&json!(actor))]);
        let answer = studio.dry_run(bundle).await;
        assert_eq!(codes(&answer), ["ENTITY_REF_MISSING"], "{actor}");
        let problem = &answer["diagnostics"][0];
        assert_eq!(problem["resource_ref"], "walk");
        assert_eq!(problem["field_path"], "/blocks/0/ops/0/actor");
        let message = problem["message"].as_str().expect("message");
        assert!(message.contains(actor), "{message}");
        let fix = problem["suggested_fix"].as_str().expect("fix");
        assert!(fix.contains("$ref"), "{fix}");
    }
    for actor in ["1", "2", "actors:2", "player"] {
        let bundle = json!([new(), walks(&json!(actor))]);
        let answer = studio.dry_run(bundle).await;
        assert_eq!(answer["ok"], true, "{actor}: {answer:#}");
    }
    let mut guard = new();
    guard["fields"]["local_id"] = json!({"kind": "text", "value": "LOCALID_GUARD"});
    let by_name = json!([guard, walks(&json!("LOCALID_GUARD"))]);
    let answer = named.dry_run(by_name).await;
    assert_eq!(answer["ok"], true, "a name can only mean them: {answer:#}");
}

#[tokio::test]
async fn a_bundle_cannot_delete_someone_its_own_script_moves() {
    let gone = |n: u8| delete("gone", &format!("MAP_HOLLOW_FEN:{n}"));
    let numbered = Studio::with(emerald()).await;
    let named = Studio::with(named_people(2)).await;
    for (studio, actor) in [
        (&numbered, "MAP_HOLLOW_FEN:1"),
        (&numbered, "2"),
        (&numbered, "actors:2"),
        (&named, "MAP_HOLLOW_FEN:1"),
        (&named, "2"),
        (&named, "LOCALID_LAMP"),
        (&named, "LOCALID_POST"),
    ] {
        let walk = walks(&json!(actor));
        for bundle in [
            json!([gone(1), walk.clone()]),
            json!([walk.clone(), gone(1)]),
        ] {
            let answer = studio.dry_run(bundle).await;
            assert_eq!(codes(&answer), ["ENTITY_DELETED_IN_BUNDLE"], "{actor}");
            let problems = answer["diagnostics"].as_array().expect("diagnostics");
            let problem = problems.last().expect("one");
            let message = problem["message"].as_str().expect("message");
            assert!(message.contains("'gone'") && message.contains("'walk'"));
            assert!(message.contains("MAP_HOLLOW_FEN:1"), "{message}");
        }
    }
    let other = json!([gone(1), walks(&json!("1"))]);
    let answer = numbered.dry_run(other).await;
    assert_eq!(answer["ok"], true, "someone who stays: {answer:#}");
    // The door with the same id is someone else's.
    let door = on("map_warps", gone(0));
    let answer = numbered.dry_run(json!([door, walks(&json!("1"))])).await;
    assert!(!codes(&answer).contains(&"ENTITY_DELETED_IN_BUNDLE".to_string()));
    let npc = json!([walks(&json!("2")), on("map_npcs", gone(1))]);
    assert_eq!(numbered.refusals(npc).await, ["ENTITY_DELETED_IN_BUNDLE"]);
    let by_ref = json!([gone(1), walks(&json!({"$ref": "gone"}))]);
    let refused = numbered.ask("dry_run", by_ref).await.expect_err("refused");
    assert_eq!(refused[0].code, "ENTITY_DELETED_IN_BUNDLE");
}
