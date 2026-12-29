use std::collections::BTreeSet;
use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc as sync_mpsc, Arc, RwLock};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{broadcast, mpsc, oneshot, Mutex, Semaphore};

use cartridge_lib::adapters::gba_platform::GbaPlatformAdapter;
use cartridge_lib::adapters::gen3_engine::Gen3Adapter;
use cartridge_lib::agent::guidance::GUIDANCE;
use cartridge_lib::homebrew_fixture::build_homebrew_rom;
use cartridge_lib::mcp::chat_key::ChatKey;
use cartridge_lib::mcp::manifest::SessionManifest;
use cartridge_lib::mcp::protocol::MCP_PROTOCOL_VERSION;
use cartridge_lib::mcp::{start_mcp_server, McpConfig, McpServerHandle};
use cartridge_lib::persistence::store::ProjectStore;
use cartridge_lib::runtime::entities::{register_entity_commands, AdapterCatalog};
use cartridge_lib::runtime::events::{EventBus, StudioEvent, StudioEventKind};
use cartridge_lib::runtime::patch::register_patch_commands;
use cartridge_lib::runtime::project::register_project_commands_with_adapters;
use cartridge_lib::runtime::registry::{
    register_core_commands_with_adapters, CallerKind, CommandContext, CommandHandler, CommandMeta,
    CommandRegistry, RiskLevel,
};
use cartridge_lib::runtime::writer::{Clock, ProjectWriter};
use cartridge_lib::sdk::{
    AdapterError, BytePatch, CapabilityKind, EntityId, EntityRecord, EntitySchema, EntitySummary,
    GameAdapter, PlatformAdapter, ProfileMatch, RomHeader, StagedEdit,
};

#[path = "made_up/lamps.rs"]
mod lamps;
use lamps::{lamp_rom, LampAdapter};
#[path = "made_up/guild.rs"]
mod guild;
use guild::{guild_rom, GuildAdapter};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "cartridge-mcp-{tag}-{}-{}",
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

struct TestRuntime {
    dir: TempDir,
    writer: ProjectWriter,
    events: EventBus,
    caps: Arc<RwLock<BTreeSet<String>>>,
}

fn build_test_runtime(tag: &str) -> (TestRuntime, CommandRegistry) {
    let emerald = Gen3Adapter::builtin_emerald().expect("load builtin emerald");
    build_runtime_for(tag, Arc::new(emerald))
}

fn build_runtime_for(tag: &str, game: Arc<dyn GameAdapter>) -> (TestRuntime, CommandRegistry) {
    let dir = TempDir::new(tag);
    let store = ProjectStore::open_unchecked(&dir.0).expect("open store");
    let events = EventBus::default();
    let writer = ProjectWriter::spawn(store, events.clone()).expect("spawn writer");
    let mut registry = CommandRegistry::new();
    let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
    let catalog = AdapterCatalog::new(vec![game]);
    register_core_commands_with_adapters(&mut registry, Arc::clone(&platform), catalog.clone())
        .expect("register core");
    register_project_commands_with_adapters(&mut registry, Arc::clone(&platform), catalog.clone())
        .expect("register project");
    register_entity_commands(&mut registry, Arc::clone(&platform), catalog.clone())
        .expect("register entities");
    register_patch_commands(&mut registry, platform, catalog, dir.0.join("patches"))
        .expect("register patches");
    let caps = Arc::new(RwLock::new(BTreeSet::new()));
    (
        TestRuntime {
            dir,
            writer,
            events,
            caps,
        },
        registry,
    )
}

async fn raw_http_post(
    addr: SocketAddr,
    path: &str,
    host: Option<&str>,
    origin: Option<&str>,
    auth: Option<&str>,
    body: &[u8],
) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).await.expect("connect loopback");
    let mut req = format!("POST {path} HTTP/1.1\r\n");
    if let Some(h) = host {
        req.push_str(&format!("Host: {h}\r\n"));
    }
    if let Some(o) = origin {
        req.push_str(&format!("Origin: {o}\r\n"));
    }
    if let Some(a) = auth {
        req.push_str(&format!("Authorization: {a}\r\n"));
    }
    req.push_str("Content-Type: application/json\r\n");
    req.push_str(&format!("Content-Length: {}\r\n", body.len()));
    req.push_str("Connection: close\r\n\r\n");

    stream.write_all(req.as_bytes()).await.expect("write head");
    stream.write_all(body).await.expect("write body");
    stream.flush().await.expect("flush");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read response");
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, resp_body) = text
        .split_once("\r\n\r\n")
        .expect("valid HTTP response framing");
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .expect("parse HTTP status");
    (status, resp_body.to_owned())
}

async fn post_mcp(addr: SocketAddr, token: &str, payload: &Value) -> (u16, Value) {
    let host = format!("127.0.0.1:{}", addr.port());
    let auth = format!("Bearer {token}");
    let body = serde_json::to_vec(payload).expect("serialize request");
    let (status, resp_body) =
        raw_http_post(addr, "/mcp", Some(&host), None, Some(&auth), &body).await;
    let parsed = if resp_body.trim().is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&resp_body).expect("parse JSON response")
    };
    (status, parsed)
}

#[tokio::test]
async fn loopback_binding_auth_host_origin_and_body_limit() {
    let (rt, registry) = build_test_runtime("security");
    let mut cfg = McpConfig::new(rt.dir.0.clone());
    cfg.max_body_bytes = 512;
    let handle = start_mcp_server(cfg, Arc::new(registry), rt.writer, rt.events, rt.caps)
        .await
        .expect("start mcp server");

    assert!(handle.addr().ip().is_loopback());
    assert!(handle.port() > 0);
    let manifest: SessionManifest =
        serde_json::from_str(&fs::read_to_string(handle.manifest_path()).expect("read manifest"))
            .expect("parse manifest");

    let ping = serde_json::to_vec(&json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}))
        .expect("serialize ping");
    let host = format!("127.0.0.1:{}", handle.port());
    let valid_auth = format!("Bearer {}", manifest.token);

    // Missing bearer token -> 401 and no token leak
    let (status, body) = raw_http_post(handle.addr(), "/mcp", Some(&host), None, None, &ping).await;
    assert_eq!(status, 401);
    assert!(!body.contains(&manifest.token));

    // Wrong bearer token -> 401 and no token leak
    let (status, body) = raw_http_post(
        handle.addr(),
        "/mcp",
        Some(&host),
        None,
        Some("Bearer wrong-token"),
        &ping,
    )
    .await;
    assert_eq!(status, 401);
    assert!(!body.contains(&manifest.token));
    assert!(!body.contains("wrong-token"));

    // Forged Host header -> 403
    let (status, _) = raw_http_post(
        handle.addr(),
        "/mcp",
        Some("evil.example:80"),
        None,
        Some(&valid_auth),
        &ping,
    )
    .await;
    assert_eq!(status, 403);

    // Wrong port in Host header -> 403
    let wrong_port = format!("127.0.0.1:{}", handle.port().wrapping_add(1));
    let (status, _) = raw_http_post(
        handle.addr(),
        "/mcp",
        Some(&wrong_port),
        None,
        Some(&valid_auth),
        &ping,
    )
    .await;
    assert_eq!(status, 403);

    // Non-loopback Origin -> 403
    let (status, _) = raw_http_post(
        handle.addr(),
        "/mcp",
        Some(&host),
        Some("https://evil.example"),
        Some(&valid_auth),
        &ping,
    )
    .await;
    assert_eq!(status, 403);

    // Subdomain-spoofed Origin -> 403
    let (status, _) = raw_http_post(
        handle.addr(),
        "/mcp",
        Some(&host),
        Some("http://127.0.0.1.evil.example"),
        Some(&valid_auth),
        &ping,
    )
    .await;
    assert_eq!(status, 403);

    // Valid loopback Origin + localhost Host -> 200
    let localhost = format!("localhost:{}", handle.port());
    let (status, _) = raw_http_post(
        handle.addr(),
        "/mcp",
        Some(&localhost),
        Some("http://localhost:5173"),
        Some(&valid_auth),
        &ping,
    )
    .await;
    assert_eq!(status, 200);

    // Oversized body (> 512 bytes) -> 413
    let oversized = vec![b' '; 1024];
    let (status, _) = raw_http_post(
        handle.addr(),
        "/mcp",
        Some(&host),
        None,
        Some(&valid_auth),
        &oversized,
    )
    .await;
    assert_eq!(status, 413);

    handle.shutdown().await;
}

#[tokio::test]
async fn manifest_atomic_0600_permissions_and_cleanup_on_drop() {
    let (rt, registry) = build_test_runtime("manifest");
    let handle = start_mcp_server(
        McpConfig::new(rt.dir.0.clone()),
        Arc::new(registry),
        rt.writer,
        rt.events,
        rt.caps,
    )
    .await
    .expect("start mcp server");

    let path = handle.manifest_path().to_path_buf();
    assert!(path.exists());

    let raw = fs::read_to_string(&path).expect("read manifest");
    let manifest: SessionManifest = serde_json::from_str(&raw).expect("parse manifest");
    assert_eq!(manifest.port, handle.port());
    assert_eq!(manifest.pid, std::process::id());
    assert_eq!(manifest.protocol_version, MCP_PROTOCOL_VERSION);
    assert!(manifest.token.len() >= 64);
    assert!(!format!("{manifest:?}").contains(&manifest.token));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&path)
            .expect("stat manifest")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    drop(handle);
    assert!(!path.exists(), "manifest must be removed on handle drop");
}

#[tokio::test]
async fn stale_manifest_drop_does_not_delete_newer_session_manifest() {
    let (rt1, reg1) = build_test_runtime("stale-manifest");
    let shared_dir = rt1.dir.0.clone();
    let handle1 = start_mcp_server(
        McpConfig::new(shared_dir.clone()),
        Arc::new(reg1),
        rt1.writer,
        rt1.events,
        rt1.caps,
    )
    .await
    .expect("start first server");

    let (rt2, reg2) = build_test_runtime("stale-manifest-2");
    let handle2 = start_mcp_server(
        McpConfig::new(shared_dir),
        Arc::new(reg2),
        rt2.writer,
        rt2.events,
        rt2.caps,
    )
    .await
    .expect("start second server");

    let path = handle2.manifest_path().to_path_buf();
    let second_raw = fs::read_to_string(&path).expect("read second manifest");

    // Dropping the older handle must leave the newer session's manifest intact.
    drop(handle1);
    assert!(path.exists(), "newer manifest must survive stale drop");
    assert_eq!(fs::read_to_string(&path).expect("re-read"), second_raw);

    handle2.shutdown().await;
    assert!(!path.exists(), "newer manifest removed on its own shutdown");
}

