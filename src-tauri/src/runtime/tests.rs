use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};

use crate::persistence::blobs::BlobStore;
use crate::persistence::store::ProjectStore;
use crate::runtime::events::{EventBus, StudioEventKind};
use crate::runtime::registry::{
    register_core_commands, CallerKind, CommandContext, CommandMeta, CommandRegistry, RiskLevel,
    RuntimeError,
};
use crate::runtime::writer::{ProjectWriter, ProposalDraft, WriteGate};

pub(super) struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "cartridge-runtime-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn setup_runtime_with_clock(
    label: &str,
    now: Arc<AtomicI64>,
) -> (TempDir, Arc<CommandRegistry>, CommandContext) {
    let dir = TempDir::new(label);
    let store = ProjectStore::open_unchecked(&dir.0).expect("open store");
    let events = EventBus::default();
    let writer = ProjectWriter::spawn_with_clock(
        store,
        events.clone(),
        Arc::new(move || now.load(Ordering::SeqCst)),
    )
    .expect("spawn writer");
    writer
        .create_project("proj-1", "Test ROM", b"base-rom-bytes!!")
        .await
        .expect("create project");
    let mut registry = CommandRegistry::new();
    register_core_commands(&mut registry).expect("register core commands");
    let ctx = CommandContext {
        caller: CallerKind::Ui,
        active_capabilities: BTreeSet::new(),
        writer,
        events,
    };
    (dir, Arc::new(registry), ctx)
}

pub(super) async fn setup_runtime(label: &str) -> (TempDir, Arc<CommandRegistry>, CommandContext) {
    setup_runtime_with_clock(label, Arc::new(AtomicI64::new(100))).await
}

#[tokio::test]
async fn registry_rejects_duplicates_sorts_deterministically_and_gates_capabilities() {
    let (_dir, _core, mut ctx) = setup_runtime("registry-gate").await;
    let mut reg = CommandRegistry::new();

    let meta_b = CommandMeta {
        name: "zeta_cmd".into(),
        description: "Zeta command".into(),
        risk: RiskLevel::ReadOnly,
        required_capabilities: vec![],
        input_schema: json!({"type": "object"}),
    };
    let meta_a = CommandMeta {
        name: "alpha_cmd".into(),
        description: "Alpha command".into(),
        risk: RiskLevel::Control,
        required_capabilities: vec!["playtest".into()],
        input_schema: json!({"type": "object"}),
    };

    reg.register(
        meta_b.clone(),
        Arc::new(|_params, _ctx| Box::pin(async { Ok(json!({"ok": "z"})) })),
    )
    .expect("register zeta");
    reg.register(
        meta_a.clone(),
        Arc::new(|_params, _ctx| Box::pin(async { Ok(json!({"ok": "a"})) })),
    )
    .expect("register alpha");

    let dup = reg.register(
        meta_b,
        Arc::new(|_params, _ctx| Box::pin(async { Ok(json!({})) })),
    );
    assert!(dup.is_err(), "duplicate registration must fail");

    let empty_caps = BTreeSet::new();
    let visible_without_cap: Vec<String> = reg
        .list_commands(&empty_caps)
        .into_iter()
        .map(|m| m.name)
        .collect();
    assert_eq!(visible_without_cap, vec!["zeta_cmd"]);

    let denied = reg
        .dispatch("alpha_cmd", json!({}), &ctx)
        .await
        .expect_err("unauthorized dispatch must fail");
    assert_eq!(
        denied,
        RuntimeError::CapabilityDenied {
            command: "alpha_cmd".into(),
            missing: "playtest".into(),
        }
    );
    assert_eq!(denied.code(), "CAPABILITY_DENIED");

    ctx.active_capabilities.insert("playtest".into());
    let visible_with_cap: Vec<String> = reg
        .list_commands(&ctx.active_capabilities)
        .into_iter()
        .map(|m| m.name)
        .collect();
    assert_eq!(visible_with_cap, vec!["alpha_cmd", "zeta_cmd"]);

    let out = reg
        .dispatch("alpha_cmd", json!({}), &ctx)
        .await
        .expect("authorized dispatch succeeds");
    assert_eq!(out, json!({"ok": "a"}));
}

