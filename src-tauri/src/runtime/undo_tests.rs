use serde_json::{json, Value};

use super::tests::setup_runtime;
use crate::runtime::registry::{CommandContext, CommandRegistry, RuntimeError};
use crate::runtime::writer::ProposalDraft;

type Answer = Result<Value, RuntimeError>;

/// Going back can be suggested by version or by checkpoint.
struct Undo<'a>(&'a CommandRegistry, &'a CommandContext);

impl Undo<'_> {
    async fn call(&self, tool: &str, mut args: Value) -> Answer {
        args["project_id"] = "proj-1".into();
        self.0.dispatch(tool, args, self.1).await
    }

    async fn save(&self, expected: i64, byte: u8) {
        let id = format!("edit-{expected}");
        let edit = json!({ "kind": "byte_patches", "patches": [{ "offset": 0, "bytes": [byte] }] });
        let draft = ProposalDraft {
            id: id.clone(),
            project_id: "proj-1".into(),
            request_id: id.clone(),
            expected_revision: expected,
            patch_json: edit.to_string(),
            replaces: None,
        };
        self.1.writer.propose(draft).await.expect("propose");
        self.commit(&id).await;
    }

    async fn commit(&self, id: &str) {
        self.call("changes_commit", json!({ "proposal_id": id }))
            .await
            .expect("commit");
    }

    async fn to_version(&self, id: &str, target: i64, expected: i64) -> Answer {
        let args = json!({ "id": id, "request_id": id, "target_revision": target, "expected_revision": expected });
        self.call("changes_revert_propose", args).await
    }

    async fn waiting(&self) -> usize {
        let all = self.1.writer.list_proposals("proj-1").await.expect("list");
        all.iter().filter(|p| p.status == "pending").count()
    }
}

fn refusal(answer: Answer) -> String {
    let err = answer.expect_err("must be refused");
    assert_eq!(err.code(), "INVALID_PARAMS");
    err.to_string()
}

#[tokio::test]
async fn an_undo_that_changes_nothing_is_refused_and_says_what_to_pick() {
    let (_dir, reg, ctx) = setup_runtime("empty-undo").await;
    let undo = Undo(&reg, &ctx);
    undo.save(0, 1).await;
    undo.save(1, 2).await;
    let why = refusal(undo.to_version("same", 2, 2).await);
    assert!(why.contains("the version before it"), "{why}");
    assert_eq!(undo.waiting().await, 0);

    undo.to_version("back", 1, 2).await.expect("a real undo");
    undo.commit("back").await;
    // Version 3 is a copy of version 1, so either number changes nothing now.
    refusal(undo.to_version("copy", 1, 3).await);
    // Asking again for one that was already approved still finds it.
    let again = undo.to_version("back", 1, 2).await.expect("same request");
    assert_eq!(again["status"], "committed");
}

#[tokio::test]
async fn a_checkpoint_of_the_current_game_can_be_saved_but_not_gone_back_to() {
    let (_dir, reg, ctx) = setup_runtime("empty-rewind").await;
    let undo = Undo(&reg, &ctx);
    let pin = json!({ "request_id": "pin", "expected_revision": 0, "rev": 0, "label": "Start" });
    let pinned = undo.call("checkpoint_pin_propose", pin).await;
    let pinned = pinned.expect("the current version can be a checkpoint");
    undo.commit(pinned["id"].as_str().expect("id")).await;

    let list = undo.call("checkpoint_list", json!({})).await.expect("list");
    let checkpoint = list["items"][0]["id"].clone();
    let rewind = |id: &str, expected: i64| json!({ "request_id": id, "expected_revision": expected, "checkpoint_id": checkpoint });
    refusal(
        undo.call("checkpoint_rewind_propose", rewind("now", 0))
            .await,
    );
    undo.save(0, 1).await;
    undo.call("checkpoint_rewind_propose", rewind("later", 1))
        .await
        .expect("a real rewind");
}