#[cfg(unix)]
#[tokio::test]
async fn manifest_replaces_preexisting_symlink_without_following() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    let (rt, registry) = build_test_runtime("symlink");
    let decoy = rt.dir.0.join("decoy.txt");
    fs::write(&decoy, "untouched").expect("write decoy");
    let manifest_path = rt.dir.0.join(cartridge_lib::mcp::MANIFEST_FILENAME);
    symlink(&decoy, &manifest_path).expect("create decoy symlink");

    let handle = start_mcp_server(
        McpConfig::new(rt.dir.0.clone()),
        Arc::new(registry),
        rt.writer,
        rt.events,
        rt.caps,
    )
    .await
    .expect("start mcp server");

    assert_eq!(fs::read_to_string(&decoy).expect("read decoy"), "untouched");
    let meta = fs::symlink_metadata(&manifest_path).expect("lstat manifest");
    assert!(meta.file_type().is_file());
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);

    handle.shutdown().await;
    assert!(!manifest_path.exists());
}

#[tokio::test]
async fn initialize_tools_list_and_capability_and_approval_gating() {
    let (rt, mut registry) = build_test_runtime("tools");
    registry
        .register(
            CommandMeta {
                name: "custom_cap_tool".into(),
                description: "Capability gated test tool".into(),
                risk: RiskLevel::ReadOnly,
                required_capabilities: vec!["layer2.special".into()],
                input_schema: json!({
                    "type": "object",
                    "additionalProperties": false,
                    "required": [],
                    "properties": {}
                }),
            },
            Arc::new(|_, _| Box::pin(async { Ok(json!({"ok": true})) })),
        )
        .expect("register custom tool");

    let handle = start_mcp_server(
        McpConfig::new(rt.dir.0.clone()),
        Arc::new(registry),
        rt.writer,
        rt.events,
        Arc::clone(&rt.caps),
    )
    .await
    .expect("start mcp server");
    let manifest: SessionManifest =
        serde_json::from_str(&fs::read_to_string(handle.manifest_path()).expect("read manifest"))
            .expect("parse manifest");

    // initialize
    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {},
                // The MCP spec lets clients describe themselves further; Claude Code does.
                "clientInfo": { "name": "claude-code", "version": "2.1", "title": "Claude Code", "description": "CLI", "websiteUrl": "https://example.com" }
            }
        }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(resp["result"]["protocolVersion"], MCP_PROTOCOL_VERSION);
    assert_eq!(resp["result"]["serverInfo"]["name"], "cartridge");

    // notifications/initialized -> 202 Accepted
    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        }),
    )
    .await;
    assert_eq!(status, 202);
    assert_eq!(resp, Value::Null);

    // tools/list hides CommitMutation and missing-capability tools
    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    )
    .await;
    assert_eq!(status, 200);
    let names: Vec<&str> = resp["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"entity_schemas"));
    assert!(names.contains(&"entity_search"));
    assert!(names.contains(&"entity_get"));
    assert!(names.contains(&"entity_names"));
    assert!(names.contains(&"changes_propose"));
    assert!(names.contains(&"patch_export"));
    assert!(names.contains(&"patch_apply_propose"));
    assert!(names.contains(&"agent_focus"));
    assert!(!names.contains(&"changes_commit"));
    assert!(!names.contains(&"changes_reject"));
    assert!(!names.contains(&"project_import"));
    assert!(!names.contains(&"custom_cap_tool"));

    // Direct CommitMutation calls fail with LOCAL_APPROVAL_REQUIRED
    for blocked in ["changes_commit", "project_import"] {
        let (status, resp) = post_mcp(
            handle.addr(),
            &manifest.token,
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": blocked, "arguments": {} }
            }),
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(resp["error"]["data"]["code"], "LOCAL_APPROVAL_REQUIRED");
    }

    // Missing capability fails with CAPABILITY_DENIED
    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": { "name": "custom_cap_tool", "arguments": {} }
        }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(resp["error"]["data"]["code"], "CAPABILITY_DENIED");

    // Enabling capability exposes tool in tools/list and allows execution
    rt.caps
        .write()
        .expect("lock caps")
        .insert("layer2.special".into());
    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({"jsonrpc": "2.0", "id": 5, "method": "tools/list"}),
    )
    .await;
    assert_eq!(status, 200);
    let names: Vec<&str> = resp["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"custom_cap_tool"));

    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": { "name": "custom_cap_tool", "arguments": {} }
        }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(resp["result"]["isError"], false);

    // Unknown field in tools/call params rejected
    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": { "name": "custom_cap_tool", "arguments": {}, "extra": 1 }
        }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(resp["error"]["code"], -32602);

    // Non-object arguments rejected
    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({
            "jsonrpc": "2.0",
            "id": 8,
            "method": "tools/call",
            "params": { "name": "custom_cap_tool", "arguments": "not-an-object" }
        }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(resp["error"]["code"], -32602);

    handle.shutdown().await;
}

#[tokio::test]
async fn initialize_tells_outside_agents_how_to_suggest() {
    let (rt, registry) = build_test_runtime("guidance");
    let handle = start_mcp_server(
        McpConfig::new(rt.dir.0.clone()),
        Arc::new(registry),
        rt.writer,
        rt.events,
        rt.caps,
    )
    .await
    .expect("start mcp server");
    let manifest: SessionManifest =
        serde_json::from_str(&fs::read_to_string(handle.manifest_path()).expect("read manifest"))
            .expect("parse manifest");
    let call = |id: u32, method: &str, params: Value| {
        let payload = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let (addr, token) = (handle.addr(), manifest.token.clone());
        async move { post_mcp(addr, &token, &payload).await.1 }
    };

    let init = call(
        1,
        "initialize",
        json!({"protocolVersion": MCP_PROTOCOL_VERSION}),
    )
    .await;
    assert_eq!(init["result"]["instructions"], GUIDANCE);
    for line in [
        "Talk about what changes in the game, not bytes or addresses.",
        "Before suggesting a change, say what each part is. If you aren't sure, say so and don't suggest it.",
    ] {
        assert!(GUIDANCE.contains(line), "{line}");
    }

    // A renamed tool must not leave the guidance naming the old one.
    let list = call(2, "tools/list", json!({})).await;
    let tools: BTreeSet<&str> = list["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    let wire_tokens =
        BTreeSet::from(["can_be_stored", "enable_action", "not_stored", "scaled_int"]);
    let named: BTreeSet<&str> = GUIDANCE
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| word.contains('_'))
        .collect();
    let named_tools: BTreeSet<&str> = named.difference(&wire_tokens).copied().collect();
    let named_wire: BTreeSet<&str> = named.intersection(&wire_tokens).copied().collect();
    assert_eq!(
        named_tools,
        BTreeSet::from([
            "change_preview",
            "entity_names",
            "map_look",
            "workspace_get"
        ])
    );
    assert_eq!(named_wire, wire_tokens);
    assert!(
        named_tools.is_subset(&tools),
        "{named_tools:?} not all in {tools:?}"
    );
}