#[tokio::test]
async fn commit_materializes_staged_patches_and_rejects_untrusted_inputs() {
    let clock = Arc::new(AtomicI64::new(100));
    let (dir, reg, ctx) = setup_runtime_with_clock("materialize", Arc::clone(&clock)).await;

    // External callers cannot supply expires_at on proposal staging.
    let bad_exp = reg
        .dispatch(
            "changes_propose",
            json!({
                "id": "prop-bad-exp",
                "project_id": "proj-1",
                "request_id": "req-bad-exp",
                "expected_revision": 0,
                "what_changes": "Something in the test game changes",
                "patches": [{"name": "Test part", "offset": 4, "bytes": [0x41]}],
                "expires_at": i64::MAX
            }),
            &ctx,
        )
        .await
        .expect_err("caller-supplied expires_at must be rejected");
    assert_eq!(bad_exp.code(), "INVALID_PARAMS");

    let staged = reg
        .dispatch(
            "changes_propose",
            json!({
                "id": "prop-patch",
                "project_id": "proj-1",
                "request_id": "req-patch",
                "expected_revision": 0,
                "what_changes": "Something in the test game changes",
                "patches": [{"name": "Test part", "offset": 4, "bytes": [0x41, 0x42]}]
            }),
            &ctx,
        )
        .await
        .expect("propose patch");
    assert_eq!(
        staged.get("expires_at").and_then(Value::as_i64),
        Some(100 + crate::runtime::writer::DEFAULT_PROPOSAL_TTL_SECS)
    );

    // MCP agents can stage proposals but cannot commit mutations without local UI approval.
    let mut agent_ctx = ctx.clone();
    agent_ctx.caller = CallerKind::McpAgent {
        client_id: "agy-1".into(),
    };
    let agent_commit = reg
        .dispatch(
            "changes_commit",
            json!({"project_id": "proj-1", "proposal_id": "prop-patch"}),
            &agent_ctx,
        )
        .await
        .expect_err("MCP agent commit must require local approval");
    assert_eq!(agent_commit.code(), "LOCAL_APPROVAL_REQUIRED");
    let agent_reject = reg
        .dispatch(
            "changes_reject",
            json!({"project_id": "proj-1", "proposal_id": "prop-patch", "reason": "nope"}),
            &agent_ctx,
        )
        .await
        .expect_err("MCP agent reject must require local approval");
    assert_eq!(agent_reject.code(), "LOCAL_APPROVAL_REQUIRED");

    // External callers cannot supply raw ROM bytes or forge the expiry clock.
    let bad_rom = reg
        .dispatch(
            "changes_commit",
            json!({"project_id": "proj-1", "proposal_id": "prop-patch", "rom_bytes": []}),
            &ctx,
        )
        .await
        .expect_err("rom_bytes must be rejected");
    assert_eq!(bad_rom.code(), "INVALID_PARAMS");

    let bad_clock = reg
        .dispatch(
            "changes_commit",
            json!({"project_id": "proj-1", "proposal_id": "prop-patch", "now": 0}),
            &ctx,
        )
        .await
        .expect_err("now must be rejected");
    assert_eq!(bad_clock.code(), "INVALID_PARAMS");

    // Someone who comes back to it the same day can still approve it.
    clock.store(100 + 23 * 60 * 60, Ordering::SeqCst);
    let rev = reg
        .dispatch(
            "changes_commit",
            json!({"project_id": "proj-1", "proposal_id": "prop-patch"}),
            &ctx,
        )
        .await
        .expect("commit materialized patch");
    clock.store(100, Ordering::SeqCst);
    let sha = rev
        .get("blob_sha256")
        .and_then(Value::as_str)
        .expect("blob sha");
    let blobs = BlobStore::open(&dir.0).expect("open blobs");
    let committed_rom = blobs.read_verified(sha).expect("read committed blob");
    assert_eq!(committed_rom, b"baseABom-bytes!!");

    // Expired proposal cannot be committed once runtime clock advances past TTL.
    reg.dispatch(
        "changes_propose",
        json!({
            "id": "prop-exp",
            "project_id": "proj-1",
            "request_id": "req-exp",
            "expected_revision": 1,
            "what_changes": "Something in the test game changes",
            "patches": [{"name": "Test part", "offset": 0, "bytes": [0x5A]}]
        }),
        &ctx,
    )
    .await
    .expect("propose expiring");
    clock.store(
        100 + crate::runtime::writer::DEFAULT_PROPOSAL_TTL_SECS,
        Ordering::SeqCst,
    );
    let mut rx = ctx.events.subscribe();
    let expired = reg
        .dispatch(
            "changes_commit",
            json!({"project_id": "proj-1", "proposal_id": "prop-exp"}),
            &ctx,
        )
        .await
        .expect_err("expired proposal must fail");
    assert_eq!(expired.code(), "PROPOSAL_EXPIRED");
    assert!(rx.try_recv().is_err(), "expired commit emits zero events");

    // One stored before suggestions were checked still can't be saved.
    ctx.writer
        .propose(ProposalDraft {
            id: "prop-oob".into(),
            project_id: "proj-1".into(),
            request_id: "req-oob".into(),
            expected_revision: 1,
            patch_json: r#"{"kind":"byte_patches","patches":[{"offset":9999,"bytes":[255]}]}"#
                .into(),
            replaces: None,
        })
        .await
        .expect("propose oob");
    let mut rx = ctx.events.subscribe();
    let oob = reg
        .dispatch(
            "changes_commit",
            json!({"project_id": "proj-1", "proposal_id": "prop-oob"}),
            &ctx,
        )
        .await
        .expect_err("oob patch must fail closed");
    assert_eq!(oob.code(), "INVALID_PARAMS");
    assert_eq!(
        ctx.writer
            .get_project("proj-1")
            .await
            .expect("project")
            .head_rev,
        1
    );
    assert!(
        rx.try_recv().is_err(),
        "failed oob commit emits zero events"
    );
}

#[tokio::test]
async fn a_suggested_change_outside_the_game_is_refused() {
    let (_dir, reg, ctx) = setup_runtime("outside-the-game").await;
    let suggest = |id: &str, rev: i64, mut patches: Value| {
        for patch in patches.as_array_mut().expect("patches") {
            patch["name"] = json!("Test part");
        }
        let params = json!({
            "id": id, "project_id": "proj-1", "request_id": id, "expected_revision": rev,
            "what_changes": "Something in the test game changes", "patches": patches
        });
        reg.dispatch("changes_propose", params, &ctx)
    };
    let mut rx = ctx.events.subscribe();
    // The game is 16 bytes long.
    for (id, patches, place) in [
        (
            "past",
            json!([{"offset": 9999, "bytes": [1]}]),
            "0x0000270F",
        ),
        ("end", json!([{"offset": 16, "bytes": [1]}]), "0x00000010"),
        (
            "over",
            json!([{"offset": 0, "bytes": [1]}, {"offset": 15, "bytes": [1, 2]}]),
            "0x0000000F",
        ),
        (
            "huge",
            json!([{"offset": u64::MAX, "bytes": [1]}]),
            "0xFFFFFFFFFFFFFFFF",
        ),
    ] {
        let err = suggest(id, 0, patches).await.expect_err(id);
        assert_eq!(err.code(), "INVALID_PARAMS", "{id}");
        assert_eq!(
            err.to_string(),
            format!("The change at {place} goes past the end of the game, which is 16 bytes long")
        );
    }
    let ahead = suggest("ahead", 7, json!([{"offset": 0, "bytes": [1]}])).await;
    let ahead = ahead.expect_err("no version 7");
    assert_eq!(ahead.code(), "REVISION_CONFLICT");
    let stored = ctx.writer.list_proposals("proj-1").await.expect("list");
    assert!(stored.is_empty());
    assert!(rx.try_recv().is_err(), "a refused suggestion emits nothing");

    let last = suggest("last", 0, json!([{"offset": 14, "bytes": [1, 2]}])).await;
    assert_eq!(last.expect("the last two bytes")["status"], "pending");
}

