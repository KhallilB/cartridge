use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};

use crate::adapters::gba_platform::GbaPlatformAdapter;
use crate::adapters::gen3::event_lists_test::Game;
use crate::adapters::gen3_engine::Gen3Adapter;
use crate::persistence::store::ProjectStore;
use crate::practice_fixture::{build_practice_game_for_authoring, PRACTICE_FREE_SPACE};
use crate::runtime::authoring::{register_authoring_commands, AuthoringReconcileResponse};
use crate::runtime::entities::{register_entity_commands, AdapterCatalog};
use crate::runtime::events::EventBus;
use crate::runtime::project::register_project_commands_with_adapters;
use crate::runtime::registry::{
    register_core_commands_with_adapters, CallerKind, CommandContext, CommandRegistry,
};
use crate::runtime::writer::ProjectWriter;
use crate::sdk::*;

/// A saved project of the practice game, driven the way an agent drives one.
pub(super) struct Project {
    pub(super) dir: PathBuf,
    pub(super) reg: CommandRegistry,
    pub(super) ctx: CommandContext,
    pub(super) adapter: Arc<Gen3Adapter>,
    pub(super) rev: i64,
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Project {
    pub(super) async fn new() -> Self {
        Self::of(build_practice_game_for_authoring()).await
    }

    pub(super) async fn of((rom, adapter): (Vec<u8>, Gen3Adapter)) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nth = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("cartridge-map-crud-{}-{nth}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let project = Self::opened(dir, Arc::new(adapter));
        let made = project.ctx.writer.create_project("p", "Maps", &rom).await;
        made.expect("project");
        project
    }

    /// The projects kept in `dir`, as when the app starts.
    pub(super) fn opened(dir: PathBuf, adapter: Arc<Gen3Adapter>) -> Self {
        let events = EventBus::default();
        let store = ProjectStore::open_unchecked(&dir).expect("store");
        let writer = ProjectWriter::spawn(store, events.clone()).expect("writer");
        let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
        let catalog = AdapterCatalog::new(vec![Arc::clone(&adapter) as Arc<dyn GameAdapter>]);
        let mut reg = CommandRegistry::new();
        register_core_commands_with_adapters(&mut reg, Arc::clone(&platform), catalog.clone())
            .expect("register");
        register_authoring_commands(&mut reg, Arc::clone(&platform), catalog.clone())
            .expect("register");
        register_project_commands_with_adapters(&mut reg, Arc::clone(&platform), catalog.clone())
            .expect("register");
        register_entity_commands(&mut reg, platform, catalog).expect("register");
        let ctx = CommandContext {
            caller: CallerKind::Ui,
            active_capabilities: BTreeSet::new(),
            writer,
            events,
        };
        Self {
            dir,
            reg,
            ctx,
            adapter,
            rev: 0,
        }
    }

    pub(super) async fn call(
        &self,
        command: &str,
        params: Value,
    ) -> Result<Value, Vec<AuthoringDiagnostic>> {
        let called = self.reg.dispatch(command, params, &self.ctx).await;
        called.map_err(|error| {
            let payload = error.to_payload();
            assert!(!payload.diagnostics.is_empty(), "{payload:?}");
            payload.diagnostics
        })
    }

    pub(super) fn bundle(&self, mode: &str, resources: &Value) -> Value {
        json!({
            "project_id": "p", "request_id": format!("r{}", self.rev),
            "expected_revision": self.rev, "mode": mode, "resources": resources
        })
    }

    pub(super) async fn dry_run(&self, resources: &Value) -> AuthoringReconcileResponse {
        let ran = self.call("authoring_reconcile", self.bundle("dry_run", resources));
        serde_json::from_value(ran.await.expect("dry run")).expect("response")
    }

    /// Checks, suggests, approves and reads back, as a person approving an agent's bundle would.
    pub(super) async fn save(&mut self, resources: Value) -> AuthoringReconcileResponse {
        let checked = self.dry_run(&resources).await;
        assert!(checked.ok, "{:?}", checked.diagnostics);
        let asked = self.call("authoring_reconcile", self.bundle("propose", &resources));
        let out: AuthoringReconcileResponse =
            serde_json::from_value(asked.await.expect("propose")).expect("response");
        assert_eq!(checked.patch_count, out.patch_count);
        let proposal = out.proposal.as_ref().expect("proposal");
        let saved = self.ctx.writer.commit_proposal("p", &proposal.id).await;
        self.rev = saved.expect("commit").rev;
        assert!(self.is_known().await, "version {} opens again", self.rev);
        out
    }

    pub(super) async fn rom(&self) -> Vec<u8> {
        let read = self.ctx.writer.read_project_revision("p", Some(self.rev));
        read.await.expect("read").2
    }

    pub(super) async fn is_known(&self) -> bool {
        let (project, _, rom, base) = self
            .ctx
            .writer
            .read_project_revision("p", Some(self.rev))
            .await
            .expect("read");
        let base = base.unwrap_or_else(|| rom.clone());
        let original = BaseProvenance {
            sha256: &project.base_blob_sha256,
            rom: &base,
        };
        let header = GbaPlatformAdapter::new()
            .probe_header(&rom)
            .expect("header");
        let found = self
            .adapter
            .match_rom_with_base(&header, &rom, Some(original));
        found.is_matched()
    }

    pub(super) async fn codes(&self, resources: Value) -> Vec<(String, Option<String>)> {
        let out = self.dry_run(&resources).await;
        assert!(!out.ok, "should be refused");
        let problems = out.diagnostics.into_iter();
        let problems = problems.filter(|d| d.severity == DiagnosticSeverity::Error);
        problems
            .map(|d| {
                assert!(d.suggested_fix.is_some_and(|fix| !fix.is_empty()));
                (d.code, d.field_path)
            })
            .collect()
    }

    pub(super) async fn read(&self, schema: &str, id: &str) -> BTreeMap<String, FieldValue> {
        let read = self
            .adapter
            .read_entity(&self.rom().await, schema, &id.into());
        read.expect("read").fields
    }

    pub(super) async fn ids(&self, schema: &str, map: &str) -> Vec<String> {
        let all = self
            .adapter
            .list_entities(&self.rom().await, schema)
            .expect("list");
        let ids = all.into_iter().map(|found| found.id.0);
        ids.filter(|id| id.starts_with(&format!("{map}:")))
            .collect()
    }
}

fn write(rom: &mut [u8], patches: &[BytePatch]) {
    for patch in patches {
        rom[patch.offset..][..patch.bytes.len()].copy_from_slice(&patch.bytes);
    }
}
pub(super) fn u8_(v: u8) -> Value {
    json!({"kind": "u8", "value": v})
}
pub(super) fn u16_(v: u16) -> Value {
    json!({"kind": "u16", "value": v})
}
pub(super) fn text(v: &str) -> Value {
    json!({"kind": "text", "value": v})
}
pub(super) fn link(v: &str) -> Value {
    json!({"kind": "entity_ref", "value": v})
}

pub(super) fn create(name: &str, schema: &str, fields: Value) -> Value {
    json!({"ref": name, "kind": "entity", "op": "create", "schema_id": schema, "fields": fields})
}
pub(super) fn update(name: &str, schema: &str, id: Value, fields: Value) -> Value {
    json!({"ref": name, "kind": "entity", "op": "update", "schema_id": schema, "id": id, "fields": fields})
}
pub(super) fn delete(name: &str, schema: &str, id: Value) -> Value {
    json!({"ref": name, "kind": "entity", "op": "delete", "schema_id": schema, "id": id})
}
pub(super) fn person(name: &str, map: &str, (x, y): (u16, u16)) -> Value {
    create(
        name,
        "map_events",
        json!({"map_id": text(map), "x": u16_(x), "y": u16_(y)}),
    )
}
pub(super) fn script(name: &str, words: &str) -> Value {
    json!({"ref": name, "kind": "script", "schema_id": "map_scripts", "program": {
        "entry": "main",
        "blocks": [{"label": "main", "ops": [
            {"op": "lock_player"}, {"op": "message", "text": words},
            {"op": "release_player"}, {"op": "end"}
        ]}]
    }})
}
/// A 16 by 32 sprite of one colour, in the colours that slot already has.
pub(super) fn sprite(name: &str, slot: &str) -> Value {
    let mut palette = vec![json!(0)];
    palette.extend((1..16).map(|colour| json!(colour)));
    let red = [24u8, 0, 0, 255];
    let pixels: Vec<u8> = red.iter().copied().cycle().take(16 * 32 * 4).collect();
    json!({"ref": name, "kind": "asset", "schema_id": "map_people", "id": slot, "spec": {
        "input": {"format": "rgba", "data": {"width": 16, "height": 32, "bytes": pixels}},
        "palette_mode": {"mode": "preserve_palette", "palette_bgr555": palette}
    }})
}

#[tokio::test]
async fn a_new_person_with_a_new_sprite_and_script_is_saved_as_one_suggestion() {
    let mut project = Project::new().await;
    let out = project
        .save(json!([
            create(
                "npc",
                "map_npcs",
                json!({
                    "map_id": text("0:0"), "x": u16_(3), "y": u16_(2),
                    "sprite": {"$ref": "look"}, "script": {"$ref": "talk"}
                })
            ),
            script("talk", "HELLO"),
            sprite("look", "2"),
        ]))
        .await;
    assert_eq!(out.resolved_refs["npc"], "0:0:2");
    let npc = project.read("map_events", "0:0:2").await;
    assert_eq!(npc["local_id"], FieldValue::U8(3));
    assert_eq!(npc["graphics_id"], FieldValue::U8(2));
    assert_eq!(
        npc["script"],
        FieldValue::EntityRef(out.resolved_refs["talk"].clone())
    );
    assert_eq!(
        (&npc["x"], &npc["y"]),
        (&FieldValue::U16(3), &FieldValue::U16(2))
    );

    // The script is now one that can be found and given to someone else.
    let scripts = project
        .adapter
        .list_entities(&project.rom().await, "map_scripts");
    let scripts = scripts.expect("scripts");
    let found = scripts.iter().find(|s| s.id.0 == out.resolved_refs["talk"]);
    assert_eq!(
        found.expect("listed").label,
        "Person 3's script, Courtyard (0:0)"
    );
    let other = json!([update(
        "other",
        "map_events",
        json!("0:1:0"),
        json!({"script": link(&out.resolved_refs["talk"])})
    )]);
    project.save(other).await;
}

#[tokio::test]
async fn several_things_on_one_map_fit_in_one_bundle_and_leave_nothing_behind() {
    let mut project = Project::new().await;
    project
        .save(json!([
            person("a", "0:0", (0, 0)),
            person("b", "0:0", (5, 3)),
            person("c", "0:0", (2, 0)),
        ]))
        .await;
    assert_eq!(project.ids("map_events", "0:0").await.len(), 5);
    let rom = project.rom().await;
    let used = rom[PRACTICE_FREE_SPACE]
        .iter()
        .filter(|&&byte| byte != 0xFF)
        .count();
    assert!(used <= 5 * 24, "{used} bytes kept for one list of five");
}

#[tokio::test]
async fn repeated_edits_beside_a_growing_party_and_sprites_keep_the_game_known() {
    let mut project = Project::new().await;
    project.save(json!([person("a", "0:0", (0, 0))])).await;
    project.save(json!([sprite("look", "1")])).await;
    let party = json!({
        "project_id": "p", "request_id": "party", "expected_revision": project.rev,
        "schema_id": "trainers", "entity_id": "1",
        "fields": {"party_order": {"kind": "list", "value": [u8_(0), u8_(1), u8_(255)]}}
    });
    let party = project.call("entity_propose", party).await.expect("party");
    let id = party["id"].as_str().expect("proposal id");
    let saved = project.ctx.writer.commit_proposal("p", id).await;
    project.rev = saved.expect("commit").rev;

    project
        .save(json!([
            person("b", "0:0", (1, 0)),
            script("s", "HELLO"),
            create(
                "t",
                "map_triggers",
                json!({"map_id": text("0:0"), "x": u16_(2), "y": u16_(2),
            "var": u16_(0x4001), "script": {"$ref": "s"}})
            )
        ]))
        .await;
    project
        .save(json!([delete("gone", "map_events", json!("0:0:0"))]))
        .await;
    project.save(json!([person("c", "0:0", (2, 0))])).await;
    assert_eq!(project.ids("map_events", "0:0").await.len(), 4);
    for id in (0..4).rev() {
        project
            .save(json!([delete(
                "gone",
                "map_events",
                json!(format!("0:0:{id}"))
            )]))
            .await;
    }
    assert_eq!(project.ids("map_events", "0:0").await, Vec::<String>::new());
    project.save(json!([person("d", "0:0", (3, 0))])).await;
    assert_eq!(
        project.read("map_events", "0:0:0").await["local_id"],
        FieldValue::U8(1)
    );
}

#[tokio::test]
async fn doors_and_triggers_are_added_changed_and_removed() {
    let mut project = Project::new().await;
    project
        .save(json!([
            create(
                "door",
                "map_warps",
                json!({"map_id": text("0:1"), "x": u16_(1), "y": u16_(3),
                "dest_map": link("0:0"), "dest_warp": u8_(0)})
            ),
            update(
                "moved",
                "map_triggers",
                json!("0:1:0"),
                json!({"x": u16_(4), "value": u16_(7)})
            ),
        ]))
        .await;
    let door = project.read("map_warps", "0:1:1").await;
    assert_eq!(door["dest_map"], FieldValue::EntityRef("0:0".into()));
    let trigger = project.read("map_triggers", "0:1:0").await;
    assert_eq!(
        (&trigger["x"], &trigger["value"]),
        (&FieldValue::U16(4), &FieldValue::U16(7))
    );

    // The first map's only door is where both of these arrive.
    let gone = json!([delete("gone", "map_warps", json!("0:0:0"))]);
    let refused = project.dry_run(&gone).await;
    let problem = &refused.diagnostics[0];
    assert_eq!(problem.code, "DOOR_STILL_USED");
    assert!(!problem.message.contains("0:1:"), "{}", problem.message);
    assert!(
        problem
            .message
            .contains("Door 2 on Courtyard (0:1), at 1 across and 3 down"),
        "{}",
        problem.message
    );
    // The ids are for whoever has to change those doors.
    assert_eq!(problem.constraints["used_by"], "0:1:0, 0:1:1");
    project
        .save(json!([
            delete("one", "map_warps", json!("0:1:0")),
            delete("two", "map_warps", json!("0:1:1")),
            delete("trigger", "map_triggers", json!("0:1:0")),
            delete("last", "map_warps", json!("0:0:0")),
        ]))
        .await;
    assert_eq!(project.ids("map_warps", "0:1").await, Vec::<String>::new());
}

#[tokio::test]
async fn ids_mean_the_records_as_they_were_before_the_bundle() {
    let mut project = Project::new().await;
    project
        .save(json!([
            delete("gone", "map_npcs", json!("0:0:0")),
            update("stays", "map_events", json!("0:0:1"), json!({"x": u16_(5)})),
            person("new", "0:0", (0, 0)),
            update(
                "same",
                "map_events",
                json!({"$ref": "new"}),
                json!({"elevation": u8_(4)})
            ),
        ]))
        .await;
    let stayed = project.read("map_events", "0:0:0").await;
    assert_eq!(
        (&stayed["local_id"], &stayed["x"]),
        (&FieldValue::U8(2), &FieldValue::U16(5))
    );
    assert_eq!(
        project.read("map_events", "0:0:1").await["elevation"],
        FieldValue::U8(4)
    );

    let gone = delete("gone", "map_events", json!("0:0:0"));
    let late = update("late", "map_npcs", json!("0:0:0"), json!({"x": u16_(1)}));
    assert_eq!(
        project.codes(json!([gone, late])).await[0].0,
        "ENTITY_DELETED_IN_BUNDLE"
    );
    let unknown = update("later", "map_events", json!("0:0:2"), json!({"x": u16_(1)}));
    let codes = project
        .codes(json!([person("new", "0:0", (1, 1)), unknown]))
        .await;
    assert_eq!(codes[0].0, "ENTITY_REF_MISSING");
}

#[tokio::test]
async fn two_resources_cant_undo_each_other() {
    let project = Project::new().await;
    let x = |name, schema, x| update(name, schema, json!("0:0:0"), json!({"x": u16_(x)}));
    let twice = json!([x("a", "map_events", 3), x("b", "map_npcs", 4)]);
    assert_eq!(project.codes(twice).await[0].0, "CONFLICTING_CHANGE");
    let looks = json!([
        update(
            "a",
            "map_events",
            json!("0:0:0"),
            json!({"graphics_id": u8_(2)})
        ),
        update(
            "b",
            "map_events",
            json!("0:0:0"),
            json!({"sprite": link("0")})
        ),
    ]);
    assert_eq!(project.codes(looks).await[0].0, "CONFLICTING_CHANGE");
    let then_gone = json!([
        x("a", "map_events", 3),
        delete("b", "map_events", json!("0:0:0"))
    ]);
    assert_eq!(project.codes(then_gone).await[0].0, "CONFLICTING_CHANGE");
    assert_eq!(
        project
            .codes(json!([sprite("a", "1"), sprite("b", "1")]))
            .await[0]
            .0,
        "PATCH_OVERLAP"
    );
}

#[tokio::test]
async fn every_problem_with_a_new_person_comes_back_at_once() {
    let project = Project::new().await;
    let codes = project
        .codes(json!([create(
            "npc",
            "map_events",
            json!({
                "map_id": text("0:0"), "x": u16_(6), "y": u16_(4), "local_id": u8_(2),
                "sprite": link("3"), "script": link("0x001000"), "elevation": u8_(16),
                "movement_type": u8_(200), "trainer_type": u16_(9), "flag_id": u16_(0x2000),
                "script_ptr": {"kind": "pointer", "value": 0}, "hat": u8_(1)
            })
        )]))
        .await;
    let paths: BTreeSet<_> = codes
        .iter()
        .filter_map(|(_, path)| path.as_deref())
        .collect();
    let expected = [
        "x",
        "y",
        "local_id",
        "sprite",
        "script",
        "elevation",
        "movement_type",
        "trainer_type",
        "flag_id",
        "script_ptr",
        "hat",
    ];
    let expected: Vec<_> = expected
        .iter()
        .map(|name| format!("/fields/{name}"))
        .collect();
    assert_eq!(paths, expected.iter().map(String::as_str).collect());

    let nowhere = codes_of(
        &project,
        "map_events",
        json!({"map_id": text("0:9"), "elevation": u8_(16)}),
    )
    .await;
    assert_eq!(
        nowhere,
        [
            "ENTITY_REF_MISSING",
            "MISSING_FIELD",
            "MISSING_FIELD",
            "FIELD_OUT_OF_RANGE"
        ]
    );
    let both = json!({"map_id": text("0:0"), "x": u16_(1), "y": u16_(1), "sprite": link("1"), "graphics_id": u8_(2)});
    assert_eq!(
        codes_of(&project, "map_events", both).await,
        ["CONFLICTING_FIELDS"]
    );
}

/// A form shows only what can be set, and leaves out what was left blank.
#[tokio::test]
async fn a_form_can_fill_in_whatever_a_new_one_is_missing() {
    let project = Project::new().await;
    for (schema, needed) in [
        ("map_events", &["map_id", "x", "y"][..]),
        ("map_warps", &["dest_map", "dest_warp", "map_id", "x", "y"]),
        ("map_triggers", &["map_id", "script", "var", "x", "y"]),
    ] {
        let known = project.adapter.schemas().iter().find(|s| s.id == schema);
        let known = known.expect("schema");
        let missing = |fields| project.codes(json!([create("new", schema, fields)]));
        for (fields, given) in [
            (json!({}), ""),
            (json!({"map_id": link("0:0")}), "map_id"),
            (json!({"map_id": link("0:2")}), "map_id"),
        ] {
            let codes = missing(fields).await.into_iter();
            let mut paths: Vec<_> = codes
                .filter(|(code, _)| code == "MISSING_FIELD")
                .map(|(_, path)| path.expect("path").replace("/fields/", ""))
                .collect();
            paths.sort();
            let left: Vec<_> = needed.iter().filter(|name| **name != given).collect();
            assert_eq!(paths.iter().collect::<Vec<_>>(), left, "{schema} {given}");
        }
        for name in needed {
            let field = known.fields.iter().find(|f| f.name == *name);
            assert!(
                !field.expect("field").constraints.readonly,
                "{schema}.{name}"
            );
        }
    }
    let map = FieldValue::EntityRef("0:0".into());
    assert_eq!(project.read("map_events", "0:0:0").await["map_id"], map);
    assert_eq!(project.read("map_warps", "0:0:0").await["map_id"], map);
}

async fn codes_of(project: &Project, schema: &str, fields: Value) -> Vec<String> {
    let codes = project.codes(json!([create("new", schema, fields)])).await;
    codes.into_iter().map(|(code, _)| code).collect()
}

#[tokio::test]
async fn doors_need_a_place_to_arrive_and_triggers_a_real_variable() {
    let project = Project::new().await;
    let door = |map: &str, door| {
        json!({"map_id": text("0:0"), "x": u16_(1), "y": u16_(1),
        "dest_map": link(map), "dest_warp": u8_(door)})
    };
    for (map, nth) in [("0:1", 1), ("0:9", 0), ("127:127", 5)] {
        let expected = if map == "127:127" {
            None
        } else {
            Some("ENTITY_REF_MISSING")
        };
        let bundle = json!([create("new", "map_warps", door(map, nth))]);
        let out = project.dry_run(&bundle).await;
        assert_eq!(
            out.diagnostics.first().map(|d| d.code.as_str()),
            expected,
            "{map} {nth} {:?}",
            out.diagnostics
        );
    }
    let trigger = json!({"map_id": text("0:0"), "x": u16_(1), "y": u16_(1), "var": u16_(5), "script": link("0x002078")});
    assert_eq!(
        codes_of(&project, "map_triggers", trigger).await,
        ["FIELD_OUT_OF_RANGE"]
    );
}

#[tokio::test]
async fn a_map_takes_64_people_and_no_more() {
    let mut project = Project::new().await;
    let crowd: Vec<_> = (0..62)
        .map(|n| person(&format!("n{n}"), "0:0", (n % 6, n % 4)))
        .collect();
    project.save(json!(crowd)).await;
    assert_eq!(project.ids("map_events", "0:0").await.len(), 64);
    let codes = project
        .codes(json!([person("one_more", "0:0", (0, 0))]))
        .await;
    assert_eq!(codes[0].0, "MAP_LIST_FULL");
}

#[tokio::test]
async fn a_change_never_reaches_another_map() {
    let mut project = Project::new().await;
    // These two maps share everything on them.
    for resource in [
        person("a", "0:2", (0, 0)),
        delete("b", "map_events", json!("0:3:0")),
    ] {
        assert_eq!(
            project.codes(json!([resource])).await[0].0,
            "SHARED_MAP_EVENTS"
        );
    }
    // These share only their list of people, so the changed one gets its own.
    let other = project.read("map_events", "1:1:0").await;
    project
        .save(json!([update(
            "a",
            "map_events",
            json!("1:0:0"),
            json!({"elevation": u8_(5)})
        )]))
        .await;
    assert_eq!(
        project.read("map_events", "1:0:0").await["elevation"],
        FieldValue::U8(5)
    );
    assert_eq!(project.read("map_events", "1:1:0").await, other);
    project
        .save(json!([delete("b", "map_events", json!("1:1:0"))]))
        .await;
    assert_eq!(project.ids("map_events", "1:0").await.len(), 1);
}

#[tokio::test]
async fn single_edits_reach_doors_and_the_values_people_gained() {
    let project = Project::new().await;
    let propose = |schema: &str, id: &str, fields: Value| {
        let params = json!({"project_id": "p", "request_id": format!("{schema}{id}"), "expected_revision": 0,
            "schema_id": schema, "entity_id": id, "fields": fields});
        project.reg.dispatch("entity_propose", params, &project.ctx)
    };
    propose("map_warps", "0:1:0", json!({"x": u16_(4)}))
        .await
        .expect("door");
    propose("map_events", "0:0:0", json!({"elevation": u8_(4)}))
        .await
        .expect("person");
    let refused = propose("map_warps", "0:1:0", json!({"dest_warp": u8_(3)})).await;
    assert!(refused
        .expect_err("no such door")
        .to_string()
        .contains("no door 3"));
}

#[tokio::test]
async fn neighbours_in_one_list_can_change_in_one_batch() {
    let mut project = Project::new().await;
    let edit = |id: &str| json!({"schema_id": "map_npcs", "entity_id": id, "fields": {"elevation": u8_(4)}});
    let batch = json!({"project_id": "p", "request_id": "batch", "expected_revision": 0,
        "edits": [edit("0:0:0"), edit("0:0:1")]});
    let asked = project
        .call("entity_batch_propose", batch)
        .await
        .expect("batch");
    let saved = project
        .ctx
        .writer
        .commit_proposal("p", asked["id"].as_str().expect("id"))
        .await;
    project.rev = saved.expect("commit").rev;
    assert!(project.is_known().await);
    for id in ["0:0:0", "0:0:1"] {
        assert_eq!(
            project.read("map_events", id).await["elevation"],
            FieldValue::U8(4)
        );
    }
}

#[tokio::test]
async fn sending_the_same_person_twice_changes_the_one_already_there() {
    let mut project = Project::new().await;
    let guard = |x| {
        json!([{"ref": "guard", "kind": "entity", "op": "upsert", "schema_id": "map_npcs",
        "match_key": {"map_id": link("0:0"), "local_id": u8_(9)},
        "fields": {"map_id": text("0:0"), "local_id": u8_(9), "x": u16_(x), "y": u16_(1)}}])
    };
    let made = project.save(guard(1)).await;
    assert_eq!(made.planned_operations[0].resolved_op, "create");
    let moved = project.save(guard(2)).await;
    assert_eq!(moved.planned_operations[0].resolved_op, "update");
    assert_eq!(project.ids("map_events", "0:0").await.len(), 3);
    assert_eq!(
        project.read("map_events", "0:0:2").await["x"],
        FieldValue::U16(2)
    );

    let again = project.dry_run(&guard(2)).await;
    assert_eq!((again.ok, again.patch_count), (true, 0));
    assert_eq!(again.diagnostics[0].code, "NOTHING_TO_CHANGE");
}

/// Prints counts only.
#[test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
fn people_can_be_added_across_a_retail_game() {
    let (rom, adapter) = crate::adapters::gen3_engine::tests::retail_emerald();
    let original = BaseProvenance {
        sha256: &adapter.profile().base_sha256,
        rom: &rom,
    };
    let program = ScriptProgram {
        entry: "main".into(),
        blocks: vec![ScriptBlock {
            label: "main".into(),
            ops: vec![ScriptOp::LockPlayer, ScriptOp::ReleasePlayer, ScriptOp::End],
        }],
        metadata: BTreeMap::new(),
    };
    let header = GbaPlatformAdapter::new()
        .probe_header(&rom)
        .expect("header");
    for schema in ["map_warps", "map_triggers", "map_scripts"] {
        println!(
            "{} in {schema}",
            adapter.list_entities(&rom, schema).expect(schema).len()
        );
    }
    let maps = adapter.list_entities(&rom, "maps").expect("maps");
    let mut outcomes = BTreeMap::<String, usize>::new();
    for map in maps.iter().step_by(12) {
        let mut game = rom.clone();
        let script = adapter
            .stage_script(&game, "map_scripts", None, &program, Some(original))
            .expect("script");
        write(&mut game, &script.patches);
        let fields = BTreeMap::from([
            ("map_id".to_owned(), FieldValue::Text(map.id.0.clone())),
            ("x".to_owned(), FieldValue::U16(0)),
            ("y".to_owned(), FieldValue::U16(0)),
            (
                "script".to_owned(),
                FieldValue::EntityRef(script.resolved_id),
            ),
        ]);
        let create = AuthoringMutation::Create {
            schema_id: "map_events".into(),
            id: None,
            fields,
        };
        let person = adapter
            .stage_authoring_mutation(&game, &create, Some(original))
            .expect("person");
        if let Some(problem) = person.diagnostics.first() {
            *outcomes.entry(problem.code.clone()).or_default() += 1;
            continue;
        }
        write(&mut game, &person.patches);
        assert!(
            adapter
                .match_rom_with_base(&header, &game, Some(original))
                .is_matched(),
            "{}",
            map.id
        );
        *outcomes.entry("added".into()).or_default() += 1;
    }
    println!("{outcomes:?}");
    let expected = [
        "added",
        "SHARED_MAP_EVENTS",
        "MAP_HOLDS_NOTHING",
        "MAP_LIST_FULL",
    ];
    assert!(outcomes
        .keys()
        .all(|code| expected.contains(&code.as_str())));
    assert!(outcomes["added"] > maps.len() / 24);
}

#[test]
fn games_without_room_offer_no_additions() {
    let full = Game::new();
    let schema = |game: &Game, id: &str| {
        let schemas = game.adapter.schemas().iter();
        schemas.clone().find(|s| s.id == id).cloned()
    };
    let kinds = |game: &Game| {
        let header = GbaPlatformAdapter::new()
            .probe_header(&game.rom)
            .expect("header");
        let ProfileMatch::Matched { capabilities, .. } = game.adapter.match_rom(&header, &game.rom)
        else {
            panic!("known game");
        };
        let kinds = capabilities.into_iter().map(|c| c.kind);
        kinds.collect::<BTreeSet<_>>()
    };
    let added = [
        CapabilityKind::EntityCreate,
        CapabilityKind::EntityDelete,
        CapabilityKind::ScriptEdit,
    ];
    for id in ["map_events", "map_warps", "map_triggers"] {
        let schema = schema(&full, id).expect("schema");
        assert!(schema.operations.contains(&SchemaOperation::Create));
        assert!(schema.creation_template.is_some());
        // Whatever a value can link to can be listed.
        for field in &schema.fields {
            if let FieldType::EntityRef { target_schema } = &field.field_type {
                let targets = full.adapter.list_entities(&full.rom, target_schema);
                assert!(!targets.expect("listed").is_empty(), "{id}.{}", field.name);
            }
        }
    }
    assert!(added.iter().all(|kind| kinds(&full).contains(kind)));

    let no_room = Game::with(|_, profile| profile.free_space.clear());
    assert!(added.iter().all(|kind| !kinds(&no_room).contains(kind)));
    assert_eq!(schema(&no_room, "map_warps"), None);
    let people = schema(&no_room, "map_events").expect("people");
    assert_eq!(people.operations, [SchemaOperation::Update]);
}
