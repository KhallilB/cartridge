//! What a preview shows as refused, saving and suggesting refuse in the same words.

use std::sync::Arc;

use serde_json::{json, Value};

use crate::adapters::gen3_engine::tests::synthetic_emerald_fixture;
use crate::runtime::preview::preview_tests::{DungeonAdapter, Studio};
use crate::runtime::registry::RuntimeError;
use crate::runtime::writer::ProposalDraft;

fn u8_edit(schema: &str, id: &str, field: &str, value: u8) -> Value {
    json!({"schema_id": schema, "entity_id": id, "fields": {field: {"kind": "u8", "value": value}}})
}

async fn emerald(label: &str) -> Studio {
    let (rom, adapter) = synthetic_emerald_fixture();
    Studio::open(label, &rom, Arc::new(adapter)).await
}

async fn dungeon(label: &str, adapter: DungeonAdapter) -> Studio {
    Studio::open(label, &DungeonAdapter::rom(), Arc::new(adapter)).await
}

async fn suggest_one(
    studio: &Studio,
    id: &str,
    rev: i64,
    edit: &Value,
) -> Result<Value, RuntimeError> {
    let mut params = edit.clone();
    params["project_id"] = json!("p1");
    params["request_id"] = json!(id);
    params["expected_revision"] = json!(rev);
    studio.call("entity_propose", params).await
}

async fn suggest_bytes(
    studio: &Studio,
    id: &str,
    rev: i64,
    byte: u8,
) -> Result<Value, RuntimeError> {
    let timer = json!({"name": "Door timer", "offset": 0x0F00, "bytes": [byte]});
    let params = json!({
        "id": id, "project_id": "p1", "request_id": id, "expected_revision": rev,
        "what_changes": "The door opens sooner", "patches": [timer]
    });
    studio.call("changes_propose", params).await
}

/// The preview's reason. Both record tools must give it too, and store nothing.
async fn refusal(studio: &Studio, name: &str, edit: &Value) -> String {
    let shown = &studio.preview(json!([edit])).await["records"][0];
    assert_eq!(shown["after"], Value::Null, "{edit}");
    let reason = shown["error"].as_str().expect("a reason").to_owned();
    let one = suggest_one(studio, "one", 0, edit).await;
    assert_eq!(one.expect_err("one").to_string(), reason);
    let batch = studio.propose(0, json!([edit])).await;
    let batch = batch.expect_err("batch").to_string();
    assert_eq!(batch, format!("{name}: {reason}"));
    let stored = studio.ctx.writer.list_proposals("p1").await.expect("list");
    assert!(stored.is_empty());
    reason
}

#[tokio::test]
async fn a_read_only_value_cannot_be_changed_even_if_the_adapter_would() {
    let studio = dungeon("staged-read-only", DungeonAdapter::default()).await;
    let door = |to: u8| u8_edit("rooms", "1", "door", to);
    assert_eq!(
        refusal(&studio, "Room of the Bat", &door(3)).await,
        "Door: can't be changed"
    );
    // Room 1's door already leads to room 0, so sending that back is no mistake.
    let mut both = door(0);
    both["fields"]["monster"] = json!({"kind": "u8", "value": 2});
    let shown = &studio.preview(json!([both])).await["records"][0];
    assert_eq!(shown["error"], Value::Null);
}

#[tokio::test]
async fn an_edit_that_changes_nothing_is_refused_and_named() {
    let studio = emerald("staged-nothing").await;
    let level = |id: &str, to: u8| u8_edit("trainers", id, "party_0_lvl", to);
    assert_eq!(
        refusal(&studio, "MAY", &level("1", 15)).await,
        "This changes nothing"
    );

    // Trainer 2 is level 77 already.
    let edits = json!([level("1", 40), level("2", 77)]);
    let preview = studio.preview(edits.clone()).await;
    assert_eq!(preview["records"][0]["error"], Value::Null);
    assert_eq!(preview["records"][1]["error"], "This changes nothing");
    let error = studio
        .propose(0, edits)
        .await
        .expect_err("one does nothing");
    assert_eq!(error.to_string(), "STEVEN: This changes nothing");

    let error = suggest_bytes(&studio, "same", 0, 0).await;
    assert_eq!(
        error.expect_err("the same byte").to_string(),
        "This changes nothing"
    );
}