#[tokio::test]
async fn concurrent_commits_serialize_with_single_winner_and_zero_spurious_events() {
    let (_dir, reg, ctx) = setup_runtime("concurrent-cas").await;

    for (id, req, byte) in [("prop-a", "req-a", 0x31u8), ("prop-b", "req-b", 0x32u8)] {
        reg.dispatch(
            "changes_propose",
            json!({
                "id": id,
                "project_id": "proj-1",
                "request_id": req,
                "expected_revision": 0,
                "what_changes": "Something in the test game changes",
                "patches": [{"name": "Test part", "offset": 0, "bytes": [byte]}]
            }),
            &ctx,
        )
        .await
        .expect("propose succeeds");
    }

    let mut rx = ctx.events.subscribe();

    let reg_a = Arc::clone(&reg);
    let ctx_a = ctx.clone();
    let task_a = tokio::spawn(async move {
        reg_a
            .dispatch(
                "changes_commit",
                json!({"project_id": "proj-1", "proposal_id": "prop-a"}),
                &ctx_a,
            )
            .await
    });

    let reg_b = Arc::clone(&reg);
    let ctx_b = ctx.clone();
    let task_b = tokio::spawn(async move {
        reg_b
            .dispatch(
                "changes_commit",
                json!({"project_id": "proj-1", "proposal_id": "prop-b"}),
                &ctx_b,
            )
            .await
    });

    let (res_a, res_b) = tokio::join!(task_a, task_b);
    let res_a = res_a.expect("join a");
    let res_b = res_b.expect("join b");

    let (winner, loser) = match (res_a, res_b) {
        (Ok(w), Err(l)) | (Err(l), Ok(w)) => (w, l),
        other => panic!("expected exactly one winner and one conflict, got {other:?}"),
    };

    assert_eq!(winner.get("rev").and_then(Value::as_i64), Some(1));
    assert_eq!(loser.code(), "REVISION_CONFLICT");

    let event = rx.try_recv().expect("winner emits one revision.committed");
    assert_eq!(event.kind, StudioEventKind::RevisionCommitted);
    assert_eq!(event.project_id, "proj-1");
    assert!(
        rx.try_recv().is_err(),
        "failed CAS commit must emit zero spurious events"
    );
}

#[tokio::test]
async fn ordered_studio_event_stream_emits_monotonic_seqs_and_exact_kinds() {
    let (dir, reg, ctx) = setup_runtime("ordered-events").await;
    let mut rx = ctx.events.subscribe();

    reg.dispatch(
        "agent_focus",
        json!({
            "project_id": "proj-1",
            "entity_type": "trainer",
            "entity_id": "0x001",
            "summary": "Inspecting Rival"
        }),
        &ctx,
    )
    .await
    .expect("agent_focus");

    reg.dispatch(
        "changes_propose",
        json!({
            "id": "prop-1",
            "project_id": "proj-1",
            "request_id": "req-1",
            "expected_revision": 0,
            "what_changes": "Something in the test game changes",
            "patches": [{"name": "Test part", "offset": 0, "bytes": [0x01]}]
        }),
        &ctx,
    )
    .await
    .expect("changes_propose 1");

    reg.dispatch(
        "changes_commit",
        json!({"project_id": "proj-1", "proposal_id": "prop-1"}),
        &ctx,
    )
    .await
    .expect("changes_commit");

    reg.dispatch(
        "changes_propose",
        json!({
            "id": "prop-2",
            "project_id": "proj-1",
            "request_id": "req-2",
            "expected_revision": 1,
            "what_changes": "Something in the test game changes",
            "patches": [{"name": "Test part", "offset": 1, "bytes": [0x02]}]
        }),
        &ctx,
    )
    .await
    .expect("changes_propose 2");

    reg.dispatch(
        "changes_reject",
        json!({
            "project_id": "proj-1",
            "proposal_id": "prop-2",
            "reason": "too strong"
        }),
        &ctx,
    )
    .await
    .expect("changes_reject");

    // Idempotent retry after rejection returns the existing proposal and emits zero events.
    let retry = reg
        .dispatch(
            "changes_propose",
            json!({
                "id": "prop-2-retry",
                "project_id": "proj-1",
                "request_id": "req-2",
                "expected_revision": 1,
                "what_changes": "Something in the test game changes",
                "patches": [{"name": "Test part", "offset": 1, "bytes": [0x02]}]
            }),
            &ctx,
        )
        .await
        .expect("idempotent retry");
    assert_eq!(retry.get("id").and_then(Value::as_str), Some("prop-2"));
    assert_eq!(
        retry.get("status").and_then(Value::as_str),
        Some("rejected")
    );

    let staged_revert = reg
        .dispatch(
            "changes_revert_propose",
            json!({
                "id": "prop-revert",
                "project_id": "proj-1",
                "request_id": "req-revert",
                "target_revision": 0,
                "expected_revision": 1
            }),
            &ctx,
        )
        .await
        .expect("changes_revert_propose");
    assert_eq!(
        staged_revert.get("status").and_then(Value::as_str),
        Some("pending")
    );
    assert_eq!(
        ctx.writer
            .get_project("proj-1")
            .await
            .expect("project")
            .head_rev,
        1,
        "staging a revert proposal must not advance head_rev before commit"
    );

    let revert_rev = reg
        .dispatch(
            "changes_commit",
            json!({"project_id": "proj-1", "proposal_id": "prop-revert"}),
            &ctx,
        )
        .await
        .expect("commit revert proposal");
    assert_eq!(revert_rev.get("rev").and_then(Value::as_i64), Some(2));
    let reverted_sha = revert_rev
        .get("blob_sha256")
        .and_then(Value::as_str)
        .expect("reverted blob sha");
    let blobs = BlobStore::open(&dir.0).expect("open blobs");
    assert_eq!(
        blobs.read_verified(reverted_sha).expect("read reverted"),
        b"base-rom-bytes!!"
    );

    let expected_kinds = [
        ("agent.focus", StudioEventKind::AgentFocus),
        ("proposal.created", StudioEventKind::ProposalCreated),
        ("revision.committed", StudioEventKind::RevisionCommitted),
        ("proposal.created", StudioEventKind::ProposalCreated),
        ("proposal.rejected", StudioEventKind::ProposalRejected),
        ("proposal.created", StudioEventKind::ProposalCreated),
        ("revision.committed", StudioEventKind::RevisionCommitted),
    ];

    for (idx, (wire_kind, kind)) in expected_kinds.iter().enumerate() {
        let ev = rx.try_recv().expect("expected studio event");
        assert_eq!(ev.seq, (idx as u64) + 1);
        assert_eq!(ev.kind, *kind);
        assert_eq!(
            serde_json::to_value(&ev.kind).expect("serialize kind"),
            json!(wire_kind)
        );
    }
    assert!(rx.try_recv().is_err(), "no extra events expected");
}

