use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use cartridge_lib::adapters::gba_platform::GbaPlatformAdapter;
use cartridge_lib::adapters::gen3_engine::Gen3Adapter;
use cartridge_lib::homebrew_fixture::build_homebrew_rom;
use cartridge_lib::mcp::manifest::SessionManifest;
use cartridge_lib::mcp::{start_mcp_server, McpConfig};
use cartridge_lib::persistence::store::ProjectStore;
use cartridge_lib::runtime::entities::AdapterCatalog;
use cartridge_lib::runtime::events::{EventBus, StudioEventKind};
use cartridge_lib::runtime::patch::register_patch_commands;
use cartridge_lib::runtime::project::register_project_commands_with_adapters;
use cartridge_lib::runtime::registry::{
    register_core_commands, CallerKind, CommandContext, CommandRegistry,
};
use cartridge_lib::runtime::writer::{PatchDraft, ProjectWriter};
use cartridge_lib::sdk::PlatformAdapter;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "cartridge-ws-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn build_env(
    tag: &str,
    now: Arc<AtomicI64>,
) -> (TempDir, Arc<CommandRegistry>, CommandContext, EventBus) {
    let dir = TempDir::new(tag);
    let store = ProjectStore::open_unchecked(&dir.0).expect("open store");
    let events = EventBus::default();
    let writer = ProjectWriter::spawn_with_clock(
        store,
        events.clone(),
        Arc::new(move || now.load(Ordering::SeqCst)),
    )
    .expect("spawn writer");
    let mut reg = CommandRegistry::new();
    let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
    let catalog = AdapterCatalog::new(vec![Arc::new(
        Gen3Adapter::builtin_emerald().expect("emerald"),
    )]);
    register_core_commands(&mut reg).expect("core");
    register_project_commands_with_adapters(&mut reg, Arc::clone(&platform), catalog.clone())
        .expect("project");
    register_patch_commands(&mut reg, platform, catalog, dir.0.join("patches")).expect("patch");
    let ctx = CommandContext {
        caller: CallerKind::Ui,
        active_capabilities: BTreeSet::new(),
        writer,
        events: events.clone(),
    };
    (dir, Arc::new(reg), ctx, events)
}

async fn post_mcp(addr: std::net::SocketAddr, token: &str, payload: &Value) -> Value {
    let body = serde_json::to_vec(payload).expect("serialize");
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        addr.port(),
        body.len()
    );
    stream.write_all(req.as_bytes()).await.expect("head");
    stream.write_all(&body).await.expect("body");
    stream.flush().await.expect("flush");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read");
    let text = String::from_utf8_lossy(&raw);
    let (_, resp_body) = text.split_once("\r\n\r\n").expect("http framing");
    serde_json::from_str(resp_body).expect("json body")
}

#[tokio::test]
async fn workspace_sync_is_ui_only_and_get_includes_live_pending_count() {
    let now = Arc::new(AtomicI64::new(100));
    let (_dir, reg, ui_ctx, _events) = build_env("sync", now);
    let rom = build_homebrew_rom();
    ui_ctx
        .writer
        .create_project("p1", "Demo", &rom)
        .await
        .expect("project");

    let initial = reg
        .dispatch("workspace_get", json!({}), &ui_ctx)
        .await
        .expect("initial workspace_get");
    assert_eq!(initial["active_project_id"], Value::Null);
    assert_eq!(initial["pending_proposal_count"], 0);
    assert_eq!(initial["human_takeover"], false);

    let mcp_ctx = CommandContext {
        caller: CallerKind::McpAgent {
            client_id: "ext".into(),
        },
        ..ui_ctx.clone()
    };
    let err = reg
        .dispatch(
            "workspace_state_sync",
            json!({"active_project_id": "p1", "active_pane": "inspector"}),
            &mcp_ctx,
        )
        .await
        .expect_err("mcp must not spoof ui state");
    assert_eq!(err.code(), "LOCAL_APPROVAL_REQUIRED");

    let synced = reg
        .dispatch(
            "workspace_state_sync",
            json!({
                "active_project_id": "p1",
                "active_pane": "inspector",
                "selected_entity": {"schema_id": "species", "entity_id": "1"},
                "emulator_status": "paused",
                "human_takeover": true
            }),
            &ui_ctx,
        )
        .await
        .expect("ui sync");
    assert_eq!(synced["active_project_id"], "p1");
    assert_eq!(synced["active_pane"], "inspector");
    assert_eq!(synced["emulator_status"], "paused");
    assert_eq!(synced["human_takeover"], true);
    assert_eq!(synced["pending_proposal_count"], 0);

    reg.dispatch(
        "changes_propose",
        json!({
            "id": "prop-w1",
            "project_id": "p1",
            "request_id": "req-w1",
            "expected_revision": 0,
            "what_changes": "Something in the test game changes",
            "patches": [{"name": "Test part", "offset": 0, "bytes": [0x42]}]
        }),
        &mcp_ctx,
    )
    .await
    .expect("stage proposal");

    let after = reg
        .dispatch("workspace_get", json!({}), &mcp_ctx)
        .await
        .expect("workspace_get after propose");
    assert_eq!(after["pending_proposal_count"], 1);
    assert_eq!(after["selected_entity"]["entity_id"], "1");
}

