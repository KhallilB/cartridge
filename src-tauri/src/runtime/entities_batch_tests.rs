use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use serde_json::json;

use super::tests::{build_runtime, TempDir};
use crate::adapters::gen3_engine::tests::{
    synthetic_emerald_fixture, CLASS_NAMES_AT, ROM_VERIFICATIONS,
};
use crate::adapters::gen3_engine::{encode_gen3_text, Gen3Adapter};
use crate::runtime::preview::preview_tests::DungeonAdapter;
use crate::runtime::registry::{CommandContext, CommandRegistry};
use crate::runtime::writer::ProposalDraft;
use crate::sdk::{
    AdapterError, BaseProvenance, BytePatch, EntityId, EntityRecord, EntitySchema, EntitySummary,
    FieldValue, GameAdapter, ProfileMatch, RomHeader, StagedEdit,
};

#[tokio::test]
async fn entity_batch_propose_is_atomic_and_rejects_empty_overlap_or_invalid() {
    let (rom, adapter) = synthetic_emerald_fixture();
    let dir = TempDir::new("batch");
    let (reg, ctx) = build_runtime(&dir.0, Arc::new(adapter));
    ctx.writer
        .create_project("p1", "Emerald Fixture", &rom)
        .await
        .expect("create project");
    let empty = reg
        .dispatch(
            "entity_batch_propose",
            json!({"project_id": "p1", "request_id": "b-empty", "expected_revision": 0, "edits": []}),
            &ctx,
        )
        .await
        .expect_err("empty batch");
    assert_eq!(empty.code(), "INVALID_PARAMS");
    let overlap = reg
        .dispatch(
            "entity_batch_propose",
            json!({
                "project_id": "p1", "request_id": "b-overlap", "expected_revision": 0,
                "edits": [
                    {"schema_id": "trainers", "entity_id": "1", "fields": {"party_0_lvl": {"kind": "u8", "value": 40}}},
                    {"schema_id": "trainers", "entity_id": "1", "fields": {"party_0_lvl": {"kind": "u8", "value": 41}}}
                ]
            }),
            &ctx,
        )
        .await
        .expect_err("overlap batch");
    assert_eq!(overlap.code(), "INVALID_PARAMS");
    let invalid = reg
        .dispatch(
            "entity_batch_propose",
            json!({
                "project_id": "p1", "request_id": "b-bad", "expected_revision": 0,
                "edits": [
                    {"schema_id": "trainers", "entity_id": "1", "fields": {"party_0_lvl": {"kind": "u8", "value": 40}}},
                    {"schema_id": "trainers", "entity_id": "1", "fields": {"__bad__": {"kind": "u8", "value": 1}}}
                ]
            }),
            &ctx,
        )
        .await
        .expect_err("invalid field");
    assert_eq!(invalid.code(), "INVALID_PARAMS");
    assert_eq!(
        ctx.writer.list_proposals("p1").await.expect("list").len(),
        0
    );
    let ok = reg
        .dispatch(
            "entity_batch_propose",
            json!({
                "project_id": "p1", "request_id": "b-ok", "expected_revision": 0,
                "edits": [
                    {"schema_id": "trainers", "entity_id": "1", "fields": {"party_0_lvl": {"kind": "u8", "value": 40}}},
                    {"schema_id": "trainers", "entity_id": "1", "fields": {"party_0_species": {"kind": "u16", "value": 25}}}
                ]
            }),
            &ctx,
        )
        .await
        .expect("valid batch");
    let detail = reg
        .dispatch(
            "proposal_get",
            json!({"project_id": "p1", "proposal_id": ok["id"]}),
            &ctx,
        )
        .await
        .expect("detail");
    assert_eq!(detail["patch_summary"]["kind"], "byte_patches");
    assert_eq!(detail["patch_summary"]["patch_count"], 2);
}

/// Counts full ROM verifications, which hash the whole image.
struct CountingAdapter {
    inner: Gen3Adapter,
    verifications: AtomicUsize,
}