#[tokio::test]
async fn e2e_agent_focus_and_changes_propose_emit_studio_events() {
    let (rt, registry) = build_test_runtime("e2e");
    let rom = build_homebrew_rom();
    rt.writer
        .create_project("proj-1", "Homebrew", &rom)
        .await
        .expect("create project");
    let mut sub = rt.events.subscribe();

    let handle = start_mcp_server(
        McpConfig::new(rt.dir.0.clone()),
        Arc::new(registry),
        rt.writer,
        rt.events,
        rt.caps,
    )
    .await
    .expect("start mcp server");
    let manifest: SessionManifest =
        serde_json::from_str(&fs::read_to_string(handle.manifest_path()).expect("read manifest"))
            .expect("parse manifest");

    // 1. agent_focus -> emits agent.focus
    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "agent_focus",
                "arguments": {
                    "project_id": "proj-1",
                    "entity_type": "trainer",
                    "entity_id": "brock",
                    "summary": "Inspecting trainer roster"
                }
            }
        }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(resp["result"]["isError"], false);

    let ev = tokio::time::timeout(Duration::from_secs(2), sub.recv())
        .await
        .expect("receive agent.focus timeout")
        .expect("receive agent.focus");
    assert_eq!(ev.kind, StudioEventKind::AgentFocus);
    assert_eq!(ev.project_id, "proj-1");
    assert_eq!(ev.payload["entity_id"], "brock");

    // 2. changes_propose -> emits proposal.created
    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": {
                "name": "changes_propose",
                "arguments": {
                    "id": "prop-1",
                    "project_id": "proj-1",
                    "request_id": "req-1",
                    "expected_revision": 0,
                    "what_changes": "Something in the test game changes",
                    "patches": [{"name": "Test part", "offset": 0, "bytes": [1, 2, 3, 4] }]
                }
            }
        }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(resp["result"]["isError"], false);

    let ev = tokio::time::timeout(Duration::from_secs(2), sub.recv())
        .await
        .expect("receive proposal.created timeout")
        .expect("receive proposal.created");
    assert_eq!(ev.kind, StudioEventKind::ProposalCreated);
    assert_eq!(ev.project_id, "proj-1");
    assert_eq!(ev.payload["id"], "prop-1");

    handle.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancellation_aborts_in_flight_tool_call_and_allows_subsequent_calls() {
    let (rt, mut registry) = build_test_runtime("cancel");
    let (started_tx, started_rx) = oneshot::channel::<()>();
    let started_tx = Arc::new(Mutex::new(Some(started_tx)));

    registry
        .register(
            CommandMeta {
                name: "slow_tool".into(),
                description: "Blocks until cancelled".into(),
                risk: RiskLevel::ReadOnly,
                required_capabilities: vec![],
                input_schema: json!({
                    "type": "object",
                    "additionalProperties": false,
                    "required": [],
                    "properties": {}
                }),
            },
            Arc::new(move |_, _| {
                let tx_slot = Arc::clone(&started_tx);
                Box::pin(async move {
                    if let Some(tx) = tx_slot.lock().await.take() {
                        let _ = tx.send(());
                    }
                    std::future::pending::<()>().await;
                    Ok(json!({}))
                })
            }),
        )
        .expect("register slow tool");

    let handle = start_mcp_server(
        McpConfig::new(rt.dir.0.clone()),
        Arc::new(registry),
        rt.writer,
        rt.events,
        rt.caps,
    )
    .await
    .expect("start mcp server");
    let manifest: SessionManifest =
        serde_json::from_str(&fs::read_to_string(handle.manifest_path()).expect("read manifest"))
            .expect("parse manifest");

    let addr = handle.addr();
    let token = manifest.token.clone();
    let call_task = tokio::spawn(async move {
        post_mcp(
            addr,
            &token,
            &json!({
                "jsonrpc": "2.0",
                "id": 99,
                "method": "tools/call",
                "params": { "name": "slow_tool", "arguments": {} }
            }),
        )
        .await
    });

    tokio::time::timeout(Duration::from_secs(2), started_rx)
        .await
        .expect("slow tool started timeout")
        .expect("slow tool started");

    handle.cancel_in_flight();

    let (status, resp) = tokio::time::timeout(Duration::from_secs(2), call_task)
        .await
        .expect("cancel completion timeout")
        .expect("join call task");
    assert_eq!(status, 200);
    assert_eq!(resp["error"]["data"]["code"], "CANCELLED");

    // Subsequent request works after Stop Agent cancellation
    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({"jsonrpc": "2.0", "id": 100, "method": "ping"}),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(resp["result"], json!({}));

    handle.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_tool_calls_complete_with_ordered_events() {
    let (rt, registry) = build_test_runtime("concurrent");
    let mut sub = rt.events.subscribe();

    let handle = start_mcp_server(
        McpConfig::new(rt.dir.0.clone()),
        Arc::new(registry),
        rt.writer,
        rt.events,
        rt.caps,
    )
    .await
    .expect("start mcp server");
    let manifest: SessionManifest =
        serde_json::from_str(&fs::read_to_string(handle.manifest_path()).expect("read manifest"))
            .expect("parse manifest");

    let mut tasks = Vec::new();
    for i in 0..8 {
        let addr = handle.addr();
        let token = manifest.token.clone();
        tasks.push(tokio::spawn(async move {
            post_mcp(
                addr,
                &token,
                &json!({
                    "jsonrpc": "2.0",
                    "id": i,
                    "method": "tools/call",
                    "params": {
                        "name": "agent_focus",
                        "arguments": {
                            "project_id": "proj-c",
                            "entity_type": "trainer",
                            "entity_id": format!("t-{i}"),
                            "summary": "concurrent"
                        }
                    }
                }),
            )
            .await
        }));
    }

    for task in tasks {
        let (status, resp) = task.await.expect("join task");
        assert_eq!(status, 200);
        assert_eq!(resp["result"]["isError"], false);
    }

    let mut last_seq = 0;
    for _ in 0..8 {
        let ev = tokio::time::timeout(Duration::from_secs(2), sub.recv())
            .await
            .expect("event timeout")
            .expect("event recv");
        assert!(ev.seq > last_seq);
        last_seq = ev.seq;
    }

    handle.shutdown().await;
}

#[tokio::test]
async fn mcp_accepts_standard_meta_field_while_rejecting_unknown_fields() {
    let (rt, registry) = build_test_runtime("meta");
    let handle = start_mcp_server(
        McpConfig::new(rt.dir.0.clone()),
        Arc::new(registry),
        rt.writer,
        rt.events,
        rt.caps,
    )
    .await
    .expect("start mcp server");
    let manifest: SessionManifest =
        serde_json::from_str(&fs::read_to_string(handle.manifest_path()).expect("read manifest"))
            .expect("parse manifest");

    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": { "name": "agy", "version": "1.0" },
                "_meta": { "progressToken": "init-1" }
            }
        }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(resp["result"]["protocolVersion"], MCP_PROTOCOL_VERSION);

    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list",
            "params": { "_meta": { "progressToken": "list-1" } }
        }),
    )
    .await;
    assert_eq!(status, 200);
    assert!(resp["result"]["tools"].is_array());

    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "agent_focus",
                "arguments": {
                    "project_id": "proj-meta",
                    "entity_type": "trainer",
                    "entity_id": "t-1",
                    "summary": "checking _meta"
                },
                "_meta": { "progressToken": "call-1" }
            }
        }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(resp["result"]["isError"], false);

    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "agent_focus",
                "arguments": {},
                "_meta": { "progressToken": "call-2" },
                "unexpected": true
            }
        }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(resp["error"]["code"], -32602);

    handle.shutdown().await;
}

#[tokio::test]
async fn shutdown_now_cleans_up_manifest_synchronously_without_dropping_handle() {
    let (rt, registry) = build_test_runtime("shutdown-now");
    let handle = start_mcp_server(
        McpConfig::new(rt.dir.0.clone()),
        Arc::new(registry),
        rt.writer,
        rt.events,
        rt.caps,
    )
    .await
    .expect("start mcp server");

    let path = handle.manifest_path().to_path_buf();
    assert!(path.exists());

    // Simulates Tauri RunEvent::Exit where std::process::exit skips Drop on managed state.
    handle.shutdown_now();
    assert!(
        !path.exists(),
        "shutdown_now must remove manifest synchronously before process exit"
    );
    handle.shutdown_now();
    drop(handle);
}

#[tokio::test]
async fn mcp_accepts_batched_requests_and_notification_only_batches() {
    let (rt, registry) = build_test_runtime("batch");
    let handle = start_mcp_server(
        McpConfig::new(rt.dir.0.clone()),
        Arc::new(registry),
        rt.writer,
        rt.events,
        rt.caps,
    )
    .await
    .expect("start mcp server");
    let manifest: SessionManifest =
        serde_json::from_str(&fs::read_to_string(handle.manifest_path()).expect("read manifest"))
            .expect("parse manifest");

    // Mixed batch: 2 requests + 1 notification -> 200 with array of 2 responses
    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!([
            { "jsonrpc": "2.0", "id": 1, "method": "ping" },
            { "jsonrpc": "2.0", "method": "notifications/initialized" },
            {
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "agent_focus",
                    "arguments": {
                        "project_id": "proj-b",
                        "entity_type": "trainer",
                        "entity_id": "t-1",
                        "summary": "batch test"
                    }
                }
            }
        ]),
    )
    .await;
    assert_eq!(status, 200);
    let items = resp.as_array().expect("batch response array");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["id"], 1);
    assert_eq!(items[0]["result"], json!({}));
    assert_eq!(items[1]["id"], 2);
    assert_eq!(items[1]["result"]["isError"], false);

    // Notification-only batch -> 202 Accepted with empty body
    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!([{ "jsonrpc": "2.0", "method": "notifications/initialized" }]),
    )
    .await;
    assert_eq!(status, 202);
    assert_eq!(resp, Value::Null);

    // Empty batch -> 400 Invalid Request
    let (status, resp) = post_mcp(handle.addr(), &manifest.token, &json!([])).await;
    assert_eq!(status, 400);
    assert_eq!(resp["error"]["code"], -32600);

    handle.shutdown().await;
}

#[tokio::test]
async fn mcp_returns_domain_failures_as_tool_error_results() {
    let (rt, registry) = build_test_runtime("domain-err");
    let rom = build_homebrew_rom();
    rt.writer
        .create_project("proj-d", "Homebrew", &rom)
        .await
        .expect("create project");

    let handle = start_mcp_server(
        McpConfig::new(rt.dir.0.clone()),
        Arc::new(registry),
        rt.writer,
        rt.events,
        rt.caps,
    )
    .await
    .expect("start mcp server");
    let manifest: SessionManifest =
        serde_json::from_str(&fs::read_to_string(handle.manifest_path()).expect("read manifest"))
            .expect("parse manifest");

    // Missing project -> tool result with isError: true and structured NOT_FOUND payload
    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "changes_propose",
                "arguments": {
                    "id": "p-missing",
                    "project_id": "does-not-exist",
                    "request_id": "req-missing",
                    "expected_revision": 0,
                    "what_changes": "Something in the test game changes",
                    "patches": [{"name": "Test part", "offset": 0, "bytes": [1] }]
                }
            }
        }),
    )
    .await;
    assert_eq!(status, 200);
    assert!(resp.get("error").is_none());
    assert_eq!(resp["result"]["isError"], true);
    let err_json: Value = serde_json::from_str(
        resp["result"]["content"][0]["text"]
            .as_str()
            .expect("error text"),
    )
    .expect("parse structured error payload");
    assert_eq!(err_json["code"], "NOT_FOUND");

    // A place outside the game -> tool result with isError: true and a sentence to act on
    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "changes_propose",
                "arguments": {
                    "id": "p-outside",
                    "project_id": "proj-d",
                    "request_id": "req-outside",
                    "expected_revision": 0,
                    "what_changes": "Something in the test game changes",
                    "patches": [{"name": "Test part", "offset": 0x0100_0000, "bytes": [1] }]
                }
            }
        }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(resp["result"]["isError"], true);
    let text = resp["result"]["content"][0]["text"].as_str();
    let err_json: Value = serde_json::from_str(text.expect("error text")).expect("payload");
    assert_eq!(err_json["code"], "INVALID_PARAMS");
    let message = err_json["message"].as_str().expect("message");
    assert!(
        message.starts_with("The change at 0x01000000 goes past the end of the game, which is"),
        "{message}"
    );

    // Non-existent target_revision on revert -> tool result with isError: true and NOT_FOUND
    let (status, resp) = post_mcp(
        handle.addr(),
        &manifest.token,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "changes_revert_propose",
                "arguments": {
                    "id": "p-bad-rev",
                    "project_id": "proj-d",
                    "request_id": "req-bad-rev",
                    "target_revision": 99,
                    "expected_revision": 0
                }
            }
        }),
    )
    .await;
    assert_eq!(status, 200);
    assert!(resp.get("error").is_none());
    assert_eq!(resp["result"]["isError"], true);
    let err_json: Value = serde_json::from_str(
        resp["result"]["content"][0]["text"]
            .as_str()
            .expect("error text"),
    )
    .expect("parse structured error payload");
    assert_eq!(err_json["code"], "NOT_FOUND");

    handle.shutdown().await;
}

#[tokio::test]
async fn connection_details_reach_the_live_endpoint_without_carrying_the_token() {
    let (rt, registry) = build_test_runtime("connection");
    let bin_dir = rt.dir.0.join("bin");
    fs::create_dir_all(&bin_dir).expect("create bin dir");
    let handle = start_mcp_server(
        McpConfig::new(rt.dir.0.clone()),
        Arc::new(registry),
        rt.writer,
        rt.events,
        rt.caps,
    )
    .await
    .expect("start mcp server");

    let info = serde_json::to_value(handle.connection(&bin_dir)).expect("serialize connection");
    assert_eq!(
        info,
        json!({
            "url": format!("http://127.0.0.1:{}/mcp", handle.port()),
            "manifest_path": handle.manifest_path().to_str(),
            "shim_path": null,
        })
    );
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    let (status, _) = post_mcp(handle.addr(), handle.session_token(), &ping).await;
    assert_eq!(status, 200);

    let shim = bin_dir.join(format!("mcp-stdio-shim{}", std::env::consts::EXE_SUFFIX));
    fs::write(&shim, b"").expect("write shim");
    assert_eq!(
        handle.connection(&bin_dir).shim_path.as_deref(),
        shim.to_str()
    );
}

