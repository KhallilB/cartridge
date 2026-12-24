use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use cartridge_lib::adapters::gba_platform::GbaPlatformAdapter;
use cartridge_lib::adapters::gen3_engine::Gen3Adapter;
use cartridge_lib::homebrew_fixture::build_homebrew_rom;
use cartridge_lib::mcp::manifest::SessionManifest;
use cartridge_lib::mcp::{start_mcp_server, McpConfig};
use cartridge_lib::persistence::store::ProjectStore;
use cartridge_lib::runtime::entities::{register_entity_commands, AdapterCatalog};
use cartridge_lib::runtime::events::EventBus;
use cartridge_lib::runtime::registry::{
    register_core_commands, CallerKind, CommandContext, CommandRegistry,
};
use cartridge_lib::runtime::writer::ProjectWriter;
use cartridge_lib::sdk::PlatformAdapter;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "cartridge-bc-{tag}-{}-{}",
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

fn build_env(tag: &str) -> (TempDir, Arc<CommandRegistry>, CommandContext, EventBus) {
    let dir = TempDir::new(tag);
    let store = ProjectStore::open_unchecked(&dir.0).expect("open store");
    let events = EventBus::default();
    let now = Arc::new(AtomicI64::new(100));
    let writer = ProjectWriter::spawn_with_clock(
        store,
        events.clone(),
        Arc::new(move || now.load(Ordering::SeqCst)),
    )
    .expect("spawn writer");
    let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
    let catalog = AdapterCatalog::new(vec![Arc::new(
        Gen3Adapter::builtin_emerald().expect("emerald"),
    )]);
    let mut reg = CommandRegistry::new();
    register_core_commands(&mut reg).expect("core");
    register_entity_commands(&mut reg, platform, catalog).expect("entities");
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
async fn checkpoint_pin_and_rewind_proposals_require_ui_commit_and_round_trip() {
    let (_dir, reg, ui_ctx, _events) = build_env("chk-prop");
    let rom = build_homebrew_rom();
    ui_ctx
        .writer
        .create_project("p1", "Demo", &rom)
        .await
        .expect("project");
    let mcp_ctx = CommandContext {
        caller: CallerKind::McpAgent {
            client_id: "ext".into(),
        },
        ..ui_ctx.clone()
    };

    // Missing revision fails closed with NOT_FOUND
    let missing_rev = reg
        .dispatch(
            "checkpoint_pin_propose",
            json!({
                "project_id": "p1",
                "request_id": "pin-miss",
                "expected_revision": 0,
                "rev": 9,
                "label": "bad"
            }),
            &mcp_ctx,
        )
        .await
        .expect_err("missing rev");
    assert_eq!(missing_rev.code(), "NOT_FOUND");

    // MCP stages a checkpoint pin proposal
    let pin_prop = reg
        .dispatch(
            "checkpoint_pin_propose",
            json!({
                "project_id": "p1",
                "request_id": "pin-1",
                "expected_revision": 0,
                "rev": 0,
                "label": "Before tweak"
            }),
            &mcp_ctx,
        )
        .await
        .expect("stage pin");
    let pin_prop_id = pin_prop["id"].as_str().expect("id");

    // Verify proposal_get describes checkpoint_pin
    let detail = reg
        .dispatch(
            "proposal_get",
            json!({"project_id": "p1", "proposal_id": pin_prop_id}),
            &mcp_ctx,
        )
        .await
        .expect("proposal_get pin");
    assert_eq!(detail["patch_summary"]["kind"], "checkpoint_pin");
    assert_eq!(detail["patch_summary"]["label"], "Before tweak");

    // UI commits the pin proposal without pushing a fake ROM revision
    reg.dispatch(
        "changes_commit",
        json!({"project_id": "p1", "proposal_id": pin_prop_id}),
        &ui_ctx,
    )
    .await
    .expect("commit pin");
    let proj = ui_ctx.writer.get_project("p1").await.expect("proj");
    assert_eq!(proj.head_rev, 0);

    let list = reg
        .dispatch("checkpoint_list", json!({"project_id": "p1"}), &ui_ctx)
        .await
        .expect("list checkpoints");
    let chk_id = list["items"][0]["id"].as_str().expect("chk id").to_owned();

    // Advance project to rev 1 so rewind creates rev 2
    let p_edit = reg
        .dispatch(
            "changes_propose",
            json!({
                "id": "edit-1",
                "project_id": "p1",
                "request_id": "req-edit-1",
                "expected_revision": 0,
                "what_changes": "Something in the test game changes",
                "patches": [{"name": "Test part", "offset": 0xC0, "bytes": [0xAB]}]
            }),
            &ui_ctx,
        )
        .await
        .expect("stage edit");
    reg.dispatch(
        "changes_commit",
        json!({"project_id": "p1", "proposal_id": p_edit["id"]}),
        &ui_ctx,
    )
    .await
    .expect("commit edit");

    // MCP stages rewind proposal; missing checkpoint fails NOT_FOUND
    let missing_chk = reg
        .dispatch(
            "checkpoint_rewind_propose",
            json!({
                "project_id": "p1",
                "request_id": "rw-miss",
                "expected_revision": 1,
                "checkpoint_id": "chk-missing"
            }),
            &mcp_ctx,
        )
        .await
        .expect_err("missing checkpoint");
    assert_eq!(missing_chk.code(), "NOT_FOUND");

    let rw_prop = reg
        .dispatch(
            "checkpoint_rewind_propose",
            json!({
                "project_id": "p1",
                "request_id": "rw-1",
                "expected_revision": 1,
                "checkpoint_id": chk_id
            }),
            &mcp_ctx,
        )
        .await
        .expect("stage rewind");
    let rw_prop_id = rw_prop["id"].as_str().expect("id");

    // UI commits rewind proposal -> forward rev 2 with original bytes
    let rev2 = reg
        .dispatch(
            "changes_commit",
            json!({"project_id": "p1", "proposal_id": rw_prop_id}),
            &ui_ctx,
        )
        .await
        .expect("commit rewind");
    assert_eq!(rev2["rev"], 2);
}

#[tokio::test]
async fn mcp_advertises_batch_and_checkpoint_proposal_tools() {
    let (dir, reg, ui_ctx, events) = build_env("mcp-bc");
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
            .expect("parse");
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
        "entity_batch_propose",
        "checkpoint_pin_propose",
        "checkpoint_rewind_propose",
    ] {
        assert!(names.contains(&expected), "missing tool {expected}");
    }
    handle.shutdown().await;
}