impl GameAdapter for CountingAdapter {
    fn match_rom(&self, header: &RomHeader, rom: &[u8]) -> ProfileMatch {
        self.match_rom_with_base(header, rom, None)
    }
    fn match_rom_with_base(
        &self,
        header: &RomHeader,
        rom: &[u8],
        base: Option<BaseProvenance<'_>>,
    ) -> ProfileMatch {
        self.verifications.fetch_add(1, Ordering::SeqCst);
        self.inner.match_rom_with_base(header, rom, base)
    }
    fn schemas(&self) -> &[EntitySchema] {
        self.inner.schemas()
    }
    fn list_entities(&self, rom: &[u8], schema: &str) -> Result<Vec<EntitySummary>, AdapterError> {
        self.inner.list_entities(rom, schema)
    }
    fn read_entity(
        &self,
        rom: &[u8],
        schema: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError> {
        self.inner.read_entity(rom, schema, id)
    }
    fn stage_edit(&self, rom: &[u8], edit: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        self.inner.stage_edit(rom, edit)
    }
}

#[tokio::test]
async fn entity_get_batch_reads_many_records_with_one_verification() {
    let (rom, inner) = synthetic_emerald_fixture();
    let adapter = Arc::new(CountingAdapter {
        inner,
        verifications: AtomicUsize::new(0),
    });
    let dir = TempDir::new("get-batch");
    let (reg, ctx) = build_runtime(&dir.0, Arc::clone(&adapter) as Arc<dyn GameAdapter>);
    ctx.writer
        .create_project("p1", "Emerald Fixture", &rom)
        .await
        .expect("create project");
    let read = |ids: Vec<String>| {
        reg.dispatch(
            "entity_get_batch",
            json!({"project_id": "p1", "schema_id": "trainers", "entity_ids": ids, "rev": 0}),
            &ctx,
        )
    };

    let batch = read(vec!["1".into(), "0".into()]).await.expect("batch");
    assert_eq!(adapter.verifications.load(Ordering::SeqCst), 1);
    assert_eq!(batch["rev"], 0);
    let mut singles = Vec::new();
    for id in ["1", "0"] {
        let one = reg
            .dispatch(
                "entity_get",
                json!({"project_id": "p1", "schema_id": "trainers", "entity_id": id}),
                &ctx,
            )
            .await
            .expect("single");
        singles.push(one["record"].clone());
    }
    assert_eq!(batch["records"], json!(singles));

    let unknown = read(vec!["1".into(), "99999".into()]).await;
    assert_eq!(unknown.expect_err("unknown id").code(), "INVALID_PARAMS");
    for count in [0, 101] {
        let err = read(vec!["1".into(); count])
            .await
            .expect_err("wrong number of records");
        assert_eq!(err.code(), "INVALID_PARAMS");
        assert_eq!(err.to_string(), "Ask for 1 to 100 records at a time");
    }
}

#[test]
fn record_batches_stop_at_the_byte_budget() {
    let record = |len: usize| EntityRecord {
        schema_id: "maps".into(),
        id: EntityId::from("0:0"),
        fields: BTreeMap::from([("tiles".into(), FieldValue::Bytes(vec![255; len]))]),
    };
    assert_eq!(
        super::collect_records([Ok(record(8)), Ok(record(8))])
            .expect("small batch")
            .len(),
        2
    );
    let big = super::MAX_ENTITY_BATCH_RESPONSE_BYTES / 4;
    let err = super::collect_records([Ok(record(big / 2)), Ok(record(big / 2)), Ok(record(big))])
        .map(|records| records.len())
        .expect_err("over budget");
    assert_eq!(err.code(), "INVALID_PARAMS");
}

#[tokio::test]
async fn a_batch_read_stops_at_the_byte_limit_and_counts_names() {
    let name_len = super::MAX_ENTITY_BATCH_RESPONSE_BYTES / 4;
    let adapter = Arc::new(DungeonAdapter {
        name_len,
        ..DungeonAdapter::default()
    });
    let dir = TempDir::new("batch-names-size");
    let (reg, ctx) = build_runtime(&dir.0, Arc::clone(&adapter) as Arc<dyn GameAdapter>);
    ctx.writer
        .create_project("p1", "Dungeon", &DungeonAdapter::rom())
        .await
        .expect("create project");
    // Only the names are long. The fourth goes over, so the last two are never read.
    let err = reg
        .dispatch(
            "entity_get_batch",
            json!({"project_id": "p1", "schema_id": "rooms", "entity_ids": ["0", "1", "2", "3", "4", "5"]}),
            &ctx,
        )
        .await
        .expect_err("over the limit");
    assert_eq!(err.code(), "INVALID_PARAMS");
    assert_eq!(adapter.reads.load(Ordering::SeqCst), 4);
}

#[tokio::test]
async fn batch_edits_to_one_record_are_checked_together() {
    let (rom, adapter) = synthetic_emerald_fixture();
    let dir = TempDir::new("batch-merge");
    let (reg, ctx) = build_runtime(&dir.0, Arc::new(adapter));
    ctx.writer
        .create_project("p1", "Emerald Fixture", &rom)
        .await
        .expect("create project");
    let edit = |id: &str, field: &str, value: u8| json!({"schema_id": "trainers", "entity_id": id, "fields": {field: {"kind": "u8", "value": value}}});

    // Trainer 1 has two party members, so each edit is valid until the party shrinks to one.
    for (why, edits) in [
        (
            "edits a member the batch removes",
            [edit("1", "party_size", 1), edit("1", "party_1_lvl", 40)],
        ),
        (
            "names the trainer two ways",
            [edit("1", "party_size", 1), edit("01", "party_1_lvl", 40)],
        ),
        (
            "sets one field twice",
            [edit("1", "party_0_lvl", 40), edit("1", "party_0_lvl", 40)],
        ),
    ] {
        let err = reg
            .dispatch(
                "entity_batch_propose",
                json!({"project_id": "p1", "request_id": why, "expected_revision": 0, "edits": edits}),
                &ctx,
            )
            .await
            .expect_err(why);
        assert_eq!(err.code(), "INVALID_PARAMS", "{why}");
    }
}

#[tokio::test]
async fn batch_errors_name_the_record_that_failed() {
    let (rom, adapter) = synthetic_emerald_fixture();
    let dir = TempDir::new("batch-names");
    let (reg, ctx) = build_runtime(&dir.0, Arc::new(adapter));
    ctx.writer
        .create_project("p1", "Emerald Fixture", &rom)
        .await
        .expect("create project");
    let level = |id: &str, slot: u8| json!({"schema_id": "trainers", "entity_id": id, "fields": {format!("party_{slot}_lvl"): {"kind": "u8", "value": 40}}});

    // Trainer 2 has one party member, so slot 1 is the only bad edit.
    let err = reg
        .dispatch(
            "entity_batch_propose",
            json!({"project_id": "p1", "request_id": "b-names", "expected_revision": 0, "edits": [level("1", 1), level("2", 1)]}),
            &ctx,
        )
        .await
        .expect_err("slot 1 on trainer 2");
    assert_eq!(
        err.to_string(),
        "STEVEN: Party 2 level: the party has only 1"
    );
}

#[tokio::test]
async fn batch_size_is_capped_and_does_not_add_rom_verifications() {
    let (rom, adapter) = synthetic_emerald_fixture();
    let dir = TempDir::new("batch-cost");
    let (reg, ctx) = build_runtime(&dir.0, Arc::new(adapter));
    ctx.writer
        .create_project("p1", "Emerald Fixture", &rom)
        .await
        .expect("create project");
    let level = |id: &str| json!({"schema_id": "trainers", "entity_id": id, "fields": {"party_0_lvl": {"kind": "u8", "value": 40}}});
    let mut costs = Vec::new();
    for (request, edits, accepted) in [
        ("one", vec![level("1")], true),
        ("two", vec![level("1"), level("2")], true),
        ("too-many", vec![level("1"); 101], false),
    ] {
        ROM_VERIFICATIONS.set(0);
        let result = reg
            .dispatch(
                "entity_batch_propose",
                json!({"project_id": "p1", "request_id": request, "expected_revision": 0, "edits": edits}),
                &ctx,
            )
            .await;
        assert_eq!(result.is_ok(), accepted, "{request}");
        costs.push(ROM_VERIFICATIONS.get());
    }
    assert_eq!(costs[1], costs[0], "a second edit verified the ROM again");
    assert_eq!(costs[2], 0, "an oversized batch was not refused up front");
}

#[tokio::test]
async fn one_request_id_can_be_used_in_several_projects() {
    let (rom, adapter) = synthetic_emerald_fixture();
    let dir = TempDir::new("request-scope");
    let (reg, ctx) = build_runtime(&dir.0, Arc::new(adapter));
    for project in ["a", "b", "a-x"] {
        ctx.writer
            .create_project(project, "Emerald Fixture", &rom)
            .await
            .expect("create project");
    }
    let fields = json!({"party_0_lvl": {"kind": "u8", "value": 40}});
    for (command, extra) in [
        (
            "entity_propose",
            json!({"schema_id": "trainers", "entity_id": "1", "fields": fields}),
        ),
        (
            "entity_batch_propose",
            json!({"edits": [{"schema_id": "trainers", "entity_id": "1", "fields": fields}]}),
        ),
        (
            "checkpoint_pin_propose",
            json!({"rev": 0, "label": "Start"}),
        ),
    ] {
        // "a" + "x-r" and "a-x" + "r" must not join into one id either.
        for (project, request) in [("a", "r"), ("b", "r"), ("a", "x-r"), ("a-x", "r")] {
            let mut params = extra.clone();
            params["project_id"] = json!(project);
            params["request_id"] = json!(format!("{request}-{command}"));
            params["expected_revision"] = json!(0);
            let proposal = reg
                .dispatch(command, params, &ctx)
                .await
                .unwrap_or_else(|e| panic!("{command} in {project}: {e:?}"));
            assert_eq!(proposal["project_id"], project);
        }
    }
}

#[tokio::test]
async fn edit_tools_tell_agents_how_to_write_a_field() {
    let (_dir, reg, ctx) = emerald_project("field-shape").await;
    let commands = reg.list_commands(&BTreeSet::new());
    let in_edits = "/properties/edits/items/properties/fields";
    for (tool, fields) in [
        ("entity_propose", "/properties/fields"),
        ("entity_batch_propose", in_edits),
        ("change_preview", in_edits),
    ] {
        let meta = commands.iter().find(|m| m.name == tool).expect("tool");
        let shape = meta.input_schema.pointer(fields).expect("fields schema");
        assert_eq!(
            shape["additionalProperties"]["required"],
            json!(["kind", "value"]),
            "{tool}"
        );
    }
    for (field, plain, wanted) in [
        (
            "party_0_lvl",
            json!(20),
            r#"Party 1 level: send party_0_lvl as {"kind":"u8","value":20}"#,
        ),
        (
            "party_1_lvl",
            json!(21),
            r#"Party 2 level: send party_1_lvl as {"kind":"u8","value":21}"#,
        ),
        (
            "trainer_name",
            json!("JO"),
            r#"Name: send trainer_name as {"kind":"text","value":"JO"}"#,
        ),
    ] {
        let edit = json!({"schema_id": "trainers", "entity_id": "1", "fields": {field: plain}});
        let mut single = edit.clone();
        single["project_id"] = "p1".into();
        single["request_id"] = "plain".into();
        single["expected_revision"] = 0.into();
        let batch = json!({"project_id": "p1", "request_id": "plain", "expected_revision": 0, "edits": [edit]});
        for (tool, args) in [("entity_propose", single), ("entity_batch_propose", batch)] {
            let err = reg
                .dispatch(tool, args, &ctx)
                .await
                .expect_err("plain value");
            assert_eq!(err.code(), "INVALID_PARAMS");
            assert!(err.to_string().ends_with(wanted), "{tool}: {err}");
        }
    }
}

#[tokio::test]
async fn music_and_gender_from_two_batch_items_make_one_patch() {
    let (_dir, reg, ctx) = emerald_project("batch-packed").await;
    let edit = |field: &str, value: u8| json!({"schema_id": "trainers", "entity_id": "1", "fields": {field: {"kind": "u8", "value": value}}});
    let proposal = reg
        .dispatch(
            "entity_batch_propose",
            json!({"project_id": "p1", "request_id": "packed", "expected_revision": 0, "edits": [edit("encounter_music", 4), edit("gender", 1)]}),
            &ctx,
        )
        .await
        .expect("batch");
    let detail = reg
        .dispatch(
            "proposal_get",
            json!({"project_id": "p1", "proposal_id": proposal["id"]}),
            &ctx,
        )
        .await
        .expect("detail");
    assert_eq!(detail["patch_summary"]["patch_count"], 1);
}

async fn emerald_project(label: &str) -> (TempDir, Arc<CommandRegistry>, CommandContext) {
    let (rom, adapter) = synthetic_emerald_fixture();
    let dir = TempDir::new(label);
    let (reg, ctx) = build_runtime(&dir.0, Arc::new(adapter));
    ctx.writer
        .create_project("p1", "Emerald Fixture", &rom)
        .await
        .expect("create project");
    (dir, reg, ctx)
}

/// Saves class 1's name as these bytes, which makes revision 1.
async fn overwrite_class_1(reg: &CommandRegistry, ctx: &CommandContext, name: &[u8]) {
    reg.dispatch(
        "changes_propose",
        json!({
            "id": "names", "project_id": "p1", "request_id": "names", "expected_revision": 0,
            "what_changes": "Something in the test game changes",
            "patches": [{"name": "Test part", "offset": CLASS_NAMES_AT + 13, "bytes": name}]
        }),
        ctx,
    )
    .await
    .expect("propose");
    reg.dispatch(
        "changes_commit",
        json!({"project_id": "p1", "proposal_id": "names"}),
        ctx,
    )
    .await
    .expect("commit");
}

#[tokio::test]
async fn entity_get_answers_with_names() {
    let (_dir, reg, ctx) = emerald_project("get-names").await;
    let mut singles = Vec::new();
    for id in ["2", "0", "1"] {
        let params = json!({"project_id": "p1", "schema_id": "trainers", "entity_id": id});
        singles.push(reg.dispatch("entity_get", params, &ctx).await.expect("get"));
    }
    let may = &singles[2];
    assert_eq!(may["names"]["trainer_class"], "Guard");
    assert_eq!(may["names"]["gender"], "Male");
    assert_eq!(may["names"].get("party_0_lvl"), None);
    assert_eq!(may["limits"]["party_size"]["max"], 2);

    let batch = reg
        .dispatch(
            "entity_get_batch",
            json!({"project_id": "p1", "schema_id": "trainers", "entity_ids": ["2", "0", "1"]}),
            &ctx,
        )
        .await
        .expect("batch");
    let names: Vec<_> = singles.iter().map(|one| one["names"].clone()).collect();
    assert_eq!(batch["names"], json!(names));
}

#[tokio::test]
async fn a_damaged_name_table_leaves_numbers() {
    let (_dir, reg, ctx) = emerald_project("damaged-names").await;
    overwrite_class_1(&reg, &ctx, &[0xBB; 13]).await;

    let one = reg
        .dispatch(
            "entity_get",
            json!({"project_id": "p1", "schema_id": "trainers", "entity_id": "1"}),
            &ctx,
        )
        .await
        .expect("the record still reads");
    assert_eq!(one["rev"], 1);
    assert_eq!(
        one["record"]["fields"]["trainer_class"],
        json!({"kind": "u8", "value": 1})
    );
    assert_eq!(one["names"].get("trainer_class"), None);
    assert_eq!(one["names"]["gender"], "Male");
    let batch = reg
        .dispatch(
            "entity_get_batch",
            json!({"project_id": "p1", "schema_id": "trainers", "entity_ids": ["1"]}),
            &ctx,
        )
        .await
        .expect("the batch still reads");
    assert_eq!(batch["records"], json!([one["record"]]));
    assert_eq!(batch["names"], json!([one["names"]]));

    let err = reg
        .dispatch(
            "entity_names",
            json!({"project_id": "p1", "list": "trainer_classes"}),
            &ctx,
        )
        .await
        .expect_err("no names to list");
    assert_eq!(err.code(), "INVALID_PARAMS");
}

#[tokio::test]
async fn entity_names_lists_a_version_as_it_was() {
    let (_dir, reg, ctx) = emerald_project("list-names").await;
    let renamed = encode_gen3_text("NIGHT OWL", 13).expect("encode");
    overwrite_class_1(&reg, &ctx, &renamed).await;

    for (rev, answered, class_1) in [(Some(0), 0, "Guard"), (None, 1, "Night Owl")] {
        let mut params = json!({"project_id": "p1", "list": "trainer_classes"});
        if let Some(rev) = rev {
            params["rev"] = json!(rev);
        }
        let answer = reg.dispatch("entity_names", params, &ctx).await;
        assert_eq!(
            answer.expect("names"),
            json!({
                "project_id": "p1", "rev": answered, "list": "trainer_classes",
                "names": [
                    {"value": 0, "name": "Scout"},
                    {"value": 1, "name": class_1},
                    {"value": 2, "name": "Medic"}
                ],
                "total": 3, "offset": 0, "limit": 3, "truncated": false, "next_offset": null
            })
        );
    }
    let err = reg
        .dispatch(
            "entity_names",
            json!({"project_id": "p1", "list": "nope"}),
            &ctx,
        )
        .await
        .expect_err("unknown list");
    assert_eq!(err.code(), "INVALID_PARAMS");
}

#[tokio::test]
async fn a_batch_suggestion_keeps_each_record_and_value() {
    let (_dir, reg, ctx) = emerald_project("batch-detail").await;
    let level = |value: u8| json!({"kind": "u8", "value": value});
    let proposal = reg
        .dispatch(
            "entity_batch_propose",
            json!({"project_id": "p1", "request_id": "detail", "expected_revision": 0, "edits": [
                {"schema_id": "trainers", "entity_id": "2", "fields": {"party_0_lvl": level(50)}},
                {"schema_id": "trainers", "entity_id": "1", "fields": {"party_0_lvl": level(40)}},
                {"schema_id": "trainers", "entity_id": "2", "fields": {"trainer_name": {"kind": "text", "value": "Zed"}}}
            ]}),
            &ctx,
        )
        .await
        .expect("batch");
    let stored: serde_json::Value =
        serde_json::from_str(proposal["patch_json"].as_str().expect("patch_json")).expect("json");
    // One for each record, in the order they were first asked for.
    let edits = json!([
        {"schema_id": "trainers", "id": "2", "changes": {
            "party_0_lvl": level(50), "trainer_name": {"kind": "text", "value": "Zed"}
        }},
        {"schema_id": "trainers", "id": "1", "changes": {"party_0_lvl": level(40)}}
    ]);
    assert_eq!(stored["edits"], edits);
    assert_eq!(stored["patches"].as_array().map(Vec::len), Some(3));
    let detail = reg
        .dispatch(
            "proposal_get",
            json!({"project_id": "p1", "proposal_id": proposal["id"]}),
            &ctx,
        )
        .await
        .expect("detail");
    assert_eq!(detail["patch_summary"]["edits"], edits);

    let one = reg
        .dispatch(
            "entity_propose",
            json!({"project_id": "p1", "request_id": "one", "expected_revision": 0, "schema_id": "trainers", "entity_id": "1", "fields": {"party_0_lvl": level(40)}}),
            &ctx,
        )
        .await
        .expect("one record");
    assert_eq!(
        one["patch_json"],
        r#"{"kind":"byte_patches","patches":[{"offset":2050,"bytes":[40]}],"schema_id":"trainers","entity_id":"1","fields":{"party_0_lvl":{"kind":"u8","value":40}}}"#
    );
}

/// Stores this text as a pending suggestion, as an earlier version of the app left it.
async fn store_suggestion(ctx: &CommandContext, id: &str, rev: i64, patch_json: &str) {
    let draft = ProposalDraft {
        id: id.into(),
        project_id: "p1".into(),
        request_id: id.into(),
        expected_revision: rev,
        patch_json: patch_json.into(),
        replaces: None,
    };
    ctx.writer.propose(draft).await.expect("store");
}

#[tokio::test]
async fn a_suggestion_stored_before_this_still_commits() {
    let (_dir, reg, ctx) = emerald_project("stored-before").await;
    for (rev, id, stored, trainer, level) in [
        (
            0,
            "several-records",
            r#"{"kind":"byte_patches","patches":[{"offset":2050,"bytes":[40]},{"offset":2306,"bytes":[50]}]}"#,
            "2",
            50,
        ),
        (
            1,
            "one-record",
            r#"{"kind":"byte_patches","patches":[{"offset":2050,"bytes":[41]}],"schema_id":"trainers","entity_id":"1","fields":{"party_0_lvl":{"kind":"u8","value":41}}}"#,
            "1",
            41,
        ),
    ] {
        store_suggestion(&ctx, id, rev, stored).await;
        let params = json!({"project_id": "p1", "proposal_id": id});
        let detail = reg.dispatch("proposal_get", params.clone(), &ctx).await;
        let summary = &detail.expect("opens")["patch_summary"];
        assert_eq!(summary["kind"], "byte_patches", "{id}");
        assert_eq!(summary["edits"], serde_json::Value::Null, "{id}");
        reg.dispatch("changes_commit", params, &ctx)
            .await
            .expect(id);
        let params = json!({"project_id": "p1", "schema_id": "trainers", "entity_id": trainer});
        let saved = reg.dispatch("entity_get", params, &ctx).await.expect("get");
        assert_eq!(saved["rev"], rev + 1);
        assert_eq!(saved["record"]["fields"]["party_0_lvl"]["value"], level);
    }
}

#[tokio::test]
async fn a_suggestion_with_damaged_detail_is_refused_whole() {
    let (_dir, reg, ctx) = emerald_project("damaged-detail").await;
    let patches = r#""kind":"byte_patches","patches":[{"offset":2050,"bytes":[40]}]"#;
    for (id, damage) in [
        ("edits", r#""edits":[{"schema_id":"trainers"}]"#),
        ("no-edits", r#""edits":[]"#),
        (
            "fields",
            r#""schema_id":"trainers","entity_id":"1","fields":{"party_0_lvl":40}"#,
        ),
    ] {
        store_suggestion(&ctx, id, 0, &format!("{{{patches},{damage}}}")).await;
        let params = json!({"project_id": "p1", "proposal_id": id});
        let err = reg
            .dispatch("changes_commit", params, &ctx)
            .await
            .expect_err(id);
        assert_eq!(err.code(), "INVALID_PARAMS", "{id}");
    }
    let revisions = ctx.writer.list_revisions("p1").await.expect("revisions");
    assert_eq!(revisions.len(), 1);
}