#[tokio::test]
async fn duplicate_proposal_id_returns_invalid_params() {
    let now = Arc::new(AtomicI64::new(100));
    let (_dir, reg, ui_ctx, _events) = build_env("dup-id", now);
    let rom = build_homebrew_rom();
    ui_ctx
        .writer
        .create_project("p1", "Demo", &rom)
        .await
        .expect("project");

    reg.dispatch(
        "changes_propose",
        json!({
            "id": "shared-id",
            "project_id": "p1",
            "request_id": "req-a",
            "expected_revision": 0,
            "what_changes": "Something in the test game changes",
            "patches": [{"name": "Test part", "offset": 0, "bytes": [1]}]
        }),
        &ui_ctx,
    )
    .await
    .expect("first proposal");

    let err = reg
        .dispatch(
            "changes_propose",
            json!({
                "id": "shared-id",
                "project_id": "p1",
                "request_id": "req-b",
                "expected_revision": 0,
                "what_changes": "Something in the test game changes",
                "patches": [{"name": "Test part", "offset": 1, "bytes": [2]}]
            }),
            &ui_ctx,
        )
        .await
        .expect_err("duplicate proposal id must fail closed");
    assert_eq!(err.code(), "INVALID_PARAMS");
}

#[tokio::test]
async fn events_poll_respects_cursor_project_filter_and_bounds() {
    let now = Arc::new(AtomicI64::new(100));
    let (_dir, reg, ui_ctx, _events) = build_env("events-poll", now);
    let rom = build_homebrew_rom();
    ui_ctx
        .writer
        .create_project("p1", "One", &rom)
        .await
        .expect("p1");
    ui_ctx
        .writer
        .create_project("p2", "Two", &rom)
        .await
        .expect("p2");

    let bad_zero = reg
        .dispatch("events_poll", json!({"after_seq": 0, "limit": 0}), &ui_ctx)
        .await
        .expect_err("limit 0");
    assert_eq!(bad_zero.code(), "INVALID_PARAMS");

    let bad_max = reg
        .dispatch(
            "events_poll",
            json!({"after_seq": 0, "limit": 101}),
            &ui_ctx,
        )
        .await
        .expect_err("limit 101");
    assert_eq!(bad_max.code(), "INVALID_PARAMS");

    let bad_cursor = reg
        .dispatch(
            "events_poll",
            json!({"after_seq": -1, "limit": 10}),
            &ui_ctx,
        )
        .await
        .expect_err("negative cursor");
    assert_eq!(bad_cursor.code(), "INVALID_PARAMS");

    let first = reg
        .dispatch("events_poll", json!({"after_seq": 0, "limit": 1}), &ui_ctx)
        .await
        .expect("first page");
    let items = first["events"].as_array().expect("events array");
    assert_eq!(items.len(), 1);
    assert_eq!(first["truncated"], true);
    let cursor = first["next_seq"].as_i64().expect("next_seq");

    let second = reg
        .dispatch(
            "events_poll",
            json!({"after_seq": cursor, "limit": 10}),
            &ui_ctx,
        )
        .await
        .expect("second page");
    let items2 = second["events"].as_array().expect("events array");
    assert_eq!(items2.len(), 1);
    assert_eq!(second["truncated"], false);
    assert!(items2[0]["seq"].as_i64().expect("seq") > cursor);

    let filtered = reg
        .dispatch(
            "events_poll",
            json!({"project_id": "p2", "after_seq": 0, "limit": 10}),
            &ui_ctx,
        )
        .await
        .expect("filtered");
    let p2_items = filtered["events"].as_array().expect("p2 events");
    assert_eq!(p2_items.len(), 1);
    assert_eq!(p2_items[0]["project_id"], "p2");
}

