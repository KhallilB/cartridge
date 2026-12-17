use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};

use crate::persistence::store::ProjectStore;
use crate::runtime::events::{EventBus, StudioEventKind};
use crate::runtime::registry::{
    register_core_commands, CallerKind, CommandContext, CommandMeta, CommandRegistry, RiskLevel,
    RuntimeError,
};
use crate::runtime::writer::ProjectWriter;

struct TempDir(PathBuf);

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

async fn setup_runtime(label: &str) -> (TempDir, Arc<CommandRegistry>, CommandContext) {
    let dir = TempDir::new(label);
    let store = ProjectStore::open(&dir.0).expect("open store");
    let writer = ProjectWriter::spawn(store).expect("spawn writer");
    writer
        .create_project("proj-1", "Test ROM", b"base-rom-bytes")
        .await
        .expect("create project");
    let events = EventBus::default();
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
async fn concurrent_commits_serialize_with_single_winner_and_zero_spurious_events() {
    let (_dir, reg, ctx) = setup_runtime("concurrent-cas").await;

    for (id, req) in [("prop-a", "req-a"), ("prop-b", "req-b")] {
        reg.dispatch(
            "changes_propose",
            json!({
                "id": id,
                "project_id": "proj-1",
                "request_id": req,
                "expected_revision": 0,
                "patch_json": "{\"op\":\"set\"}",
                "expires_at": i64::MAX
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
                json!({
                    "project_id": "proj-1",
                    "proposal_id": "prop-a",
                    "rom_bytes": [1u8, 2, 3, 4],
                    "now": 100
                }),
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
                json!({
                    "project_id": "proj-1",
                    "proposal_id": "prop-b",
                    "rom_bytes": [5u8, 6, 7, 8],
                    "now": 100
                }),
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
    let (_dir, reg, ctx) = setup_runtime("ordered-events").await;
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
            "patch_json": "{\"lvl\":10}",
            "expires_at": i64::MAX
        }),
        &ctx,
    )
    .await
    .expect("changes_propose 1");

    reg.dispatch(
        "changes_commit",
        json!({
            "project_id": "proj-1",
            "proposal_id": "prop-1",
            "rom_bytes": [9u8, 9, 9],
            "now": 100
        }),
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
            "patch_json": "{\"lvl\":99}",
            "expires_at": i64::MAX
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

    reg.dispatch(
        "changes_revert_propose",
        json!({
            "project_id": "proj-1",
            "target_revision": 0,
            "expected_revision": 1
        }),
        &ctx,
    )
    .await
    .expect("changes_revert_propose");

    let expected_kinds = [
        ("agent.focus", StudioEventKind::AgentFocus),
        ("proposal.created", StudioEventKind::ProposalCreated),
        ("revision.committed", StudioEventKind::RevisionCommitted),
        ("proposal.created", StudioEventKind::ProposalCreated),
        ("proposal.rejected", StudioEventKind::ProposalRejected),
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
}