/// The lamp game open in Cartridge, with an agent connected over HTTP.
struct LampStudio {
    handle: McpServerHandle,
    token: String,
    registry: Arc<CommandRegistry>,
    person: CommandContext,
    _dir: TempDir,
}

impl LampStudio {
    async fn open(tag: &str) -> Self {
        Self::with_rom(tag, &lamp_rom()).await
    }

    async fn with_rom(tag: &str, rom: &[u8]) -> Self {
        Self::with_game(tag, Arc::new(LampAdapter::new()), rom).await
    }

    async fn with_game(tag: &str, game: Arc<dyn GameAdapter>, rom: &[u8]) -> Self {
        let (rt, registry) = build_runtime_for(tag, game);
        rt.writer
            .create_project("p1", "Lamps", rom)
            .await
            .expect("create project");
        let registry = Arc::new(registry);
        let person = CommandContext {
            caller: CallerKind::Ui,
            active_capabilities: BTreeSet::new(),
            writer: rt.writer.clone(),
            events: rt.events.clone(),
        };
        let handle = start_mcp_server(
            McpConfig::new(rt.dir.0.clone()),
            Arc::clone(&registry),
            rt.writer,
            rt.events,
            rt.caps,
        )
        .await
        .expect("start mcp server");
        let manifest = fs::read_to_string(handle.manifest_path()).expect("read manifest");
        let manifest: SessionManifest = serde_json::from_str(&manifest).expect("parse manifest");
        Self {
            handle,
            token: manifest.token.clone(),
            registry,
            person,
            _dir: rt.dir,
        }
    }

    async fn request(&self, method: &str, params: Value) -> Value {
        let payload = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let (status, answer) = post_mcp(self.handle.addr(), &self.token, &payload).await;
        assert_eq!(status, 200);
        assert_eq!(answer["error"], Value::Null, "{method}");
        answer["result"].clone()
    }

    /// Whether the tool failed, and what the agent reads.
    async fn call(&self, tool: &str, arguments: Value) -> (bool, Value) {
        let params = json!({"name": tool, "arguments": arguments});
        let result = self.request("tools/call", params).await;
        let text = result["content"][0]["text"].as_str().expect("text");
        let failed = result["isError"].as_bool().expect("isError");
        (failed, serde_json::from_str(text).expect("JSON text"))
    }

    async fn read(&self, tool: &str, arguments: Value) -> Value {
        let (failed, answer) = self.call(tool, arguments).await;
        assert!(!failed, "{tool}: {answer}");
        answer
    }
}

#[tokio::test]
async fn an_agent_can_take_a_record_change_from_lookup_to_suggestion() {
    let studio = LampStudio::open("lookup-to-suggestion").await;

    let schemas = studio
        .read("entity_schemas", json!({"project_id": "p1"}))
        .await;
    let schema = &schemas["schemas"][0];
    let field = &schema["fields"][0];
    let list = &field["display"]["names"];
    let names = studio
        .read("entity_names", json!({"project_id": "p1", "list": list}))
        .await;
    let names = names["names"].as_array().expect("names");
    let bright = names.iter().find(|n| n["name"] == "Bright");
    let bright = &bright.expect("Bright")["value"];

    let search = json!({"project_id": "p1", "schema_id": schema["id"], "query": "tower"});
    let found = studio.read("entity_search", search).await;
    let lamp = &found["items"][0]["id"];
    let get = json!({"project_id": "p1", "schema_id": schema["id"], "entity_id": lamp});
    let record = studio.read("entity_get", get.clone()).await;
    assert_eq!(record["record"]["fields"]["glow"]["value"], 2);

    let mut fields = json!({"glow": record["record"]["fields"]["glow"]});
    fields["glow"]["value"] = bright.clone();
    let edit = json!({"schema_id": schema["id"], "entity_id": lamp, "fields": fields});
    let preview = studio
        .read(
            "change_preview",
            json!({"project_id": "p1", "edits": [edit]}),
        )
        .await;
    let glow = |side: &str| &preview["records"][0][side]["record"]["fields"]["glow"]["value"];
    assert_eq!((glow("before"), glow("after")), (&json!(2), &json!(3)));
    // It has no text field of its own to be named by.
    assert_eq!(preview["records"][0]["label"], "Tower lamp");
    let ids = json!({"project_id": "p1", "schema_id": schema["id"], "entity_ids": ["1", "0"]});
    let batch = studio.read("entity_get_batch", ids).await;
    assert_eq!(batch["labels"], json!(["Tower lamp", "Gate lamp"]));

    let suggestion = json!({
        "project_id": "p1", "request_id": "brighten", "expected_revision": record["rev"],
        "schema_id": schema["id"], "entity_id": lamp, "fields": fields
    });
    let suggestion = studio.read("entity_propose", suggestion).await;
    let target = json!({"project_id": "p1", "proposal_id": suggestion["id"]});
    let pending = studio.read("proposal_get", target.clone()).await;
    assert_eq!(pending["status"], "pending");

    studio
        .registry
        .dispatch("changes_commit", target.clone(), &studio.person)
        .await
        .expect("the person approves");
    let approved = studio.read("proposal_get", target).await;
    assert_eq!(approved["status"], "committed");
    let record = studio.read("entity_get", get).await;
    assert_eq!(record["rev"], 1);
    assert_eq!(record["record"]["fields"]["glow"]["value"], 3);
}

#[tokio::test]
async fn a_refused_edit_comes_back_as_a_readable_tool_result() {
    let studio = LampStudio::open("refused").await;
    let suggest = |lamp: &str, glow: u8, rev: i64| {
        json!({
            "project_id": "p1", "request_id": "r1", "expected_revision": rev, "schema_id": "lamps",
            "entity_id": lamp, "fields": {"glow": {"kind": "u8", "value": glow}}
        })
    };
    let preview = |lamp: &str, glow: u8| {
        let fields = json!({"glow": {"kind": "u8", "value": glow}});
        let edit = json!({"schema_id": "lamps", "entity_id": lamp, "fields": fields});
        json!({"project_id": "p1", "edits": [edit]})
    };
    // A preview answers for each record, so a refused value is that record's answer.
    let shown = studio.read("change_preview", preview("0", 9)).await;
    assert_eq!(shown["records"][0]["error"], "Glow: must be 0 to 3");
    assert_eq!(shown["records"][0]["after"], Value::Null);

    let missing = json!({"project_id": "p1", "schema_id": "lamps", "entity_id": "99999"});
    for (tool, arguments, code, reason) in [
        (
            "entity_propose",
            suggest("0", 9, 0),
            "INVALID_PARAMS",
            "Glow: must be 0 to 3",
        ),
        (
            "change_preview",
            preview("99", 3),
            "INVALID_PARAMS",
            "There is no record 99 in Lamps",
        ),
        (
            "entity_batch_propose",
            json!({
                "project_id": "p1", "request_id": "r1", "expected_revision": 0,
                "edits": preview("0", 9)["edits"]
            }),
            "INVALID_PARAMS",
            "Gate lamp: Glow: must be 0 to 3",
        ),
        (
            "entity_get",
            missing,
            "INVALID_PARAMS",
            "There is no record 99999 in Lamps",
        ),
        (
            "entity_propose",
            suggest("0", 3, 7),
            "REVISION_CONFLICT",
            "Expected version 7, but the current version is 0. Read the project again, then retry.",
        ),
    ] {
        let (failed, answer) = studio.call(tool, arguments).await;
        assert!(failed, "{tool}: {answer}");
        assert_eq!(answer["code"], code);
        assert_eq!(answer["message"], reason);
    }
    studio.read("entity_propose", suggest("0", 3, 0)).await;
    let (failed, answer) = studio.call("entity_propose", suggest("1", 3, 0)).await;
    assert!(failed, "{answer}");
    assert_eq!(answer["code"], "INVALID_PARAMS");
    let reused = "request_id was already used for another suggestion. Use a new one.";
    assert_eq!(answer["message"], reused);
    let project = studio
        .read("project_get", json!({"project_id": "p1"}))
        .await;
    assert_eq!(project["project"]["head_rev"], 0);
}

#[tokio::test]
async fn an_agent_can_tell_choices_with_one_name_apart() {
    let studio = LampStudio::with_game("names", Arc::new(GuildAdapter::new()), &guild_rom()).await;
    let one = json!({"project_id": "p1", "schema_id": "people", "entity_id": "0"});
    let trade = |value: u8| json!({"trade": {"kind": "u8", "value": value}});

    let list = json!({"project_id": "p1", "list": "trades"});
    let list = studio.read("entity_names", list).await;
    let listed = list["names"].as_array().expect("names").iter();
    let listed: Vec<_> = listed.map(|entry| &entry["name"]).collect();
    assert_eq!(listed, ["Courier (0)", "Mason", "Courier (2)", "Diver"]);

    // Every other way to read the record uses the same names as the list.
    assert_eq!(
        studio.read("entity_get", one).await["names"]["trade"],
        "Courier (0)"
    );
    let several = json!({"project_id": "p1", "schema_id": "people", "entity_ids": ["0"]});
    let several = studio.read("entity_get_batch", several).await;
    assert_eq!(several["names"][0]["trade"], "Courier (0)");
    for (value, name) in [(1, "Mason"), (2, "Courier (2)")] {
        let edit = json!({"schema_id": "people", "entity_id": "0", "fields": trade(value)});
        let asked = json!({"project_id": "p1", "edits": [edit]});
        let shown = studio.read("change_preview", asked).await["records"][0].clone();
        assert_eq!(shown["before"]["names"]["trade"], "Courier (0)");
        assert_eq!(shown["after"]["names"]["trade"], name);
        // The result's own words tell them apart too.
        let trade = &shown["after"]["outcome"]["main"]["details"][0];
        assert_eq!(
            (&trade["label"], &trade["text"]),
            (&json!("Trade"), &json!(name))
        );
    }
}