#[tokio::test]
async fn events_poll_caps_oversized_first_event_and_advances_cursor() {
    let now = Arc::new(AtomicI64::new(100));
    let (_dir, reg, ui_ctx, _events) = build_env("events-oversized", now);
    let rom = build_homebrew_rom();
    ui_ctx
        .writer
        .create_project("p1", "One", &rom)
        .await
        .expect("p1");
    let before = reg
        .dispatch("events_poll", json!({"after_seq": 0, "limit": 10}), &ui_ctx)
        .await
        .expect("before");
    let cursor = before["next_seq"].as_i64().expect("cursor");

    reg.dispatch(
        "changes_propose",
        json!({
            "id": "prop-big",
            "project_id": "p1",
            "request_id": "req-big",
            "expected_revision": 0,
            "what_changes": "Something in the test game changes",
            "patches": [{"name": "Test part", "offset": 0, "bytes": [1]}]
        }),
        &ui_ctx,
    )
    .await
    .expect("propose");
    reg.dispatch(
        "changes_reject",
        json!({
            "project_id": "p1",
            "proposal_id": "prop-big",
            "reason": "x".repeat(90 * 1024)
        }),
        &ui_ctx,
    )
    .await
    .expect("reject with huge reason");

    let page = reg
        .dispatch(
            "events_poll",
            json!({"after_seq": cursor, "limit": 1}),
            &ui_ctx,
        )
        .await
        .expect("poll oversized event");
    let encoded_len = serde_json::to_vec(&page).expect("encode").len();
    assert!(
        encoded_len <= 64 * 1024,
        "response exceeded 64 KiB budget: {encoded_len}"
    );
    assert_eq!(page["truncated"], true);
    let item = &page["events"][0];
    let item_seq = item["seq"].as_i64().expect("seq");
    assert!(item_seq > cursor);
    assert_eq!(page["next_seq"], item_seq);
    let payload: Value =
        serde_json::from_str(item["payload_json"].as_str().expect("payload_json")).expect("json");
    assert_eq!(payload["truncated"], true);
    assert!(payload["original_bytes"].as_u64().expect("original_bytes") > 64 * 1024);
}

#[tokio::test]
async fn proposal_get_checks_project_scope_expiry_and_replace_rom_summary() {
    let now = Arc::new(AtomicI64::new(100));
    let (_dir, reg, ui_ctx, _events) = build_env("prop-get", Arc::clone(&now));
    let rom = build_homebrew_rom();
    ui_ctx
        .writer
        .create_project("p1", "One", &rom)
        .await
        .expect("p1");
    ui_ctx
        .writer
        .create_project("p2", "Two", &rom)
        .await
        .expect("p2");

    let mut target = rom.clone();
    target[0xC0] ^= 0x5A;
    let patch = cartridge_lib::persistence::bps::create_bps(&rom, &target);
    let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
    let catalog = AdapterCatalog::new(vec![Arc::new(
        Gen3Adapter::builtin_emerald().expect("emerald"),
    )]);
    ui_ctx
        .writer
        .propose_patch(
            PatchDraft {
                id: "patch-1".into(),
                project_id: "p1".into(),
                request_id: "req-patch-1".into(),
                source_rev: 0,
                expected_revision: 0,
                patch,
            },
            platform,
            catalog,
        )
        .await
        .expect("stage replace_rom");

    let mismatch = reg
        .dispatch(
            "proposal_get",
            json!({"project_id": "p2", "proposal_id": "patch-1"}),
            &ui_ctx,
        )
        .await
        .expect_err("wrong project must be NOT_FOUND");
    assert_eq!(mismatch.code(), "NOT_FOUND");

    let detail = reg
        .dispatch(
            "proposal_get",
            json!({"project_id": "p1", "proposal_id": "patch-1"}),
            &ui_ctx,
        )
        .await
        .expect("proposal_get replace_rom");
    assert_eq!(detail["status"], "pending");
    assert_eq!(detail["patch_summary"]["kind"], "replace_rom");
    assert_eq!(detail["patch_summary"]["source_rev"], 0);
    assert_eq!(detail["patch_summary"]["changed_bytes"], 1);
    assert!(detail["patch_summary"]["capabilities_lost"].is_array());
    assert!(detail["patch_summary"].get("rom_bytes").is_none());

    now.store(100 + 24 * 60 * 60, Ordering::SeqCst);
    let expired = reg
        .dispatch(
            "proposal_get",
            json!({"project_id": "p1", "proposal_id": "patch-1"}),
            &ui_ctx,
        )
        .await
        .expect("proposal_get expired");
    assert_eq!(expired["status"], "expired");
}