fn focus_on(extra: Value) -> Value {
    let mut params = json!({
        "project_id": "proj-1",
        "entity_type": "halls",
        "entity_id": "7",
        "summary": "A free spot by the door"
    });
    for (name, value) in extra.as_object().into_iter().flatten() {
        params[name] = value.clone();
    }
    params
}

#[tokio::test]
async fn agent_focus_carries_a_square() {
    let (_dir, reg, ctx) = setup_runtime("focus-square").await;
    let mut rx = ctx.events.subscribe();
    let params = focus_on(json!({"x": 0, "y": 11}));
    reg.dispatch("agent_focus", params, &ctx)
        .await
        .expect("agent_focus");
    let event = rx.try_recv().expect("agent.focus");
    assert_eq!(
        event.payload,
        json!({
            "entity_type": "halls",
            "entity_id": "7",
            "summary": "A free spot by the door",
            "x": 0,
            "y": 11
        })
    );
}

#[tokio::test]
async fn a_stopped_chat_cannot_move_the_screen() {
    let (_dir, reg, mut ctx) = setup_runtime("focus-stopped").await;
    let mut rx = ctx.events.subscribe();
    let gate = WriteGate::default();
    ctx.writer = ctx.writer.gated(&gate);
    let focus = || reg.dispatch("agent_focus", focus_on(json!({})), &ctx);
    focus().await.expect("agent_focus");
    rx.try_recv().expect("the chat can still show a record");

    gate.close();
    focus().await.expect_err("stopped");
    assert!(rx.try_recv().is_err(), "nothing moves after Stop");
}

#[tokio::test]
async fn agent_focus_refuses_half_a_square() {
    let (_dir, reg, ctx) = setup_runtime("focus-half").await;
    let mut rx = ctx.events.subscribe();
    let together = "x and y must be given together";
    for (half, reason) in [
        (json!({"x": 3}), together),
        (json!({"y": 3}), together),
        (json!({"x": 3, "y": null}), together),
        (json!({"x": 3, "y": -1}), "invalid value"),
        (json!({"x": 3, "y": 1.5}), "invalid type"),
    ] {
        let err = reg.dispatch("agent_focus", focus_on(half), &ctx).await;
        let err = err.expect_err(reason);
        assert_eq!(err.code(), "INVALID_PARAMS");
        assert!(err.to_string().contains(reason), "{err}");
    }
    assert!(rx.try_recv().is_err(), "a refused call points at nothing");
}

