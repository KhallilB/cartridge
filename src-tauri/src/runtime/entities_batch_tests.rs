use std::sync::Arc;

use serde_json::json;

use super::tests::{build_runtime, TempDir};
use crate::adapters::gen3_engine::tests::synthetic_emerald_fixture;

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