#[tokio::test]
async fn mcp_exposes_observation_and_ui_navigate_and_hides_workspace_state_sync() {
    let now = Arc::new(AtomicI64::new(100));
    let (dir, reg, ui_ctx, events) = build_env("mcp-ws", now);
    let rom = build_homebrew_rom();
    ui_ctx
        .writer
        .create_project("p1", "One", &rom)
        .await
        .expect("p1");
    let mut sub = events.subscribe();

    let handle = start_mcp_server(
        McpConfig::new(dir.0.clone()),
        Arc::clone(&reg),
        ui_ctx.writer,
        events,
        Arc::new(RwLock::new(BTreeSet::new())),
    )
    .await
    .expect("start mcp");
    let manifest: SessionManifest =
        serde_json::from_str(&fs::read_to_string(handle.manifest_path()).expect("manifest"))
            .expect("parse manifest");

    let list = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
    )
    .await;
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    for expected in [
        "workspace_get",
        "events_poll",
        "proposal_get",
        "ui_navigate",
    ] {
        assert!(names.contains(&expected), "missing tool {expected}");
    }
    assert!(!names.contains(&"workspace_state_sync"));

    let nav = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "ui_navigate",
                "arguments": {
                    "project_id": "p1",
                    "pane": "records",
                    "entity_type": "lamps",
                    "entity_id": "1"
                }
            }
        }),
    )
    .await;
    assert_eq!(nav["result"]["isError"], false);

    let ev = tokio::time::timeout(Duration::from_secs(2), sub.recv())
        .await
        .expect("nav timeout")
        .expect("nav event");
    assert_eq!(ev.kind, StudioEventKind::UiNavigate);
    assert_eq!(ev.project_id, "p1");
    assert_eq!(
        ev.payload,
        json!({"pane": "records", "entity_type": "lamps", "entity_id": "1"})
    );

    handle.shutdown().await;
}

#[tokio::test]
async fn ui_navigate_takes_only_a_pane_that_exists_and_a_record_only_in_records() {
    let (_dir, reg, ctx, events) = build_env("navigate", Arc::new(AtomicI64::new(100)));
    let mut sub = events.subscribe();
    let panes = ["records", "map", "bytes", "changes", "checkpoints"];
    let commands = reg.list_commands(&BTreeSet::new());
    let navigate = commands.iter().find(|c| c.name == "ui_navigate");
    let schema = &navigate.expect("ui_navigate").input_schema;
    assert_eq!(schema["properties"]["pane"]["enum"], json!(panes));

    let choices = "pane must be one of: records, map, bytes, changes, checkpoints";
    let together =
        "entity_type and entity_id must be given together, and only with the records pane";
    for (extra, reason) in [
        (json!({"pane": "proposals"}), choices),
        (json!({"pane": "entities"}), choices),
        (json!({"pane": "records", "entity_type": "lamps"}), together),
        (json!({"pane": "records", "entity_id": "1"}), together),
        (
            json!({"pane": "map", "entity_type": "lamps", "entity_id": "1"}),
            together,
        ),
        (
            json!({"pane": "changes", "proposal_id": "prop-1"}),
            "unknown field `proposal_id`",
        ),
    ] {
        let mut params = extra;
        params["project_id"] = json!("p1");
        let err = reg.dispatch("ui_navigate", params, &ctx).await;
        let err = err.expect_err(reason);
        assert_eq!(err.code(), "INVALID_PARAMS");
        assert!(err.to_string().contains(reason), "{err}");
    }
    assert!(sub.try_recv().is_err(), "a refused call opens nothing");

    for pane in panes {
        let params = json!({"project_id": "p1", "pane": pane});
        let event = reg.dispatch("ui_navigate", params, &ctx).await;
        assert_eq!(event.expect(pane)["payload"]["pane"], pane);
    }
}