#[tokio::test]
async fn agent_focus_without_a_square_is_unchanged() {
    let (_dir, reg, ctx) = setup_runtime("focus-plain").await;
    let mut rx = ctx.events.subscribe();
    reg.dispatch("agent_focus", focus_on(json!({})), &ctx)
        .await
        .expect("agent_focus");
    let event = rx.try_recv().expect("agent.focus");
    assert_eq!(
        event.payload,
        json!({
            "entity_type": "halls",
            "entity_id": "7",
            "summary": "A free spot by the door"
        })
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_event_publishers_deliver_strictly_monotonic_sequences() {
    let bus = EventBus::new(512);
    let mut rx = bus.subscribe();
    let mut handles = Vec::new();
    for worker in 0..8u64 {
        let bus = bus.clone();
        handles.push(tokio::spawn(async move {
            for idx in 0..50u64 {
                bus.publish(
                    "proj-1",
                    StudioEventKind::AgentFocus,
                    json!({"worker": worker, "idx": idx}),
                );
            }
        }));
    }
    for handle in handles {
        handle.await.expect("publisher joined");
    }
    for expected in 1..=400u64 {
        let ev = rx.try_recv().expect("expected concurrent event");
        assert_eq!(
            ev.seq, expected,
            "subscriber must observe strictly monotonic sequence order"
        );
    }
    assert!(rx.try_recv().is_err(), "exact event count expected");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_mutations_publish_events_in_exact_commit_order() {
    let (_dir, reg, ctx) = setup_runtime("concurrent-mutation-order").await;
    let mut rx = ctx.events.subscribe();

    // Pipeline 20 propose->reject pairs concurrently; every created must precede its rejected.
    let mut handles = Vec::new();
    for i in 0..20usize {
        let reg = Arc::clone(&reg);
        let ctx = ctx.clone();
        handles.push(tokio::spawn(async move {
            let id = format!("prop-{i}");
            let req = format!("req-{i}");
            reg.dispatch(
                "changes_propose",
                json!({
                    "id": id,
                    "project_id": "proj-1",
                    "request_id": req,
                    "expected_revision": 0,
                    "what_changes": "Something in the test game changes",
                    "patches": [{"name": "Test part", "offset": 0, "bytes": [i as u8]}]
                }),
                &ctx,
            )
            .await
            .expect("propose");
            reg.dispatch(
                "changes_reject",
                json!({
                    "project_id": "proj-1",
                    "proposal_id": format!("prop-{i}"),
                    "reason": "order-check"
                }),
                &ctx,
            )
            .await
            .expect("reject");
        }));
    }
    for h in handles {
        h.await.expect("join");
    }

    let mut created_seq = std::collections::BTreeMap::new();
    let mut rejected_seq = std::collections::BTreeMap::new();
    for expected_seq in 1..=40u64 {
        let ev = rx.try_recv().expect("expected mutation event");
        assert_eq!(ev.seq, expected_seq);
        let id = ev
            .payload
            .get("id")
            .and_then(Value::as_str)
            .expect("proposal id")
            .to_owned();
        match ev.kind {
            StudioEventKind::ProposalCreated => {
                created_seq.insert(id, ev.seq);
            }
            StudioEventKind::ProposalRejected => {
                let c_seq = created_seq
                    .get(&id)
                    .copied()
                    .expect("proposal.created must precede proposal.rejected");
                assert!(c_seq < ev.seq);
                rejected_seq.insert(id, ev.seq);
            }
            other => panic!("unexpected event kind: {other:?}"),
        }
    }
    assert_eq!(created_seq.len(), 20);
    assert_eq!(rejected_seq.len(), 20);
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn open_closed_downstream_command_registers_and_dispatches_without_core_changes() {
    let (_dir, _core, mut ctx) = setup_runtime("open-closed").await;
    let mut reg = CommandRegistry::new();
    register_core_commands(&mut reg).expect("register core");

    reg.register(
        CommandMeta {
            name: "entity_get".into(),
            description: "Read a typed entity by id".into(),
            risk: RiskLevel::ReadOnly,
            required_capabilities: vec!["entity_read".into()],
            input_schema: json!({
                "type": "object",
                "required": ["entity_id"]
            }),
        },
        Arc::new(|params, _ctx| {
            Box::pin(async move {
                let id = params
                    .get("entity_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| RuntimeError::InvalidParams("missing entity_id".into()))?;
                Ok(json!({ "entity_id": id, "layer": 2 }))
            })
        }),
    )
    .expect("register downstream command");

    assert!(
        !reg.list_commands(&ctx.active_capabilities)
            .iter()
            .any(|m| m.name == "entity_get"),
        "downstream command must stay hidden until capability is enabled"
    );

    ctx.active_capabilities.insert("entity_read".into());
    assert!(
        reg.list_commands(&ctx.active_capabilities)
            .iter()
            .any(|m| m.name == "entity_get"),
        "downstream command becomes visible once capability is enabled"
    );

    let out = reg
        .dispatch("entity_get", json!({"entity_id": "trainer:001"}), &ctx)
        .await
        .expect("downstream dispatch succeeds");
    assert_eq!(out, json!({"entity_id": "trainer:001", "layer": 2}));
}

#[tokio::test]
async fn error_codes_writer_reads_and_event_kind_round_trip() {
    use crate::persistence::store::PersistenceError;
    use crate::runtime::bridge::RuntimeState;

    let (_dir, reg, ctx) = setup_runtime("codes-reads").await;

    let unknown = reg
        .dispatch("does_not_exist", json!({}), &ctx)
        .await
        .expect_err("unknown command");
    assert_eq!(unknown.code(), "UNKNOWN_COMMAND");
    assert_eq!(unknown.to_payload().code, "UNKNOWN_COMMAND");

    let bad = reg
        .dispatch("agent_focus", json!({"project_id": " "}), &ctx)
        .await
        .expect_err("invalid params");
    assert_eq!(bad.code(), "INVALID_PARAMS");

    assert_eq!(
        RuntimeError::Persistence(PersistenceError::ProposalExpired).code(),
        "PROPOSAL_EXPIRED"
    );
    assert_eq!(
        RuntimeError::Persistence(PersistenceError::ProposalAlreadyConsumed {
            status: "committed".into()
        })
        .code(),
        "PROPOSAL_CONSUMED"
    );
    assert_eq!(
        RuntimeError::Persistence(PersistenceError::NotFound).code(),
        "NOT_FOUND"
    );

    let proj = ctx.writer.get_project("proj-1").await.expect("get_project");
    assert_eq!(proj.head_rev, 0);
    let revs = ctx
        .writer
        .list_revisions("proj-1")
        .await
        .expect("list_revisions");
    assert_eq!(revs.len(), 1);
    let evts = ctx
        .writer
        .list_events_after("proj-1", 0)
        .await
        .expect("list_events_after");
    assert_eq!(evts.len(), 1);

    let state = RuntimeState::new(Arc::clone(&reg), ctx.writer.clone(), ctx.events.clone());
    let mut caps = BTreeSet::new();
    caps.insert("entity_read".into());
    state.set_capabilities(caps.clone()).expect("set caps");
    assert_eq!(state.capabilities().expect("get caps"), caps);

    let custom = StudioEventKind::Custom("emu.paused".into());
    let raw = serde_json::to_string(&custom).expect("serialize custom");
    assert_eq!(raw, "\"emu.paused\"");
    assert_eq!(
        serde_json::from_str::<StudioEventKind>(&raw).expect("deserialize custom"),
        custom
    );
    let opened = serde_json::from_str::<StudioEventKind>("\"project.opened\"").expect("opened");
    assert_eq!(opened, StudioEventKind::ProjectOpened);

    // Every core command must advertise property definitions and reject unknown fields.
    let cmds = reg.list_commands(&BTreeSet::new());
    assert_eq!(cmds.len(), 15);
    for cmd in &cmds {
        assert_eq!(
            cmd.input_schema
                .get("additionalProperties")
                .and_then(Value::as_bool),
            Some(false),
            "command {} must advertise additionalProperties: false",
            cmd.name
        );
        let props = cmd
            .input_schema
            .get("properties")
            .and_then(Value::as_object)
            .expect("properties object");
        let reqs = cmd
            .input_schema
            .get("required")
            .and_then(Value::as_array)
            .expect("required array");
        for req in reqs {
            let key = req.as_str().expect("required field name");
            assert!(
                props.contains_key(key),
                "command {} missing property schema for '{key}'",
                cmd.name
            );
        }
    }
    let propose_schema = &cmds
        .iter()
        .find(|c| c.name == "changes_propose")
        .expect("changes_propose")
        .input_schema;
    assert!(propose_schema
        .pointer("/properties/patches/items/properties/offset")
        .is_some());
    assert!(propose_schema
        .pointer("/properties/patches/items/properties/bytes")
        .is_some());
}

#[tokio::test]
async fn checkpoint_commands_pin_list_rewind_and_fail_closed() {
    let clock = Arc::new(AtomicI64::new(500));
    let (dir, reg, ctx) = setup_runtime_with_clock("checkpoints", Arc::clone(&clock)).await;
    ctx.writer
        .create_project("proj-2", "Other ROM", b"other-rom-bytes!")
        .await
        .expect("create second project");

    // Stage and commit rev 1 so we have rev 0 and rev 1.
    reg.dispatch(
        "changes_propose",
        json!({
            "id": "prop-chk-1",
            "project_id": "proj-1",
            "request_id": "req-chk-1",
            "expected_revision": 0,
            "what_changes": "Something in the test game changes",
            "patches": [{"name": "Test part", "offset": 0, "bytes": [0x58, 0x59]}]
        }),
        &ctx,
    )
    .await
    .expect("propose");
    reg.dispatch(
        "changes_commit",
        json!({"project_id": "proj-1", "proposal_id": "prop-chk-1"}),
        &ctx,
    )
    .await
    .expect("commit rev 1");

    // Empty/whitespace and over-256-char labels fail with INVALID_PARAMS.
    let blank = reg
        .dispatch(
            "checkpoint_pin",
            json!({"project_id": "proj-1", "rev": 0, "label": "   "}),
            &ctx,
        )
        .await
        .expect_err("whitespace label must fail");
    assert_eq!(blank.code(), "INVALID_PARAMS");
    let too_long = reg
        .dispatch(
            "checkpoint_pin",
            json!({"project_id": "proj-1", "rev": 0, "label": "a".repeat(257)}),
            &ctx,
        )
        .await
        .expect_err("over-length label must fail");
    assert_eq!(too_long.code(), "INVALID_PARAMS");

    // Unknown revision fails with NOT_FOUND.
    let bad_rev = reg
        .dispatch(
            "checkpoint_pin",
            json!({"project_id": "proj-1", "rev": 99, "label": "Nope"}),
            &ctx,
        )
        .await
        .expect_err("unknown rev must fail");
    assert_eq!(bad_rev.code(), "NOT_FOUND");

    // Pin rev 0 and verify checkpoint.pinned event.
    let mut rx = ctx.events.subscribe();
    let pinned = reg
        .dispatch(
            "checkpoint_pin",
            json!({"project_id": "proj-1", "rev": 0, "label": "Before Gym Edits"}),
            &ctx,
        )
        .await
        .expect("pin rev 0");
    let chk_id = pinned
        .get("id")
        .and_then(Value::as_str)
        .expect("checkpoint id")
        .to_owned();
    assert_eq!(
        pinned.get("label").and_then(Value::as_str),
        Some("Before Gym Edits")
    );
    assert_eq!(pinned.get("kind").and_then(Value::as_str), Some("manual"));
    assert_eq!(pinned.get("created_at").and_then(Value::as_i64), Some(500));

    let ev = rx.try_recv().expect("checkpoint.pinned event");
    assert_eq!(ev.kind, StudioEventKind::CheckpointPinned);
    assert_eq!(ev.project_id, "proj-1");
    assert_eq!(
        ev.payload.get("id").and_then(Value::as_str),
        Some(chk_id.as_str())
    );

    // MCP agents may list checkpoints (ReadOnly) but never pin or rewind (CommitMutation).
    let mut mcp_ctx = ctx.clone();
    mcp_ctx.caller = CallerKind::McpAgent {
        client_id: "agent-chk".into(),
    };
    let listed = reg
        .dispatch(
            "checkpoint_list",
            json!({"project_id": "proj-1", "offset": 0, "limit": 10}),
            &mcp_ctx,
        )
        .await
        .expect("MCP agent can list checkpoints");
    assert_eq!(listed["project_id"], "proj-1");
    assert_eq!(listed["total"], 1);
    assert_eq!(listed["offset"], 0);
    assert_eq!(listed["limit"], 10);
    assert_eq!(listed["truncated"], false);
    assert!(listed["next_offset"].is_null());
    assert_eq!(listed["items"].as_array().map(Vec::len), Some(1));

    let bad_limit = reg
        .dispatch(
            "checkpoint_list",
            json!({"project_id": "proj-1", "limit": 201}),
            &mcp_ctx,
        )
        .await
        .expect_err("limit > 200 must fail");
    assert_eq!(bad_limit.code(), "INVALID_PARAMS");

    let mcp_pin = reg
        .dispatch(
            "checkpoint_pin",
            json!({"project_id": "proj-1", "rev": 1, "label": "Agent Pin"}),
            &mcp_ctx,
        )
        .await
        .expect_err("MCP pin must fail");
    assert_eq!(mcp_pin.code(), "LOCAL_APPROVAL_REQUIRED");

    let mcp_rewind = reg
        .dispatch(
            "checkpoint_rewind",
            json!({"project_id": "proj-1", "checkpoint_id": chk_id}),
            &mcp_ctx,
        )
        .await
        .expect_err("MCP rewind must fail");
    assert_eq!(mcp_rewind.code(), "LOCAL_APPROVAL_REQUIRED");

    // Cross-project and unknown checkpoint rewind fail closed with NOT_FOUND.
    let cross = reg
        .dispatch(
            "checkpoint_rewind",
            json!({"project_id": "proj-2", "checkpoint_id": chk_id}),
            &ctx,
        )
        .await
        .expect_err("cross-project rewind must fail");
    assert_eq!(cross.code(), "NOT_FOUND");
    let missing = reg
        .dispatch(
            "checkpoint_rewind",
            json!({"project_id": "proj-1", "checkpoint_id": "chk-missing"}),
            &ctx,
        )
        .await
        .expect_err("missing checkpoint must fail");
    assert_eq!(missing.code(), "NOT_FOUND");

    // UI rewind creates rev 2 reusing rev 0's blob (zero blob duplication) and emits revision.committed.
    let blobs_dir = dir.0.join("blobs").join("sha256");
    let blobs_before = std::fs::read_dir(&blobs_dir).expect("blobs").count();
    clock.store(600, Ordering::SeqCst);
    let rewound = reg
        .dispatch(
            "checkpoint_rewind",
            json!({"project_id": "proj-1", "checkpoint_id": chk_id}),
            &ctx,
        )
        .await
        .expect("rewind to checkpoint");
    assert_eq!(rewound.get("rev").and_then(Value::as_i64), Some(2));
    assert_eq!(
        rewound.get("summary").and_then(Value::as_str),
        Some("Rewind to checkpoint: Before Gym Edits")
    );
    assert_eq!(
        std::fs::read_dir(&blobs_dir).expect("blobs").count(),
        blobs_before
    );
    let rev_ev = rx.try_recv().expect("revision.committed event");
    assert_eq!(rev_ev.kind, StudioEventKind::RevisionCommitted);
    assert_eq!(rev_ev.payload.get("rev").and_then(Value::as_i64), Some(2));
}

#[tokio::test]
async fn writer_lifecycle_fails_closed_on_invalid_rom_and_emits_zero_events_on_failure() {
    use crate::adapters::gba_platform::GbaPlatformAdapter;
    use crate::homebrew_fixture::{build_homebrew_rom, EXPECTED_SHA256};
    use crate::runtime::entities::AdapterCatalog;
    use crate::sdk::PlatformAdapter;

    let clock = Arc::new(AtomicI64::new(100));
    let (dir, _reg, ctx) = setup_runtime_with_clock("writer-lifecycle", Arc::clone(&clock)).await;
    let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
    let catalog = AdapterCatalog::default();
    let mut rx = ctx.events.subscribe();

    // A non-GBA blob already in blobs/sha256/ must fail GBA probe before committing any DB row.
    let non_gba_sha = ctx
        .writer
        .get_project("proj-1")
        .await
        .expect("proj-1")
        .base_blob_sha256;
    let bad_err = ctx
        .writer
        .create_project_from_base(
            "bad-gba",
            "Invalid ROM",
            &non_gba_sha,
            Arc::clone(&platform),
            catalog.clone(),
        )
        .await
        .expect_err("non-GBA blob must not create project");
    assert_eq!(bad_err.code(), "INVALID_PARAMS");
    assert_eq!(
        ctx.writer
            .get_project("bad-gba")
            .await
            .expect_err("no partial row")
            .code(),
        "NOT_FOUND"
    );
    assert!(rx.try_recv().is_err(), "failed create must emit no events");

    // Failed rename/delete emit zero events.
    assert_eq!(
        ctx.writer
            .rename_project("missing", "Valid")
            .await
            .expect_err("missing rename")
            .code(),
        "NOT_FOUND"
    );
    assert_eq!(
        ctx.writer
            .rename_project("proj-1", "   ")
            .await
            .expect_err("blank rename")
            .code(),
        "INVALID_PARAMS"
    );
    assert_eq!(
        ctx.writer
            .delete_project("missing")
            .await
            .expect_err("missing delete")
            .code(),
        "NOT_FOUND"
    );
    assert!(
        rx.try_recv().is_err(),
        "failed mutations must emit no events"
    );

    // Seed a valid homebrew base blob and exercise full lifecycle event order.
    ctx.writer
        .import_project("hb-1", "Base HB", build_homebrew_rom())
        .await
        .expect("import hb-1");
    let _ = rx.try_recv().expect("hb-1 opened");
    let _ = rx.try_recv().expect("hb-1 checkpoint");
    let blobs_dir = dir.0.join("blobs").join("sha256");
    let blobs_before = std::fs::read_dir(&blobs_dir).expect("blobs").count();

    let (proj, hdr, sha, _) = ctx
        .writer
        .create_project_from_base("hb-2", "Sibling HB", EXPECTED_SHA256, platform, catalog)
        .await
        .expect("create hb-2 from base");
    assert_eq!(proj.id, "hb-2");
    assert_eq!(hdr.game_code, "CHB0");
    assert_eq!(sha, EXPECTED_SHA256);
    assert_eq!(
        std::fs::read_dir(&blobs_dir).expect("blobs").count(),
        blobs_before
    );

    let renamed = ctx
        .writer
        .rename_project("hb-2", "Renamed HB")
        .await
        .expect("rename hb-2");
    assert_eq!(renamed.title, "Renamed HB");

    let deleted = ctx
        .writer
        .delete_project("hb-2")
        .await
        .expect("delete hb-2");
    assert_eq!(deleted.id, "hb-2");
    assert_eq!(
        std::fs::read_dir(&blobs_dir).expect("blobs").count(),
        blobs_before
    );

    let evs: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    let kinds: Vec<_> = evs.iter().map(|e| e.kind.clone()).collect();
    assert_eq!(
        kinds,
        vec![
            StudioEventKind::ProjectOpened,
            StudioEventKind::CheckpointPinned,
            StudioEventKind::ProjectRenamed,
            StudioEventKind::ProjectDeleted,
        ]
    );
    assert!(evs.windows(2).all(|w| w[0].seq + 1 == w[1].seq));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_writer_lifecycle_mutations_publish_events_in_exact_order() {
    use std::collections::BTreeMap;

    use crate::adapters::gba_platform::GbaPlatformAdapter;
    use crate::homebrew_fixture::{build_homebrew_rom, EXPECTED_SHA256};
    use crate::runtime::entities::AdapterCatalog;
    use crate::sdk::PlatformAdapter;

    let clock = Arc::new(AtomicI64::new(100));
    let (_dir, _reg, ctx) =
        setup_runtime_with_clock("writer-lifecycle-mt", Arc::clone(&clock)).await;
    let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
    let catalog = AdapterCatalog::default();

    ctx.writer
        .import_project("seed", "Seed HB", build_homebrew_rom())
        .await
        .expect("import seed");
    let mut rx = ctx.events.subscribe();

    // Concurrently create 6 sibling projects sharing one verified base blob.
    let mut handles = Vec::new();
    for i in 0..6 {
        let writer = ctx.writer.clone();
        let platform = Arc::clone(&platform);
        let catalog = catalog.clone();
        handles.push(tokio::spawn(async move {
            let id = format!("sib-{i}");
            let title = format!("Sibling {i}");
            writer
                .create_project_from_base(&id, &title, EXPECTED_SHA256, platform, catalog)
                .await
                .expect("concurrent create_project_from_base");
        }));
    }
    for h in handles {
        h.await.expect("join create");
    }

    // Concurrently rename sib-0 from 4 threads, then delete sib-1..sib-3 concurrently.
    let mut mut_handles = Vec::new();
    for i in 0..4 {
        let writer = ctx.writer.clone();
        mut_handles.push(tokio::spawn(async move {
            writer
                .rename_project("sib-0", &format!("Title-{i}"))
                .await
                .expect("concurrent rename");
        }));
    }
    for i in 1..=3 {
        let writer = ctx.writer.clone();
        mut_handles.push(tokio::spawn(async move {
            writer
                .delete_project(&format!("sib-{i}"))
                .await
                .expect("concurrent delete");
        }));
    }
    for h in mut_handles {
        h.await.expect("join rename/delete");
    }

    let evs: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    // 6 creates * 2 events + 4 renames + 3 deletes = 19 events with strictly monotonic seqs.
    assert_eq!(evs.len(), 19);
    assert!(evs.windows(2).all(|w| w[0].seq + 1 == w[1].seq));

    let mut opened_seq = BTreeMap::new();
    let mut last_renamed_title = None;
    for ev in &evs {
        match ev.kind {
            StudioEventKind::ProjectOpened => {
                opened_seq.insert(ev.project_id.clone(), ev.seq);
            }
            StudioEventKind::CheckpointPinned => {
                let open = opened_seq.get(&ev.project_id).expect("opened before chk");
                assert!(ev.seq > *open);
            }
            StudioEventKind::ProjectRenamed => {
                let open = opened_seq
                    .get(&ev.project_id)
                    .expect("opened before rename");
                assert!(ev.seq > *open);
                last_renamed_title = ev
                    .payload
                    .get("title")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
            }
            StudioEventKind::ProjectDeleted => {
                let open = opened_seq
                    .get(&ev.project_id)
                    .expect("opened before delete");
                assert!(ev.seq > *open);
            }
            _ => {}
        }
    }

    // Final published ProjectRenamed event must match the persisted title in SQLite.
    let persisted = ctx.writer.get_project("sib-0").await.expect("sib-0");
    assert_eq!(
        last_renamed_title.as_deref(),
        Some(persisted.title.as_str())
    );
}