/// The guild's own code checks no limits, so only Cartridge can refuse these.
#[tokio::test]
async fn an_agent_comparing_versions_reads_the_names_of_what_changed() {
    let game = Arc::new(GuildAdapter::new());
    let studio = LampStudio::with_game("compare", game, &guild_rom()).await;
    let edit = json!({
        "project_id": "p1", "request_id": "r1", "expected_revision": 0,
        "schema_id": "people", "entity_id": "0",
        "fields": {"trade": {"kind": "u8", "value": 2}, "pace": {"kind": "i8", "value": -7}}
    });
    let suggestion = studio.read("entity_propose", edit).await;
    let approve = json!({"project_id": "p1", "proposal_id": suggestion["id"]});
    let commands = &studio.registry;
    let approved = commands.dispatch("changes_commit", approve, &studio.person);
    approved.await.expect("the person approves");

    let versions = json!({"project_id": "p1", "from_rev": 0, "to_rev": 1});
    let compared = studio.read("rom_diff", versions).await;
    let person = json!({
        "schema_id": "people", "entity_id": "0", "entity_label": "Tamsin Vole"
    });
    let change = |more: Value| {
        let mut change = person.clone();
        for (key, value) in more.as_object().expect("object") {
            change[key] = value.clone();
        }
        change
    };
    assert_eq!(
        compared["fields"]["changes"],
        json!([
            change(json!({
                "field": "trade", "field_label": "Trade", "offset": 0xC0,
                "before": {"kind": "u8", "value": 0}, "before_name": "Courier (0)",
                "after": {"kind": "u8", "value": 2}, "after_name": "Courier (2)"
            })),
            change(json!({
                "field": "pace", "field_label": "Pace bonus", "offset": 0xC4,
                "before": {"kind": "i8", "value": -5}, "after": {"kind": "i8", "value": -7}
            }))
        ])
    );
}

#[tokio::test]
async fn an_agent_is_held_to_each_values_limits() {
    let mut rom = guild_rom();
    let calm_at = 0xC7;
    rom[calm_at] = 50; // Past its limit of 20 from the start.
    let studio = LampStudio::with_game("limits", Arc::new(GuildAdapter::new()), &rom).await;
    let params = |fields: &Value| {
        json!({
            "project_id": "p1", "request_id": "r1", "expected_revision": 0,
            "schema_id": "people", "entity_id": "0", "fields": fields
        })
    };
    let edits =
        |fields: &Value| json!([{"schema_id": "people", "entity_id": "0", "fields": fields}]);
    let preview = async |fields: &Value| {
        let asked = json!({"project_id": "p1", "edits": edits(fields)});
        studio.read("change_preview", asked).await["records"][0].clone()
    };
    for (field, kind, value, reason) in [
        ("pace", "i8", 21, "Pace bonus: must be -20 to 20"),
        ("pace", "i8", -21, "Pace bonus: must be -20 to 20"),
        ("coins", "i16", -501, "Coins: must be -500 to 500"),
        ("trade", "u8", 4, "Trade: must be 0 to 3"),
        ("calm", "i8", 51, "Calm bonus: must be -20 to 20"),
        // This record's own limit, which its trade sets.
        ("heft", "i8", 5, "Heft bonus: Couriers travel light"),
        ("heft", "i8", -21, "Heft bonus: must be -20 to 4"),
    ] {
        let fields = json!({field: {"kind": kind, "value": value}});
        let shown = preview(&fields).await;
        assert_eq!(
            (&shown["error"], &shown["after"]),
            (&json!(reason), &Value::Null)
        );
        let (failed, answer) = studio.call("entity_propose", params(&fields)).await;
        assert!(failed, "{answer}");
        assert_eq!(answer["message"], reason);
        let batch = json!({
            "project_id": "p1", "request_id": "r1", "expected_revision": 0, "edits": edits(&fields)
        });
        let (failed, answer) = studio.call("entity_batch_propose", batch).await;
        assert!(failed, "{answer}");
        assert_eq!(answer["message"], format!("Tamsin Vole: {reason}"));
    }
    // What the game already holds is never an error, so the rest can still change.
    let fields = json!({
        "calm": {"kind": "i8", "value": 50}, "pace": {"kind": "i8", "value": -20}
    });
    assert_eq!(preview(&fields).await["error"], Value::Null);
    studio.read("entity_propose", params(&fields)).await;
}

#[tokio::test]
async fn a_game_cartridge_does_not_know_says_what_still_works() {
    let studio = LampStudio::with_rom("unknown-game", &build_homebrew_rom()).await;
    let one = json!({"schema_id": "lamps", "entity_id": "0"});
    let edit = json!({
        "schema_id": "lamps", "entity_id": "0", "fields": {"glow": {"kind": "u8", "value": 3}}
    });
    let with = |more: Value| {
        let mut all = json!({"project_id": "p1"});
        for (key, value) in more.as_object().expect("object") {
            all[key] = value.clone();
        }
        all
    };
    for (tool, arguments) in [
        ("entity_schemas", json!({})),
        ("entity_names", json!({"list": "glows"})),
        (
            "entity_search",
            json!({"schema_id": "lamps", "query": "gate"}),
        ),
        ("entity_get", one),
        ("change_preview", json!({"edits": [edit]})),
        (
            "entity_batch_propose",
            json!({"request_id": "r1", "expected_revision": 0, "edits": [edit]}),
        ),
    ] {
        let (failed, answer) = studio.call(tool, with(arguments)).await;
        assert!(failed, "{tool}: {answer}");
        assert_eq!(answer["code"], "CAPABILITY_DENIED", "{tool}");
        assert_eq!(
            answer["message"],
            "Cartridge doesn't know this game yet. Read its bytes with rom_read_region and suggest changes with changes_propose. Before suggesting a change, say what each part is. If you aren't sure, say so and don't suggest it.",
            "{tool}"
        );
    }

    let bytes = with(json!({"offset": 0xC0, "len": 2}));
    studio.read("rom_read_region", bytes).await;
    let change = json!({
        "id": "b1", "request_id": "r2", "expected_revision": 0,
        "what_changes": "Something in the test game changes",
        "patches": [{"name": "Test part", "offset": 0xC0, "bytes": [7, 8]}]
    });
    let suggestion = studio.read("changes_propose", with(change)).await;
    assert_eq!(suggestion["status"], "pending");
}

#[tokio::test]
async fn an_agent_says_what_new_bytes_change_and_leaves_records_to_entity_propose() {
    let studio = LampStudio::open("bytes-in-words").await;
    let suggest = |id: &str, offset: usize| {
        json!({
            "id": id, "project_id": "p1", "request_id": id, "expected_revision": 0,
            "what_changes": "The gate opens sooner",
            "patches": [{"name": "Gate timer", "offset": offset, "bytes": [3], "number": true}]
        })
    };
    let (failed, answer) = studio.call("changes_propose", suggest("lamp", 0xC0)).await;
    assert!(failed, "{answer}");
    assert_eq!(answer["code"], "INVALID_PARAMS");
    assert_eq!(
        answer["message"],
        "This changes Glow on Gate lamp. Suggest it with entity_propose, so the person sees it before and after."
    );
    let mut bare = suggest("bare", 0xD0);
    bare.as_object_mut().expect("object").remove("what_changes");
    let (failed, answer) = studio.call("changes_propose", bare).await;
    assert!(failed, "{answer}");
    let message = answer["message"].as_str().expect("message");
    assert!(
        message.starts_with("what_changes can't be empty."),
        "{message}"
    );
    let changed = |path: &str, value: Value| {
        let mut params = suggest("trick", 0xC0);
        *params.pointer_mut(path).expect(path) = value;
        params
    };
    for (params, code, start) in [
        (
            changed("/expected_revision", json!(1)),
            "REVISION_CONFLICT",
            "Expected version 1, but the current version is 0.",
        ),
        (
            changed("/patches/0/name", json!("Gate timer 9 \u{2192} 3")),
            "INVALID_PARAMS",
            "Patch 1: name can't have an arrow in it.",
        ),
        (
            changed("/what_changes", json!("\u{200B}")),
            "INVALID_PARAMS",
            "what_changes can't be empty.",
        ),
        (
            changed("/what_changes", json!("The gate \u{202E}opens")),
            "INVALID_PARAMS",
            "what_changes has a hidden character that changes the direction of text.",
        ),
    ] {
        let (failed, answer) = studio.call("changes_propose", params).await;
        assert!(failed, "{answer}");
        assert_eq!(answer["code"], code);
        let message = answer["message"].as_str().expect("message");
        assert!(message.starts_with(start), "{message}");
    }

    let suggestion = studio.read("changes_propose", suggest("gate", 0xD0)).await;
    assert_eq!(suggestion["status"], "pending");
    let one = json!({"project_id": "p1", "proposal_id": "gate"});
    let detail = studio.read("proposal_get", one).await;
    assert_eq!(
        detail["patch_summary"]["what_changes"],
        "The gate opens sooner"
    );
}

