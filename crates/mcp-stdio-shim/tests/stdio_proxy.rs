use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde_json::{json, Value};

use cartridge_lib::adapters::gba_platform::GbaPlatformAdapter;
use cartridge_lib::adapters::gen3_engine::Gen3Adapter;
use cartridge_lib::homebrew_fixture::build_homebrew_rom;
use cartridge_lib::mcp::manifest::SessionManifest;
use cartridge_lib::mcp::protocol::MCP_PROTOCOL_VERSION;
use cartridge_lib::mcp::{start_mcp_server, McpConfig};
use cartridge_lib::persistence::store::ProjectStore;
use cartridge_lib::runtime::entities::{register_entity_commands, AdapterCatalog};
use cartridge_lib::runtime::events::{EventBus, StudioEventKind};
use cartridge_lib::runtime::project::register_project_commands_with_adapters;
use cartridge_lib::runtime::registry::{register_core_commands, CommandRegistry};
use cartridge_lib::runtime::writer::ProjectWriter;
use cartridge_lib::sdk::PlatformAdapter;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "cartridge-shim-e2e-{tag}-{}-{}",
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

fn build_test_runtime(
    tag: &str,
) -> (
    TempDir,
    CommandRegistry,
    ProjectWriter,
    EventBus,
    Arc<RwLock<BTreeSet<String>>>,
) {
    let dir = TempDir::new(tag);
    let store = ProjectStore::open_unchecked(&dir.0).expect("open store");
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
    register_entity_commands(&mut registry, platform, catalog).expect("register entities");
    let caps = Arc::new(RwLock::new(BTreeSet::new()));
    (dir, registry, writer, events, caps)
}

fn send_line(stdin: &mut impl Write, payload: &Value) {
    let line = serde_json::to_string(payload).expect("serialize request");
    writeln!(stdin, "{line}").expect("write stdin line");
    stdin.flush().expect("flush stdin");
}

