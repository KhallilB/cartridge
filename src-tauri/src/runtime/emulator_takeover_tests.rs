use std::collections::BTreeSet;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde_json::{json, Value};

use super::*;
use crate::emulator::service::{EmulatorService, InputOwner};
use crate::emulator::test_rom::build_battery_rom;
use crate::emulator::{GBA_KEY_A, GBA_KEY_START, GBA_KEY_UP};
use crate::mcp::gateway::McpGateway;
use crate::persistence::store::ProjectStore;
use crate::runtime::events::{EventBus, StudioEventKind};
use crate::runtime::registry::{register_core_commands, CallerKind, CommandContext};
use crate::runtime::writer::ProjectWriter;

async fn setup(label: &str) -> (Arc<EmulatorService>, Arc<CommandRegistry>, CommandContext) {
    let dir = std::env::temp_dir().join(format!(
        "cartridge-emu-takeover-{label}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let events = EventBus::default();
    let store = ProjectStore::open_unchecked(&dir).expect("open store");
    let writer = ProjectWriter::spawn(store, events.clone()).expect("spawn writer");
    let rom = build_battery_rom(b"CHB0");
    writer
        .create_project("p1", "Battery", &rom)
        .await
        .expect("create project");
    let mut reg = CommandRegistry::new();
    register_core_commands(&mut reg).expect("core commands");
    let saves = BatterySaveStore::open(&dir).expect("saves");
    let service = Arc::new(EmulatorService::spawn(Arc::new(saves)).expect("spawn service"));
    register_emulator_commands(&mut reg, Arc::clone(&service)).expect("emu commands");
    let ctx = CommandContext {
        caller: CallerKind::Ui,
        active_capabilities: BTreeSet::new(),
        writer,
        events,
    };
    reg.dispatch("emu_pause", json!({"paused": true}), &ctx)
        .await
        .expect("pause");
    reg.dispatch("emu_reload_latest", json!({"project_id": "p1"}), &ctx)
        .await
        .expect("reload");
    (service, Arc::new(reg), ctx)
}

fn agent_ctx(ui: &CommandContext) -> CommandContext {
    CommandContext {
        caller: CallerKind::McpAgent {
            client_id: "test-mcp".into(),
        },
        ..ui.clone()
    }
}

#[tokio::test]
async fn agent_input_emits_event_and_rejects_after_human_takeover() {
    let (service, reg, ui) = setup("input-lease").await;
    let agent = agent_ctx(&ui);
    let mut rx = ui.events.subscribe();

    // Defaults to human-owned (fail closed): agent input is rejected.
    assert_eq!(service.input_owner(), InputOwner::Human);
    let err = reg
        .dispatch("emu_input", json!({"keys": GBA_KEY_A}), &agent)
        .await
        .expect_err("human owns lease");
    assert_eq!(err.code(), "HUMAN_TAKEOVER");

    // Handing lease to agent emits emu.takeover and allows emu_input / emu_step_frames.
    reg.dispatch("emu_set_input_owner", json!({"owner": "agent"}), &ui)
        .await
        .expect("grant agent");
    let ev = rx.recv().await.expect("takeover event");
    assert_eq!(ev.kind, StudioEventKind::EmuTakeover);
    assert_eq!(ev.payload["owner"], "agent");
    let polled = reg
        .dispatch("emu_capture_frame", json!({}), &ui)
        .await
        .expect("poll");
    assert_eq!(polled["status"]["input_owner"], "agent");

    // MCP agents cannot grant themselves the lease.
    let denied = reg
        .dispatch("emu_set_input_owner", json!({"owner": "agent"}), &agent)
        .await
        .expect_err("agent cannot take lease");
    assert_eq!(denied.code(), "LOCAL_APPROVAL_REQUIRED");

    let keys = GBA_KEY_A | GBA_KEY_UP | GBA_KEY_START;
    reg.dispatch("emu_input", json!({"keys": keys}), &agent)
        .await
        .expect("agent input");
    let ev = rx.recv().await.expect("emu.input");
    assert_eq!(ev.kind, StudioEventKind::EmuInput);
    assert_eq!(ev.payload["keys"], keys);
    assert_eq!(ev.payload["source"], "agent");

    reg.dispatch("emu_step_frames", json!({"frames": 2}), &agent)
        .await
        .expect("agent step");
    let ev = rx.recv().await.expect("step emu.input");
    assert_eq!(ev.kind, StudioEventKind::EmuInput);
    assert_eq!(ev.payload["keys"], keys);
    assert_eq!(ev.payload["frames"], 2);

    // Instant human takeover revokes lease, clears held keys, and emits emu.takeover.
    reg.dispatch("emu_set_input_owner", json!({"owner": "human"}), &ui)
        .await
        .expect("revoke");
    let ev = rx.recv().await.expect("revoke event");
    assert_eq!(ev.kind, StudioEventKind::EmuTakeover);
    assert_eq!(ev.payload["owner"], "human");
    assert_eq!(service.status().keys, 0);

    let rejected = reg
        .dispatch("emu_input", json!({"keys": GBA_KEY_A}), &agent)
        .await
        .expect_err("rejected after takeover");
    assert_eq!(rejected.code(), "HUMAN_TAKEOVER");
}

#[tokio::test]
async fn an_agent_cannot_step_the_game_while_the_player_owns_it() {
    let (service, reg, ui) = setup("step-lease").await;
    reg.dispatch("emu_pause", json!({"paused": false}), &ui)
        .await
        .expect("play");
    let mut rx = ui.events.subscribe();

    let step = json!({"frames": 2});
    let err = reg
        .dispatch("emu_step_frames", step.clone(), &agent_ctx(&ui))
        .await
        .expect_err("player owns the game");
    assert_eq!(err.code(), "HUMAN_TAKEOVER");
    assert!(!service.status().paused, "the player's game was paused");
    assert!(rx.try_recv().is_err(), "a refused step was shown as input");

    reg.dispatch("emu_step_frames", step, &ui)
        .await
        .expect("the player can always step");
}

#[tokio::test]
async fn stale_agent_input_event_is_suppressed_after_human_takeover() {
    let (service, _reg, ui) = setup("suppress-stale").await;
    let mut rx = ui.events.subscribe();

    service.set_input_owner(InputOwner::Agent);
    let status = service.agent_set_keys(GBA_KEY_A).expect("agent keys");
    // Simulate human takeover winning right before the async handler publishes.
    service.set_input_owner(InputOwner::Human);

    assert!(!publish_agent_input_if_owned(
        &service, &ui.events, &status, "test-mcp", None
    ));
    assert!(!publish_agent_input_if_owned(
        &service,
        &ui.events,
        &status,
        "test-mcp",
        Some(2)
    ));
    assert!(
        rx.try_recv().is_err(),
        "stale emu.input leaked after human takeover"
    );

    // Sanity check: while agent still owns the lease, both paths publish.
    service.set_input_owner(InputOwner::Agent);
    assert!(publish_agent_input_if_owned(
        &service, &ui.events, &status, "test-mcp", None
    ));
    assert!(publish_agent_input_if_owned(
        &service,
        &ui.events,
        &status,
        "test-mcp",
        Some(2)
    ));
    assert_eq!(
        rx.recv().await.expect("input").kind,
        StudioEventKind::EmuInput
    );
    let step = rx.recv().await.expect("step");
    assert_eq!(step.kind, StudioEventKind::EmuInput);
    assert_eq!(step.payload["frames"], 2);
}

#[tokio::test]
async fn dropping_the_call_cuts_an_agents_step_short() {
    let (service, reg, ui) = setup("step-drop").await;
    service.set_input_owner(InputOwner::Agent);
    let agent = agent_ctx(&ui);
    // One drop can land before the step starts, so allow a few tries.
    let mut cut_short = false;
    for _ in 0..10 {
        let step = reg.dispatch(
            "emu_step_frames",
            json!({"frames": MAX_STEP_FRAMES}),
            &agent,
        );
        let _ = tokio::time::timeout(Duration::from_millis(10), step).await;
        let frame = service.status().frame;
        cut_short |= !frame.is_multiple_of(u64::from(MAX_STEP_FRAMES));
    }
    assert!(cut_short, "every cancelled step ran to its end");
}

#[tokio::test]
async fn stop_agent_cancels_in_flight_mcp_without_corrupting_revisions() {
    let (_service, reg, ui) = setup("cancel-mcp").await;
    let rev_before = ui
        .writer
        .list_revisions("p1")
        .await
        .expect("revs before")
        .len();
    let gateway = McpGateway::new(
        Arc::clone(&reg),
        ui.writer.clone(),
        ui.events.clone(),
        Arc::new(RwLock::new(BTreeSet::new())),
        Duration::from_secs(30),
    );
    let req = serde_json::from_value(json!({
        "jsonrpc": "2.0",
        "id": 99,
        "method": "tools/call",
        "params": {
            "name": "emu_run_script",
            "arguments": {
                "steps": [{"keys": 0, "frames": 3600}],
                "timeout_ms": 30000
            }
        }
    }))
    .expect("request");
    let gw = gateway.clone();
    let call = tokio::spawn(async move { gw.handle_request(req, "agent".into()).await });
    tokio::time::sleep(Duration::from_millis(20)).await;
    gateway.cancel_in_flight();
    let resp = tokio::time::timeout(Duration::from_secs(2), call)
        .await
        .expect("cancelled promptly")
        .expect("join")
        .expect("response");
    let val: Value = serde_json::to_value(resp).expect("json");
    assert!(
        val.get("error").is_some(),
        "expected cancelled error: {val}"
    );
    let rev_after = ui
        .writer
        .list_revisions("p1")
        .await
        .expect("revs after")
        .len();
    assert_eq!(rev_before, rev_after);
}
