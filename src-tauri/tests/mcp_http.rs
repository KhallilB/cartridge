use std::collections::BTreeSet;
use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{oneshot, Mutex};

use cartridge_lib::adapters::gba_platform::GbaPlatformAdapter;
use cartridge_lib::adapters::gen3_engine::Gen3Adapter;
use cartridge_lib::agent::guidance::GUIDANCE;
use cartridge_lib::homebrew_fixture::build_homebrew_rom;
use cartridge_lib::mcp::manifest::SessionManifest;
use cartridge_lib::mcp::protocol::MCP_PROTOCOL_VERSION;
use cartridge_lib::mcp::{start_mcp_server, McpConfig};
use cartridge_lib::persistence::store::ProjectStore;
use cartridge_lib::runtime::entities::{register_entity_commands, AdapterCatalog};
use cartridge_lib::runtime::events::{EventBus, StudioEventKind};
use cartridge_lib::runtime::patch::register_patch_commands;
use cartridge_lib::runtime::project::register_project_commands_with_adapters;
use cartridge_lib::runtime::registry::{
    register_core_commands, CommandMeta, CommandRegistry, RiskLevel,
};
use cartridge_lib::runtime::writer::ProjectWriter;
use cartridge_lib::sdk::PlatformAdapter;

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
    let dir = TempDir::new(tag);
    let store = ProjectStore::open(&dir.0).expect("open store");
    let events = EventBus::default();
    let writer = ProjectWriter::spawn(store, events.clone()).expect("spawn writer");
    let mut registry = CommandRegistry::new();
    let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
    let catalog = AdapterCatalog::new(vec![Arc::new(
        Gen3Adapter::builtin_emerald().expect("load builtin emerald"),
    )]);
    register_core_commands(&mut registry).expect("register core");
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

    // A renamed tool must not leave the guidance naming the old one.
    let list = call(2, "tools/list", json!({})).await;
    let tools: BTreeSet<&str> = list["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    let named: BTreeSet<&str> = GUIDANCE
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| word.contains('_'))
        .collect();
    assert_eq!(named, BTreeSet::from(["change_preview", "entity_names"]));
    assert!(named.is_subset(&tools), "{named:?} not all in {tools:?}");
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
                    "patches": [{ "offset": 0, "bytes": [1, 2, 3, 4] }]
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
                    "patches": [{ "offset": 0, "bytes": [1] }]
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