fn read_json_line(stdout: &mut BufReader<std::process::ChildStdout>) -> Value {
    let mut line = String::new();
    let n = stdout.read_line(&mut line).expect("read stdout line");
    assert!(n > 0, "unexpected EOF on shim stdout");
    serde_json::from_str(line.trim()).expect("stdout line must be valid JSON")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stdio_shim_proxies_initialize_tools_events_and_handles_shutdown() {
    let (dir, registry, writer, events, caps) = build_test_runtime("e2e");
    writer
        .create_project("proj-1", "Homebrew", &build_homebrew_rom())
        .await
        .expect("create project");
    let mut sub = events.subscribe();

    let server = start_mcp_server(
        McpConfig::new(dir.0.clone()),
        Arc::new(registry),
        writer,
        events,
        caps,
    )
    .await
    .expect("start mcp server");

    let manifest_raw = fs::read_to_string(server.manifest_path()).expect("read manifest");
    let manifest: SessionManifest = serde_json::from_str(&manifest_raw).expect("parse manifest");

    let mut child = Command::new(env!("CARGO_BIN_EXE_mcp-stdio-shim"))
        .arg("--manifest")
        .arg(server.manifest_path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn mcp-stdio-shim");

    let mut stdin = child.stdin.take().expect("take stdin");
    let mut stdout = BufReader::new(child.stdout.take().expect("take stdout"));
    let mut stderr = child.stderr.take().expect("take stderr");

    // 1. initialize
    send_line(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": { "name": "claude-code", "version": "1.0.0" }
            }
        }),
    );
    let init_resp = read_json_line(&mut stdout);
    assert_eq!(init_resp["id"], json!(1));
    assert_eq!(
        init_resp["result"]["protocolVersion"],
        json!(MCP_PROTOCOL_VERSION)
    );
    assert_eq!(
        init_resp["result"]["serverInfo"]["name"],
        json!("cartridge")
    );

    // 2. notifications/initialized (202 Accepted -> zero stdout) followed by tools/list
    send_line(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        }),
    );
    send_line(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list"
        }),
    );
    let list_resp = read_json_line(&mut stdout);
    assert_eq!(
        list_resp["id"],
        json!(2),
        "202 notification must emit no stdout line"
    );
    let tool_names: Vec<&str> = list_resp["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(tool_names.contains(&"agent_focus"));
    assert!(tool_names.contains(&"changes_propose"));
    assert!(!tool_names.contains(&"changes_commit"));

    // 3. tools/call agent_focus -> StudioEventKind::AgentFocus
    send_line(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "agent_focus",
                "arguments": {
                    "project_id": "proj-1",
                    "entity_type": "trainer",
                    "entity_id": "brock",
                    "summary": "Inspecting trainer roster via stdio shim"
                }
            }
        }),
    );
    let focus_resp = read_json_line(&mut stdout);
    assert_eq!(focus_resp["id"], json!(3));
    assert_eq!(focus_resp["result"]["isError"], json!(false));

    let focus_ev = tokio::time::timeout(Duration::from_secs(2), sub.recv())
        .await
        .expect("agent.focus timeout")
        .expect("agent.focus event");
    assert_eq!(focus_ev.kind, StudioEventKind::AgentFocus);
    assert_eq!(focus_ev.project_id, "proj-1");
    assert_eq!(focus_ev.payload["entity_id"], json!("brock"));

    // 4. tools/call changes_propose -> StudioEventKind::ProposalCreated
    send_line(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "changes_propose",
                "arguments": {
                    "id": "prop-stdio-1",
                    "project_id": "proj-1",
                    "request_id": "req-stdio-1",
                    "expected_revision": 0,
                    "what_changes": "Something in the test game changes",
                    "patches": [{"name": "Test part", "offset": 0, "bytes": [1, 2, 3, 4] }]
                }
            }
        }),
    );
    let prop_resp = read_json_line(&mut stdout);
    assert_eq!(prop_resp["id"], json!(4));
    assert_eq!(prop_resp["result"]["isError"], json!(false));

    let prop_ev = tokio::time::timeout(Duration::from_secs(2), sub.recv())
        .await
        .expect("proposal.created timeout")
        .expect("proposal.created event");
    assert_eq!(prop_ev.kind, StudioEventKind::ProposalCreated);
    assert_eq!(prop_ev.project_id, "proj-1");
    assert_eq!(prop_ev.payload["id"], json!("prop-stdio-1"));

    // 5. Shut down server -> shim returns structured APP_OFFLINE without crashing
    server.shutdown().await;
    send_line(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/list"
        }),
    );
    let offline_resp = read_json_line(&mut stdout);
    assert_eq!(offline_resp["id"], json!(5));
    assert_eq!(offline_resp["error"]["data"]["code"], json!("APP_OFFLINE"));
    assert!(
        !offline_resp.to_string().contains(&manifest.token),
        "error response must never leak bearer token"
    );

    // 6. Close stdin -> clean exit with empty stderr
    drop(stdin);
    let status = child.wait().expect("wait shim");
    assert!(status.success(), "shim should exit 0 on EOF: {status}");
    let mut stderr_text = String::new();
    stderr
        .read_to_string(&mut stderr_text)
        .expect("read stderr");
    assert!(
        !stderr_text.contains(&manifest.token),
        "stderr must never leak bearer token"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stdio_shim_reports_auth_failed_and_recovers_after_manifest_update() {
    let (dir, registry, writer, events, caps) = build_test_runtime("auth-recover");
    let server = start_mcp_server(
        McpConfig::new(dir.0.clone()),
        Arc::new(registry),
        writer,
        events,
        caps,
    )
    .await
    .expect("start mcp server");

    let custom_manifest = dir.0.join("custom-session.json");
    let wrong_token = "0000000000000000000000000000000000000000000000000000000000000000";
    let wrong_json = serde_json::to_string(&SessionManifest {
        port: server.port(),
        token: wrong_token.into(),
        pid: std::process::id(),
        protocol_version: MCP_PROTOCOL_VERSION.into(),
    })
    .expect("serialize wrong manifest");
    fs::write(&custom_manifest, wrong_json).expect("write wrong manifest");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&custom_manifest, fs::Permissions::from_mode(0o600)).expect("chmod");
    }

    let mut child = Command::new(env!("CARGO_BIN_EXE_mcp-stdio-shim"))
        .arg("--manifest")
        .arg(&custom_manifest)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn shim");

    let mut stdin = child.stdin.take().expect("take stdin");
    let mut stdout = BufReader::new(child.stdout.take().expect("take stdout"));

    send_line(
        &mut stdin,
        &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
    );
    let auth_err = read_json_line(&mut stdout);
    assert_eq!(auth_err["id"], json!(1));
    assert_eq!(auth_err["error"]["data"]["code"], json!("AUTH_FAILED"));
    assert!(!auth_err.to_string().contains(wrong_token));

    // Refresh manifest with live session credentials; next request succeeds
    let real_json = fs::read_to_string(server.manifest_path()).expect("read real manifest");
    fs::write(&custom_manifest, real_json).expect("update manifest");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&custom_manifest, fs::Permissions::from_mode(0o600)).expect("chmod");
    }

    send_line(
        &mut stdin,
        &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    );
    let ok_resp = read_json_line(&mut stdout);
    assert_eq!(ok_resp["id"], json!(2));
    assert!(ok_resp["result"]["tools"].is_array());

    drop(stdin);
    let status = child.wait().expect("wait shim");
    assert!(status.success());
    server.shutdown().await;
}