#[tokio::test]
async fn a_new_suggestion_needs_the_latest_version_and_a_repeated_one_does_not() {
    let studio = emerald("staged-versions").await;
    let level = u8_edit("trainers", "1", "party_0_lvl", 40);
    let batch = json!([u8_edit("trainers", "2", "party_0_lvl", 50)]);
    let bytes = suggest_bytes(&studio, "bytes", 0, 7).await.expect("bytes");
    let one = suggest_one(&studio, "one", 0, &level).await.expect("one");
    let several = studio.propose(0, batch.clone()).await.expect("several");
    let approve = json!({"project_id": "p1", "proposal_id": bytes["id"]});
    studio
        .call("changes_commit", approve)
        .await
        .expect("commit");

    let again = suggest_bytes(&studio, "bytes", 0, 7).await.expect("again");
    assert_eq!(
        (&again["id"], &again["status"]),
        (&bytes["id"], &json!("committed"))
    );
    let again = suggest_one(&studio, "one", 0, &level).await.expect("again");
    assert_eq!(again, one);
    let again = studio.propose(0, batch.clone()).await.expect("again");
    assert_eq!(again, several);

    let mut other = json!({"project_id": "p1", "expected_revision": 0, "edits": batch});
    other["request_id"] = json!("other batch");
    let pin = json!({"project_id": "p1", "request_id": "pin", "expected_revision": 0, "rev": 0, "label": "Start"});
    for refused in [
        suggest_bytes(&studio, "other bytes", 0, 8).await,
        suggest_one(&studio, "other", 0, &level).await,
        studio.call("entity_batch_propose", other).await,
        studio.call("checkpoint_pin_propose", pin).await,
    ] {
        let error = refused.expect_err("version 0 is not the latest");
        assert_eq!(error.code(), "REVISION_CONFLICT");
        assert_eq!(
            error.to_string(),
            "Expected version 0, but the current version is 1. Read the project again, then retry."
        );
    }
}

#[tokio::test]
async fn a_change_that_would_lose_every_record_is_refused_when_suggested() {
    let forgets = DungeonAdapter {
        knows_only_the_original: true,
        ..DungeonAdapter::default()
    };
    let studio = dungeon("staged-forgets", forgets).await;
    let edit = u8_edit("rooms", "1", "monster", 2);
    // A preview runs while typing, so it leaves this check to suggesting.
    let shown = &studio.preview(json!([edit])).await["records"][0];
    assert_eq!(shown["error"], Value::Null);
    let lost = "After this, Cartridge couldn't read or change any of this game's records. Leave out the part that does it.";
    let one = suggest_one(&studio, "one", 0, &edit).await;
    assert_eq!(one.expect_err("one").to_string(), lost);
    let batch = studio.propose(0, json!([edit])).await;
    assert_eq!(batch.expect_err("batch").to_string(), lost);
}

#[tokio::test]
async fn an_unreadable_result_is_refused_when_suggested_too() {
    let studio = dungeon("staged-unreadable", DungeonAdapter::default()).await;
    let edit = u8_edit("rooms", "1", "monster", 200);
    assert_eq!(
        refusal(&studio, "Room of the Bat", &edit).await,
        "Can't read this record after the change: Monster: is a blur"
    );
}

#[tokio::test]
async fn a_game_an_earlier_change_broke_points_an_agent_back_to_a_good_version() {
    let forgets = DungeonAdapter {
        knows_only_the_original: true,
        ..DungeonAdapter::default()
    };
    let studio = dungeon("staged-broken", forgets).await;
    // As a version saved before suggestions were checked for this could be.
    let draft = ProposalDraft {
        id: "breaks".into(),
        project_id: "p1".into(),
        request_id: "breaks".into(),
        expected_revision: 0,
        patch_json: r#"{"kind":"byte_patches","patches":[{"offset":1,"bytes":[7]}]}"#.into(),
        replaces: None,
    };
    let writer = &studio.ctx.writer;
    writer.propose(draft).await.expect("propose");
    writer
        .commit_proposal("p1", "breaks")
        .await
        .expect("commit");

    let read = json!({"project_id": "p1", "schema_id": "rooms", "entity_id": "1"});
    let error = studio.call("entity_get", read).await.expect_err("broken");
    assert_eq!(error.code(), "CAPABILITY_DENIED");
    let message = error.to_agent_payload().message;
    assert!(message.contains("changes_revert_propose"), "{message}");
    assert!(!message.contains("changes_propose"), "{message}");
    assert!(!error.to_string().contains("propose"), "{error}");
}