#[tokio::test]
async fn workspace_get_says_what_is_picked_and_pointed_at() {
    let now = Arc::new(AtomicI64::new(100));
    let (_dir, reg, ui_ctx, _events) = build_env("ws-map", now);
    let mcp_ctx = CommandContext {
        caller: CallerKind::McpAgent {
            client_id: "ext".into(),
        },
        ..ui_ctx.clone()
    };

    // workspace_get description explains how selected_entity and map.picked differ.
    let commands = reg.list_commands(&BTreeSet::new());
    let ws_get = commands
        .iter()
        .find(|c| c.name == "workspace_get")
        .expect("workspace_get");
    assert!(
        ws_get.description.contains("selected_entity") && ws_get.description.contains("map.picked"),
        "workspace_get description must explain selected_entity vs map.picked: {}",
        ws_get.description
    );

    // Schema must advertise map with additionalProperties: false on map and point items.
    let ws_sync = commands
        .iter()
        .find(|c| c.name == "workspace_state_sync")
        .expect("workspace_state_sync");
    let map_schema = &ws_sync.input_schema["properties"]["map"];
    assert_eq!(map_schema["additionalProperties"], json!(false));
    assert_eq!(
        map_schema["properties"]["points"]["items"]["additionalProperties"],
        json!(false)
    );

    let synced = reg
        .dispatch(
            "workspace_state_sync",
            json!({
                "active_project_id": "p1",
                "active_pane": "map",
                "selected_entity": {"schema_id": "trainers", "entity_id": "1"},
                "map": {
                    "map_id": "0:0",
                    "name": "Courtyard",
                    "picked": {"schema_id": "map_events", "entity_id": "0:0:0"},
                    "points": [
                        {"n": 1, "map_id": "0:0", "x": 3, "y": 2},
                        {"n": 2, "map_id": "0:0", "x": 1, "y": 1, "entity": {"schema_id": "map_events", "entity_id": "0:0:0"}},
                        {"n": 3, "map_id": "0:0", "x": 2, "y": 1, "to": [4, 3]}
                    ]
                },
                "emulator_status": null,
                "human_takeover": false
            }),
            &ui_ctx,
        )
        .await
        .expect("sync with map");
    assert_eq!(synced["map"]["map_id"], "0:0");

    let got = reg
        .dispatch("workspace_get", json!({}), &mcp_ctx)
        .await
        .expect("workspace_get");
    assert_eq!(
        got["selected_entity"],
        json!({"schema_id": "trainers", "entity_id": "1"})
    );
    assert_eq!(
        got["map"],
        json!({
            "map_id": "0:0",
            "name": "Courtyard",
            "picked": {"schema_id": "map_events", "entity_id": "0:0:0"},
            "points": [
                {"n": 1, "map_id": "0:0", "x": 3, "y": 2},
                {"n": 2, "map_id": "0:0", "x": 1, "y": 1, "entity": {"schema_id": "map_events", "entity_id": "0:0:0"}},
                {"n": 3, "map_id": "0:0", "x": 2, "y": 1, "to": [4, 3]}
            ]
        })
    );

    // Unknown fields inside map and points are rejected.
    for bad in [
        json!({"map": {"map_id": "0:0", "name": "Courtyard", "extra": 1}}),
        json!({"map": {"map_id": "0:0", "name": "Courtyard", "points": [{"n": 1, "map_id": "0:0", "x": 1, "y": 1, "extra": 1}]}}),
    ] {
        let err = reg
            .dispatch("workspace_state_sync", bad, &ui_ctx)
            .await
            .expect_err("unknown nested field must fail");
        assert_eq!(err.code(), "INVALID_PARAMS");
    }
}