#[tokio::test]
async fn tools_list_covers_every_record_control() {
    let studio = LampStudio::open("record-controls").await;
    let list = studio.request("tools/list", json!({})).await;
    let tools = list["tools"].as_array().expect("tools");
    let names: BTreeSet<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    for tool in [
        "project_get",
        "project_capabilities",
        "entity_schemas",
        "entity_names",
        "entity_search",
        "entity_get",
        "change_preview",
        "entity_propose",
        "entity_batch_propose",
        "proposal_list",
        "proposal_get",
        "agent_focus",
        "ui_navigate",
    ] {
        assert!(names.contains(tool), "missing {tool}");
    }
    let decides = |name: &&&str| {
        ["approve", "reject", "commit"]
            .iter()
            .any(|word| name.contains(word))
    };
    assert_eq!(names.iter().find(decides), None);

    let tool = |name: &str| tools.iter().find(|t| t["name"] == name).expect("listed");
    let fields = |name: &str, path: &str| {
        let schema = tool(name)["inputSchema"].pointer(path);
        schema.expect("fields")["description"].clone()
    };
    let in_edits = "/properties/edits/items/properties/fields";
    for (name, path) in [
        ("change_preview", in_edits),
        ("entity_propose", "/properties/fields"),
        ("entity_batch_propose", in_edits),
    ] {
        let text = fields(name, path);
        let text = text.as_str().unwrap_or_default();
        assert!(text.contains("as entity_get returns"), "{name}: {text}");
        assert!(
            text.contains(r#"{"kind":"u8","value":30}"#),
            "{name}: {text}"
        );
    }
    let replacing = tools.iter().filter(|t| {
        let old = &t["inputSchema"]["properties"]["replaces"];
        old["type"] == "string"
    });
    let replacing: BTreeSet<_> = replacing.filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(
        replacing,
        BTreeSet::from(["entity_propose", "entity_batch_propose"])
    );
    let bytes = tool("changes_propose")["description"].as_str();
    let bytes = bytes.expect("description");
    assert!(bytes.contains("no record covers"), "{bytes}");
    assert!(bytes.contains("approve"), "{bytes}");
    assert!(
        bytes.contains("Talk about what changes in the game, not bytes or addresses."),
        "{bytes}"
    );
    let bytes = &tool("changes_propose")["inputSchema"];
    let required = |schema: &Value, field: &str| {
        let required = schema["required"].as_array().expect("required");
        required.contains(&json!(field))
    };
    let patch = &bytes["properties"]["patches"]["items"];
    assert!(required(bytes, "what_changes") && required(patch, "name"));
    assert!(!required(patch, "number") && !required(patch, "can_be_negative"));
    for (field, says) in [
        (
            &bytes["properties"]["what_changes"],
            "No addresses or bytes.",
        ),
        (&patch["properties"]["name"], "'Lives at the start'"),
        (&patch["properties"]["number"], "more than one thing"),
        (&patch["properties"]["can_be_negative"], "can go below zero"),
    ] {
        let text = field["description"].as_str().unwrap_or_default();
        assert!(text.contains(says), "{text}");
    }
    for name in ["agent_focus", "ui_navigate"] {
        let text = tool(name)["description"].as_str().unwrap_or_default();
        for limit in [
            "Follow agent",
            "wide window",
            "unsaved edits",
            "keyboard",
            "another window",
            "moved the open map",
            "pointer over the map panel",
            "never changes who they picked",
        ] {
            assert!(
                text.contains(limit),
                "{name} should mention {limit}: {text}"
            );
        }
    }
}

#[tokio::test]
async fn an_outside_agent_can_replace_its_waiting_suggestion() {
    let studio = LampStudio::open("replaces").await;
    let edit = |glow: u8| json!({"schema_id": "lamps", "entity_id": "0", "fields": {"glow": {"kind": "u8", "value": glow}}});
    let mut first = edit(3);
    first["project_id"] = json!("p1");
    first["request_id"] = json!("r1");
    first["expected_revision"] = json!(0);
    let first = studio.read("entity_propose", first).await;
    let second = json!({
        "project_id": "p1", "request_id": "r2", "expected_revision": 0,
        "edits": [edit(2)], "replaces": first["id"]
    });
    let second = studio.read("entity_batch_propose", second).await;

    let mut third = edit(3);
    third["project_id"] = json!("p1");
    third["request_id"] = json!("r3");
    third["expected_revision"] = json!(0);
    third["replaces"] = first["id"].clone();
    let (failed, answer) = studio.call("entity_propose", third).await;
    assert!(failed, "{answer}");
    assert_eq!(answer["code"], "PROPOSAL_CONSUMED");
    assert_eq!(
        answer["message"],
        "The suggestion in replaces was already replaced by prop-2-p1-r2, so nothing was suggested. That one is undecided, so put its id in replaces instead."
    );

    let target = json!({"project_id": "p1", "proposal_id": first["id"]});
    let old = studio.read("proposal_get", target).await;
    let new = second["id"].as_str().expect("id");
    assert_eq!(old["reject_reason"], format!("replaced_by:{new}"));
}

/// The lamp game, with records to read but not to change.
struct SealedLamps(LampAdapter);

impl GameAdapter for SealedLamps {
    fn match_rom(&self, header: &RomHeader, rom: &[u8]) -> ProfileMatch {
        let mut found = self.0.match_rom(header, rom);
        if let ProfileMatch::Matched { capabilities, .. } = &mut found {
            for cap in capabilities {
                if cap.kind == CapabilityKind::EntityEdit {
                    cap.available = false;
                    cap.reason = Some("the lamps are sealed".into());
                }
            }
        }
        found
    }

    fn schemas(&self) -> &[EntitySchema] {
        self.0.schemas()
    }

    fn list_entities(&self, rom: &[u8], kind: &str) -> Result<Vec<EntitySummary>, AdapterError> {
        self.0.list_entities(rom, kind)
    }

    fn read_entity(
        &self,
        rom: &[u8],
        kind: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError> {
        self.0.read_entity(rom, kind, id)
    }

    fn stage_edit(&self, rom: &[u8], edit: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        self.0.stage_edit(rom, edit)
    }
}

#[tokio::test]
async fn an_agent_is_not_told_to_get_around_records_that_are_read_only() {
    let game = Arc::new(SealedLamps(LampAdapter::new()));
    let studio = LampStudio::with_game("sealed", game, &lamp_rom()).await;
    let one = json!({"project_id": "p1", "schema_id": "lamps", "entity_id": "0"});
    studio.read("entity_get", one).await;

    let edit = json!({
        "schema_id": "lamps", "entity_id": "0", "fields": {"glow": {"kind": "u8", "value": 3}}
    });
    let mut single = edit.clone();
    single["project_id"] = json!("p1");
    single["request_id"] = json!("r1");
    single["expected_revision"] = json!(0);
    let batch = json!({
        "project_id": "p1", "request_id": "r2", "expected_revision": 0, "edits": [edit]
    });
    for (tool, arguments) in [("entity_propose", single), ("entity_batch_propose", batch)] {
        let (failed, answer) = studio.call(tool, arguments).await;
        assert!(failed, "{tool}: {answer}");
        assert_eq!(answer["code"], "CAPABILITY_DENIED", "{tool}");
        assert_eq!(
            answer["message"], "These records can't be changed: the lamps are sealed",
            "{tool}"
        );
    }

    // Nothing better can say it, so the bytes may.
    let change = json!({
        "id": "b1", "project_id": "p1", "request_id": "r3", "expected_revision": 0,
        "what_changes": "The gate lamp glows brightly",
        "patches": [{"name": "Gate lamp", "offset": 0xC0, "bytes": [3], "number": true}]
    });
    let suggestion = studio.read("changes_propose", change).await;
    assert_eq!(suggestion["status"], "pending");
}

/// Projects p1 and p2 open in Cartridge, with tools and a clock that a test can hold.
struct ChatStudio {
    handle: McpServerHandle,
    outside_token: String,
    registry: Arc<CommandRegistry>,
    writer: ProjectWriter,
    events: broadcast::Receiver<StudioEvent>,
    /// One message for each `slow_tool` call that began.
    slow_began: mpsc::UnboundedReceiver<()>,
    finish_slow: Arc<Semaphore>,
    hold_next_save: Arc<AtomicBool>,
    save_held: mpsc::UnboundedReceiver<()>,
    finish_save: sync_mpsc::Sender<()>,
    _dir: TempDir,
}

fn test_tool(name: &str, risk: RiskLevel) -> CommandMeta {
    CommandMeta {
        name: name.into(),
        description: "A tool for tests".into(),
        risk,
        required_capabilities: vec![],
        input_schema: json!({"type": "object"}),
    }
}

impl ChatStudio {
    async fn open(tag: &str) -> Self {
        Self::with_timeout(tag, Duration::from_secs(30)).await
    }

    async fn with_timeout(tag: &str, call_timeout: Duration) -> Self {
        let (rt, mut registry) = build_runtime_for(tag, Arc::new(LampAdapter::new()));
        let store = ProjectStore::open_unchecked(&rt.dir.0).expect("open store");
        let hold_next_save = Arc::new(AtomicBool::new(false));
        let (held_tx, save_held) = mpsc::unbounded_channel();
        let (finish_save, finish_rx) = sync_mpsc::channel();
        let (hold, finish_rx) = (
            Arc::clone(&hold_next_save),
            std::sync::Mutex::new(finish_rx),
        );
        // Checkpoints read the clock while they are saved, so holding it holds the save.
        let clock: Clock = Arc::new(move || {
            if hold.swap(false, Ordering::SeqCst) {
                held_tx.send(()).expect("report the held save");
                finish_rx.lock().expect("lock").recv().expect("finish");
            }
            1_000
        });
        let writer =
            ProjectWriter::spawn_with_clock(store, rt.events.clone(), clock).expect("spawn writer");
        for id in ["p1", "p2"] {
            writer
                .create_project(id, "Lamps", &lamp_rom())
                .await
                .expect("create project");
        }

        let (began, slow_began) = mpsc::unbounded_channel();
        let finish_slow = Arc::new(Semaphore::new(0));
        let finish = Arc::clone(&finish_slow);
        let slow: CommandHandler = Arc::new(move |_, _| {
            let (began, finish) = (began.clone(), Arc::clone(&finish));
            Box::pin(async move {
                began.send(()).expect("report the slow call");
                finish.acquire().await.expect("finish").forget();
                Ok(json!({"slow": "done"}))
            })
        });
        let save: CommandHandler = Arc::new(|_, c| {
            Box::pin(async move {
                c.writer.pin_checkpoint("p1", 0, "Slow save").await?;
                Ok(json!({}))
            })
        });
        let echo: CommandHandler = Arc::new(|args, _| Box::pin(async move { Ok(args) }));
        for (name, risk, handler) in [
            ("echo_tool", RiskLevel::ReadOnly, echo),
            ("slow_tool", RiskLevel::ReadOnly, slow),
            ("save_tool", RiskLevel::StageProposal, save),
        ] {
            registry
                .register(test_tool(name, risk), handler)
                .expect("register test tool");
        }

        let registry = Arc::new(registry);
        let events = rt.events.subscribe();
        let mut config = McpConfig::new(rt.dir.0.clone());
        config.call_timeout = call_timeout;
        let handle = start_mcp_server(
            config,
            Arc::clone(&registry),
            writer.clone(),
            rt.events,
            rt.caps,
        )
        .await
        .expect("start mcp server");
        Self {
            outside_token: key_in(handle.manifest_path()),
            handle,
            registry,
            writer,
            events,
            slow_began,
            finish_slow,
            hold_next_save,
            save_held,
            finish_save,
            _dir: rt.dir,
        }
    }

    fn open_chat(&self) -> ChatKey {
        self.handle
            .open_chat_key("p1", "scripted")
            .expect("open chat key")
    }

    /// Sends a tool call in the background, so a test can act while it runs.
    fn start_call(
        &self,
        token: &str,
        tool: &str,
        arguments: Value,
    ) -> tokio::task::JoinHandle<(u16, Value)> {
        let (addr, token, body) = (
            self.handle.addr(),
            token.to_owned(),
            tool_call(tool, arguments),
        );
        tokio::spawn(async move { post_mcp(addr, &token, &body).await })
    }

    async fn call(&self, token: &str, tool: &str, arguments: Value) -> Value {
        let (status, answer) = self
            .start_call(token, tool, arguments)
            .await
            .expect("join call");
        assert_eq!(status, 200, "{answer}");
        answer
    }

    async fn ask(&self, token: &str, method: &str) -> (u16, Value) {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method});
        post_mcp(self.handle.addr(), token, &body).await
    }

    /// The next tool activity shown in the chat.
    async fn next_tool_event(&mut self) -> StudioEvent {
        loop {
            let event = within(self.events.recv()).await.expect("open bus");
            if event.kind == StudioEventKind::AgentToolCall {
                return event;
            }
        }
    }

    fn events_so_far(&mut self) -> Vec<StudioEvent> {
        std::iter::from_fn(|| self.events.try_recv().ok()).collect()
    }

    async fn suggestions(&self) -> usize {
        let mut count = 0;
        for id in ["p1", "p2"] {
            count += self.writer.list_proposals(id).await.expect("list").len();
        }
        count
    }
}

