use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use serde_json::json;

use super::tests::{build_runtime, TempDir};
use crate::adapters::gen3_engine::tests::synthetic_emerald_fixture;
use crate::adapters::gen3_engine::Gen3Adapter;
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

    for (why, ids) in [
        ("empty", vec![]),
        ("unknown id", vec!["1".into(), "99999".into()]),
        ("over the count limit", vec!["1".to_owned(); 101]),
    ] {
        let err = read(ids).await.expect_err(why);
        assert_eq!(err.code(), "INVALID_PARAMS", "{why}");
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