#[tokio::test]
async fn workspace_accepts_at_most_nine_points() {
    let now = Arc::new(AtomicI64::new(100));
    let (_dir, reg, ui_ctx, _events) = build_env("ws-points", now);

    let nine: Vec<Value> = (1..=9)
        .map(|n| json!({"n": n, "map_id": "0:0", "x": n, "y": 1}))
        .collect();
    reg.dispatch(
        "workspace_state_sync",
        json!({"map": {"map_id": "0:0", "name": "Courtyard", "points": nine}}),
        &ui_ctx,
    )
    .await
    .expect("nine points allowed");

    let ten: Vec<Value> = (1..=10)
        .map(|n| json!({"n": n, "map_id": "0:0", "x": n, "y": 1}))
        .collect();
    for bad_points in [
        json!(ten),
        json!([{"n": 0, "map_id": "0:0", "x": 1, "y": 1}]),
        json!([{"n": 10, "map_id": "0:0", "x": 1, "y": 1}]),
        json!([
            {"n": 1, "map_id": "0:0", "x": 1, "y": 1},
            {"n": 1, "map_id": "0:0", "x": 2, "y": 2}
        ]),
        json!([{"n": 1, "map_id": " ", "x": 1, "y": 1}]),
        json!([{"n": 1, "map_id": "0:0", "x": 5, "y": 5, "to": [2, 5]}]),
        json!([{"n": 1, "map_id": "0:0", "x": 5, "y": 5, "to": [5, 2]}]),
        json!([{"n": 1, "map_id": "0:0", "x": 1, "y": 1, "entity": {"schema_id": " ", "entity_id": "0:0:0"}}]),
        json!([{"n": 1, "map_id": "0:0", "x": 1, "y": 1, "entity": {"schema_id": "map_events", "entity_id": " "}}]),
    ] {
        let err = reg
            .dispatch(
                "workspace_state_sync",
                json!({"map": {"map_id": "0:0", "name": "Courtyard", "points": bad_points}}),
                &ui_ctx,
            )
            .await
            .expect_err("invalid points must fail");
        assert_eq!(err.code(), "INVALID_PARAMS");
    }

    for bad_map in [
        json!({"map_id": " ", "name": "Courtyard", "points": []}),
        json!({"map_id": "0:0", "name": " ", "points": []}),
        json!({"map_id": "0:0", "name": "Courtyard", "picked": {"schema_id": " ", "entity_id": "0:0:0"}, "points": []}),
        json!({"map_id": "0:0", "name": "Courtyard", "picked": {"schema_id": "map_events", "entity_id": " "}, "points": []}),
    ] {
        let err = reg
            .dispatch("workspace_state_sync", json!({"map": bad_map}), &ui_ctx)
            .await
            .expect_err("invalid map fields must fail");
        assert_eq!(err.code(), "INVALID_PARAMS");
    }
}

#[tokio::test]
async fn workspace_accepts_an_older_snapshot_without_a_map() {
    let old = json!({
        "active_project_id": "p1",
        "active_pane": "records",
        "selected_entity": {"schema_id": "trainers", "entity_id": "1"},
        "emulator_status": null,
        "human_takeover": false
    });
    let parsed: cartridge_lib::runtime::workspace::WorkspaceSnapshot =
        serde_json::from_value(old.clone()).expect("deserialize older snapshot");
    assert_eq!(parsed.map, None);

    let now = Arc::new(AtomicI64::new(100));
    let (_dir, reg, ui_ctx, _events) = build_env("ws-old", now);
    reg.dispatch("workspace_state_sync", old, &ui_ctx)
        .await
        .expect("sync without map");
    let got = reg
        .dispatch("workspace_get", json!({}), &ui_ctx)
        .await
        .expect("workspace_get");
    assert!(got.get("map").is_none(), "omits map when absent: {got}");
}

#[test]
fn guidance_covers_points_and_replacing() {
    let guidance = cartridge_lib::agent::guidance::GUIDANCE;
    for line in [
        "If the message or workspace_get has a point or a picked person, use exactly that. Don't search by name.",
        "Call map_look before choosing a square. Prefer open squares, and don't block a doorway.",
        "Put a person's place and their linked record's changes in one suggestion.",
        "To adjust a waiting suggestion, make a new one with replaces set to its id.",
    ] {
        assert!(guidance.contains(line), "missing guidance line: {line}");
    }
}