/// Fails a test that would hang, and leaves room for a slow machine.
async fn within<T>(wait: impl std::future::Future<Output = T>) -> T {
    let deadline = Duration::from_secs(20);
    tokio::time::timeout(deadline, wait)
        .await
        .expect("took too long")
}

fn tool_call(tool: &str, arguments: Value) -> Value {
    json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": arguments}
    })
}

fn key_in(path: &std::path::Path) -> String {
    let manifest = fs::read_to_string(path).expect("read manifest");
    let manifest: SessionManifest = serde_json::from_str(&manifest).expect("parse manifest");
    manifest.token
}

/// What the model reads from a tool result that reports a failure.
fn readable_failure(answer: &Value) -> Value {
    assert_eq!(answer["result"]["isError"], true, "{answer}");
    let text = answer["result"]["content"][0]["text"].as_str();
    serde_json::from_str(text.expect("text")).expect("JSON text")
}

fn pin_suggestion(project_id: Value, request_id: &str) -> Value {
    json!({
        "project_id": project_id, "request_id": request_id, "expected_revision": 0,
        "rev": 0, "label": "Before lamps"
    })
}

#[tokio::test]
async fn a_chat_key_lists_only_tools_that_read_or_suggest() {
    let studio = ChatStudio::open("chat-list").await;
    let chat = studio.open_chat();
    let key = key_in(chat.manifest_path());

    // An agent program connects and lists tools before the first message.
    for method in ["initialize", "ping"] {
        let (status, answer) = studio.ask(&key, method).await;
        assert_eq!((status, &answer["error"]), (200, &Value::Null), "{method}");
    }
    let (_, answer) = studio.ask(&key, "tools/list").await;
    let listed: BTreeSet<_> = answer["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|t| t["name"].as_str().expect("name").to_owned())
        .collect();
    assert!(listed.contains("entity_get") && listed.contains("entity_propose"));
    for tool in studio.registry.list_commands(&BTreeSet::new()) {
        let open = matches!(tool.risk, RiskLevel::ReadOnly | RiskLevel::StageProposal);
        assert_eq!(listed.contains(&tool.name), open, "{}", tool.name);
    }
}

#[tokio::test]
async fn a_chat_key_cannot_approve() {
    let studio = ChatStudio::open("chat-approve").await;
    let chat = studio.open_chat();
    let key = key_in(chat.manifest_path());
    let _message = chat.answer("turn-1");

    let suggested = studio
        .call(
            &key,
            "checkpoint_pin_propose",
            pin_suggestion(json!("p1"), "r1"),
        )
        .await;
    assert_eq!(suggested["result"]["isError"], false, "{suggested}");
    let suggestion = &studio.writer.list_proposals("p1").await.expect("list")[0];
    for (tool, code) in [
        ("changes_commit", "LOCAL_APPROVAL_REQUIRED"),
        ("project_delete", "LOCAL_APPROVAL_REQUIRED"),
        ("patch_export", "CAPABILITY_DENIED"),
    ] {
        let target = json!({"project_id": "p1", "proposal_id": suggestion.id});
        let answer = studio.call(&key, tool, target).await;
        assert_eq!(answer["error"]["data"]["code"], code, "{tool}: {answer}");
    }
    let after = studio.writer.list_proposals("p1").await.expect("list");
    assert_eq!(after[0].status, "pending");
}

#[tokio::test]
async fn a_chat_key_cannot_suggest_in_another_project() {
    let studio = ChatStudio::open("chat-project").await;
    let chat = studio.open_chat();
    let key = key_in(chat.manifest_path());

    for tool in studio.registry.list_commands(&BTreeSet::new()) {
        if tool.risk != RiskLevel::StageProposal {
            continue;
        }
        let _message = chat.answer("turn-1");
        for project in [json!("p2"), json!(["p1"]), json!(" p1"), Value::Null] {
            let answer = studio
                .call(&key, &tool.name, pin_suggestion(project, "r1"))
                .await;
            assert_eq!(
                readable_failure(&answer)["message"],
                "This chat can only suggest changes in the project it was opened for",
                "{}",
                tool.name
            );
        }
        let answer = studio.call(&key, &tool.name, json!({})).await;
        readable_failure(&answer);
    }
    assert_eq!(studio.suggestions().await, 0);
}

#[tokio::test]
async fn a_chat_key_is_refused_between_messages() {
    let mut studio = ChatStudio::open("chat-between").await;
    let chat = studio.open_chat();
    let key = key_in(chat.manifest_path());
    let suggest = |id: &str| pin_suggestion(json!("p1"), id);

    let early = studio
        .call(&key, "checkpoint_pin_propose", suggest("r1"))
        .await;
    assert_eq!(early["error"]["data"]["code"], "CANCELLED", "{early}");

    // The rest of a batch from the first message must not run in the second.
    let first = chat.answer("turn-1");
    let batch = json!([
        tool_call("slow_tool", json!({})),
        tool_call("checkpoint_pin_propose", suggest("r2"))
    ]);
    let (addr, token) = (studio.handle.addr(), key.clone());
    let batch = tokio::spawn(async move { post_mcp(addr, &token, &batch).await });
    studio.slow_began.recv().await.expect("slow call began");
    drop(first);
    let second = chat.answer("turn-2");
    let (_, answers) = batch.await.expect("join batch");
    for answer in answers.as_array().expect("answers") {
        assert_eq!(answer["error"]["data"]["code"], "CANCELLED", "{answer}");
    }

    drop(second);
    let late = studio
        .call(&key, "checkpoint_pin_propose", suggest("r3"))
        .await;
    assert_eq!(late["error"]["data"]["code"], "CANCELLED", "{late}");
    assert_eq!(studio.suggestions().await, 0);
}

#[tokio::test]
async fn a_call_that_arrives_across_two_messages_is_refused() {
    let studio = ChatStudio::open("chat-across").await;
    let chat = studio.open_chat();
    let key = key_in(chat.manifest_path());
    let body = tool_call("checkpoint_pin_propose", pin_suggestion(json!("p1"), "r1")).to_string();

    let first = chat.answer("turn-1");
    let mut stream = TcpStream::connect(studio.handle.addr())
        .await
        .expect("connect");
    let head = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {key}\r\nContent-Length: {}\r\nExpect: 100-continue\r\nConnection: close\r\n\r\n",
        studio.handle.port(),
        body.len()
    );
    stream.write_all(head.as_bytes()).await.expect("write head");
    // The server asks for the body only once it has read the key.
    let mut go_on = [0u8; 25];
    stream.read_exact(&mut go_on).await.expect("100 Continue");
    assert!(go_on.starts_with(b"HTTP/1.1 100"));
    drop(first);
    let _second = chat.answer("turn-2");
    stream.write_all(body.as_bytes()).await.expect("write body");

    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.expect("read");
    assert!(answer.contains("CANCELLED"), "{answer}");
    assert_eq!(studio.suggestions().await, 0);
}

#[tokio::test]
async fn a_chat_key_stops_when_the_chat_ends() {
    let studio = ChatStudio::open("chat-ends").await;
    let (chat, other) = (studio.open_chat(), studio.open_chat());
    let (path, other_path) = (
        chat.manifest_path().to_owned(),
        other.manifest_path().to_owned(),
    );
    let (key, other_key) = (key_in(&path), key_in(&other_path));
    assert!(path != other_path && key != other_key && key != studio.outside_token);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&path).expect("stat").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    drop(chat);
    assert!(!path.exists(), "the key's file must go with the chat");
    for method in ["initialize", "ping", "tools/list", "tools/call"] {
        assert_eq!(studio.ask(&key, method).await.0, 401, "{method}");
    }
    assert_eq!(studio.ask(&other_key, "ping").await.0, 200);
    assert_eq!(studio.ask(&studio.outside_token, "ping").await.0, 200);

    // Quitting ends the process without dropping the chat.
    studio.handle.shutdown_now();
    assert!(
        !other_path.exists(),
        "quitting must remove a live chat's key"
    );
}

#[tokio::test]
async fn starting_clears_key_files_left_by_a_crash() {
    let (rt, registry) = build_test_runtime("chat-old-files");
    let day = Duration::from_secs(24 * 60 * 60);
    let file = |name: &str, age: Duration| {
        let path = rt.dir.0.join(name);
        let file = fs::File::create(&path).expect("create");
        let modified = std::time::SystemTime::now() - age;
        file.set_modified(modified).expect("set age");
        path
    };
    let crashed = file("mcp-chat-aa.json", day * 8);
    // Another running Cartridge may still use this one.
    let recent = file("mcp-chat-bb.json", day * 6);
    let unrelated = [
        file("mcp-chat-aa.txt", day * 8),
        file("notes.json", day * 8),
    ];

    let config = McpConfig::new(rt.dir.0.clone());
    let _server = start_mcp_server(config, Arc::new(registry), rt.writer, rt.events, rt.caps)
        .await
        .expect("start mcp server");
    assert!(!crashed.exists(), "a dead key's file must go");
    assert!(recent.exists() && unrelated.iter().all(|path| path.exists()));
}

#[tokio::test]
async fn stop_cancels_only_that_chats_calls() {
    let mut studio = ChatStudio::open("chat-stop").await;
    let (chat, other) = (studio.open_chat(), studio.open_chat());
    let (key, other_key) = (key_in(chat.manifest_path()), key_in(other.manifest_path()));
    let message = chat.answer("turn-1");
    let _other_message = other.answer("turn-2");
    let stopped = studio.start_call(&key, "slow_tool", json!({}));
    let others = [&other_key, &studio.outside_token]
        .map(|token| studio.start_call(token, "slow_tool", json!({})));
    for _ in 0..3 {
        studio.slow_began.recv().await.expect("slow call began");
    }

    drop(message);
    let (_, stopped) = stopped.await.expect("join stopped call");
    assert_eq!(stopped["error"]["data"]["code"], "CANCELLED", "{stopped}");
    studio.finish_slow.add_permits(2);
    for call in others {
        let (_, answer) = call.await.expect("join other call");
        assert_eq!(answer["result"]["isError"], false, "{answer}");
    }
}

#[tokio::test]
async fn stop_drops_a_suggestion_that_waits_to_be_saved() {
    let mut studio = ChatStudio::open("chat-queued").await;
    let chat = studio.open_chat();
    let key = key_in(chat.manifest_path());
    studio.hold_next_save.store(true, Ordering::SeqCst);
    let writer = studio.writer.clone();
    let busy = tokio::spawn(async move { writer.pin_checkpoint("p1", 0, "Busy").await });
    studio.save_held.recv().await.expect("save held");

    let message = chat.answer("turn-1");
    let suggestion = pin_suggestion(json!("p1"), "r1");
    let call = studio.start_call(&key, "checkpoint_pin_propose", suggestion);
    // On this one-thread runtime the suggestion is already queued when this event is read.
    studio.next_tool_event().await;
    drop(message);
    studio.finish_save.send(()).expect("finish the save");

    busy.await.expect("join").expect("the person's save");
    call.await.expect("join call");
    assert_eq!(studio.suggestions().await, 0);
    let after = studio.events_so_far();
    assert!(after
        .iter()
        .all(|e| e.kind != StudioEventKind::ProposalCreated));
}

#[tokio::test]
async fn a_new_message_cancels_the_calls_of_the_one_before() {
    let mut studio = ChatStudio::open("chat-replaced").await;
    let chat = studio.open_chat();
    let key = key_in(chat.manifest_path());
    let _first = chat.answer("turn-1");
    let call = studio.start_call(&key, "slow_tool", json!({}));
    within(studio.slow_began.recv())
        .await
        .expect("slow call began");

    let _second = chat.answer("turn-2");
    let (_, answer) = within(call).await.expect("join call");
    assert_eq!(answer["error"]["data"]["code"], "CANCELLED", "{answer}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_waits_for_a_suggestion_that_is_being_saved() {
    let mut studio = ChatStudio::open("chat-saving").await;
    let chat = studio.open_chat();
    let key = key_in(chat.manifest_path());
    let (stop, told_to_stop) = sync_mpsc::channel::<()>();
    let (answering, is_answering) = oneshot::channel();
    let (stopped, has_stopped) = sync_mpsc::channel();
    let person = std::thread::spawn(move || {
        let message = chat.answer("turn-1");
        answering.send(()).expect("answering");
        told_to_stop.recv().expect("told to stop");
        drop(message);
        stopped.send(()).expect("stopped");
    });
    within(is_answering).await.expect("answering");
    studio.hold_next_save.store(true, Ordering::SeqCst);
    let call = studio.start_call(&key, "save_tool", json!({"project_id": "p1"}));
    within(studio.save_held.recv()).await.expect("save held");

    stop.send(()).expect("stop");
    let (_, answer) = within(call).await.expect("join call");
    let early = has_stopped.recv_timeout(Duration::from_millis(500));
    studio.finish_save.send(()).expect("finish the save");
    assert_eq!(answer["error"]["data"]["code"], "CANCELLED", "{answer}");
    assert!(early.is_err(), "Stop returned while the save was running");

    let deadline = Duration::from_secs(20);
    has_stopped.recv_timeout(deadline).expect("Stop returns");
    let shown = studio.events_so_far();
    assert!(shown
        .iter()
        .any(|e| e.kind == StudioEventKind::CheckpointPinned));
    person.join().expect("join");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_chats_calls_do_not_wait_for_its_running_save() {
    let mut studio = ChatStudio::open("chat-no-stall").await;
    let chat = studio.open_chat();
    let key = key_in(chat.manifest_path());
    let _message = chat.answer("turn-1");
    studio.hold_next_save.store(true, Ordering::SeqCst);
    studio.start_call(&key, "save_tool", json!({"project_id": "p1"}));
    within(studio.save_held.recv()).await.expect("save held");

    // A thread keeps this deadline, because a stall would stop the runtime's own timers.
    let (began, has_begun) = sync_mpsc::channel();
    let finish = studio.finish_save.clone();
    let watch = std::thread::spawn(move || {
        let in_time = has_begun.recv_timeout(Duration::from_secs(20)).is_ok();
        finish.send(()).expect("finish the save");
        in_time
    });
    studio.start_call(&key, "slow_tool", json!({}));
    studio.slow_began.recv().await.expect("slow call began");
    let _ = began.send(());
    assert!(watch.join().expect("join"), "the call waited for the save");
}

#[tokio::test]
async fn the_server_reports_a_chats_tool_calls() {
    let mut studio = ChatStudio::open("chat-reports").await;
    let chat = studio.open_chat();
    let key = key_in(chat.manifest_path());
    let message = chat.answer("turn-1");

    let lamp = |id: &str| json!({"project_id": "p1", "schema_id": "lamps", "entity_id": id});
    let mut ids = BTreeSet::new();
    for (lamp, status) in [(lamp("0"), "completed"), (lamp("9"), "error")] {
        studio.call(&key, "entity_get", lamp).await;
        let (started, ended) = (
            studio.next_tool_event().await,
            studio.next_tool_event().await,
        );
        assert_eq!((&*started.project_id, &*ended.project_id), ("p1", "p1"));
        let id = started.payload["call_id"].clone();
        assert_eq!(
            started.payload,
            json!({"turn_id": "turn-1", "call_id": id, "tool": "entity_get", "status": "started"})
        );
        assert_eq!(ended.payload["status"], status);
        assert_eq!(ended.payload["call_id"], id);
        assert_eq!(ended.payload["turn_id"], "turn-1");
        let details = ["code", "message"].map(|field| ended.payload[field].is_string());
        assert_eq!(details, [status == "error"; 2]);
        assert_eq!(ended.payload["result"].is_object(), status == "completed");
        assert!(ids.insert(id.to_string()));
    }
    studio
        .call(&studio.outside_token, "slow_missing", json!({}))
        .await;
    assert!(
        studio.events_so_far().is_empty(),
        "outside calls aren't chat activity"
    );
    drop(message);

    // Calls that run at once share one count, and each message starts a new one.
    let _message = chat.answer("turn-2");
    let calls: Vec<_> = (0..30)
        .map(|_| studio.start_call(&key, "slow_tool", json!({})))
        .collect();
    for _ in 0..24 {
        studio.slow_began.recv().await.expect("slow call began");
    }
    studio.finish_slow.add_permits(30);
    let mut refused = 0;
    for call in calls {
        let (_, answer) = call.await.expect("join call");
        if answer["result"]["isError"] == true {
            refused += 1;
            let why = readable_failure(&answer)["message"].to_string();
            assert!(why.contains("no tool calls left"), "{why}");
        }
    }
    assert_eq!(refused, 6);
    // A refused call is still a step, so the screen keeps the words written before it.
    let shown = studio.events_so_far();
    let count = |status| {
        shown
            .iter()
            .filter(|e| e.payload["status"] == status)
            .count()
    };
    assert_eq!(
        (count("started"), count("completed"), count("error")),
        (30, 24, 6)
    );
    // The window folds refused calls by this id, so they can't push the chat out of it.
    let refused_id = json!("turn-2-call-refused");
    let folded = shown.iter().filter(|e| e.payload["call_id"] == refused_id);
    assert_eq!(folded.count(), 12);
}

/// Cartridge writes a space nobody sees after `@` and `$`, so a model can copy it into a suggestion.
#[tokio::test]
async fn a_chats_call_arrives_without_the_spaces_cartridge_added() {
    let studio = ChatStudio::open("chat-spaces").await;
    let chat = studio.open_chat();
    let key = key_in(chat.manifest_path());
    let _message = chat.answer("turn-1");
    let answered = |answer: Value| -> Value {
        let text = answer["result"]["content"][0]["text"].as_str();
        serde_json::from_str(text.expect("text")).expect("JSON")
    };
    let copied = json!({
        "note": "to @\u{200B}you for $\u{200B}5",
        "list": [{ "$\u{200B}name": "@\u{200B}" }],
        "their_own": "a\u{200B}b",
    });

    let from_chat = studio.call(&key, "echo_tool", copied.clone()).await;
    let token = &studio.outside_token;
    let from_outside = studio.call(token, "echo_tool", copied.clone()).await;

    let cleaned = json!({
        "note": "to @you for $5",
        "list": [{ "$name": "@" }],
        "their_own": "a\u{200B}b",
    });
    assert_eq!(answered(from_chat), cleaned);
    assert_eq!(answered(from_outside), copied);
}

/// Calls keep arriving while the message ends, so some come at the very last moment.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_call_shown_as_started_is_shown_as_ended_when_a_message_finishes() {
    let mut studio = ChatStudio::open("chat-finish").await;
    let chat = studio.open_chat();
    let key = key_in(chat.manifest_path());
    studio.finish_slow.add_permits(10_000);
    for turn in 0..100 {
        let message = chat.answer(&format!("turn-{turn}"));
        let calls: Vec<_> = (0..8)
            .map(|_| studio.start_call(&key, "slow_tool", json!({})))
            .collect();
        studio.slow_began.recv().await.expect("a call began");

        let made = within(message.finish()).await;

        let mut done = 0;
        for call in calls {
            let (_, answer) = call.await.expect("join call");
            let cancelled = answer["error"]["data"]["code"] == "CANCELLED";
            assert!(
                cancelled || answer["result"]["isError"] == false,
                "{answer}"
            );
            done += usize::from(!cancelled);
        }
        let shown = studio.events_so_far();
        let count = |status| {
            shown
                .iter()
                .filter(|e| e.payload["status"] == status)
                .count()
        };
        assert_eq!((count("started"), count("completed")), (done, done));
        assert_eq!((made, shown.len()), (done, 2 * done));
        while studio.slow_began.try_recv().is_ok() {}
    }
}

#[tokio::test]
async fn a_call_whose_connection_closes_does_not_stay_running_in_the_chat() {
    let mut studio = ChatStudio::open("chat-disconnect").await;
    let chat = studio.open_chat();
    let key = key_in(chat.manifest_path());
    let _message = chat.answer("turn-1");
    let call = studio.start_call(&key, "slow_tool", json!({}));
    let started = studio.next_tool_event().await.payload;

    call.abort();
    let ended = studio.next_tool_event().await.payload;
    assert_eq!(ended["call_id"], started["call_id"]);
    assert_eq!(
        (&ended["status"], &ended["code"]),
        (&json!("error"), &json!("CANCELLED"))
    );
}

#[tokio::test]
async fn a_chats_call_that_runs_out_of_time_is_reported() {
    let mut studio = ChatStudio::with_timeout("chat-timeout", Duration::from_millis(50)).await;
    let chat = studio.open_chat();
    let key = key_in(chat.manifest_path());
    let _message = chat.answer("turn-1");
    studio.call(&key, "slow_tool", json!({})).await;
    assert_eq!(studio.next_tool_event().await.payload["status"], "started");
    let ended = studio.next_tool_event().await.payload;
    assert_eq!(
        (&ended["status"], &ended["code"]),
        (&json!("error"), &json!("TIMEOUT"))
    );
}
