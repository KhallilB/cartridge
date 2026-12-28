pub mod chat_key;
pub mod connect_agent;
pub mod connection;
pub mod gateway;
pub mod http;
pub mod manifest;
pub mod outside_agents;
pub mod protocol;

use std::collections::BTreeSet;
use std::fmt;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::mcp::chat_key::{clear_old_files, ChatKey, ChatKeys};
use crate::mcp::gateway::McpGateway;
use crate::mcp::manifest::{generate_session_token, ManifestGuard, SessionManifest};
use crate::runtime::events::EventBus;
use crate::runtime::registry::CommandRegistry;
use crate::runtime::writer::ProjectWriter;

pub const DEFAULT_MAX_BODY_BYTES: usize = 256 * 1024;
pub const DEFAULT_CALL_TIMEOUT: Duration = Duration::from_secs(30);
pub const MANIFEST_FILENAME: &str = "mcp-session.json";

#[derive(Debug)]
pub enum McpError {
    Io(std::io::Error),
    Random(String),
    Serialize(String),
}

impl fmt::Display for McpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "mcp io error: {e}"),
            Self::Random(m) => write!(f, "mcp rng error: {m}"),
            Self::Serialize(m) => write!(f, "mcp serialize error: {m}"),
        }
    }
}

impl std::error::Error for McpError {}
impl From<std::io::Error> for McpError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

#[derive(Debug, Clone)]
pub struct McpConfig {
    pub manifest_dir: PathBuf,
    pub max_body_bytes: usize,
    pub call_timeout: Duration,
}

impl McpConfig {
    pub fn new(manifest_dir: PathBuf) -> Self {
        Self {
            manifest_dir,
            max_body_bytes: DEFAULT_MAX_BODY_BYTES,
            call_timeout: DEFAULT_CALL_TIMEOUT,
        }
    }
}

/// Live handle to the loopback MCP server; cleans up the `0600` manifest on exit or drop.
pub struct McpServerHandle {
    addr: SocketAddr,
    token: String,
    manifest_path: PathBuf,
    manifest: Mutex<ManifestGuard>,
    chat_keys: ChatKeys,
    gateway: McpGateway,
    shutdown_tx: Mutex<Option<oneshot::Sender<()>>>,
    server_task: Option<JoinHandle<()>>,
}

impl McpServerHandle {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
    pub fn port(&self) -> u16 {
        self.addr.port()
    }
    pub fn session_token(&self) -> &str {
        &self.token
    }
    pub fn manifest_path(&self) -> &Path {
        &self.manifest_path
    }
    pub fn cancel_in_flight(&self) {
        self.gateway.cancel_in_flight();
    }

    /// Lets one in-app chat use the tools that read, and suggest changes in `project_id`.
    pub fn open_chat_key(&self, project_id: &str, agent: &str) -> Result<ChatKey, McpError> {
        let dir = self.manifest_path.parent().unwrap_or(Path::new(""));
        self.chat_keys.open(dir, self.port(), project_id, agent)
    }

    /// Synchronously cancels in-flight calls, signals shutdown, and removes every key's file.
    pub fn shutdown_now(&self) {
        self.gateway.cancel_in_flight();
        self.chat_keys.end_all();
        if let Some(tx) = self
            .shutdown_tx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = tx.send(());
        }
        self.manifest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove();
    }

    pub async fn shutdown(mut self) {
        self.shutdown_now();
        if let Some(task) = self.server_task.take() {
            let _ = task.await;
        }
    }
}

impl Drop for McpServerHandle {
    fn drop(&mut self) {
        self.shutdown_now();
    }
}

pub async fn start_mcp_server(
    config: McpConfig,
    registry: Arc<CommandRegistry>,
    writer: ProjectWriter,
    events: EventBus,
    capabilities: Arc<RwLock<BTreeSet<String>>>,
) -> Result<McpServerHandle, McpError> {
    clear_old_files(&config.manifest_dir);
    let (listener, addr) = http::bind_loopback().await?;
    let token = generate_session_token()?;
    let manifest_data = SessionManifest::new(addr.port(), token.clone());
    let manifest =
        ManifestGuard::write_atomic(&config.manifest_dir, MANIFEST_FILENAME, &manifest_data)?;
    let manifest_path = manifest.path().to_path_buf();
    let gateway = McpGateway::new(registry, writer, events, capabilities, config.call_timeout);
    let chat_keys = ChatKeys::default();
    let (shutdown_tx, server_task) = http::spawn_server(
        listener,
        addr.port(),
        token.clone(),
        chat_keys.clone(),
        config.max_body_bytes,
        gateway.clone(),
    );
    Ok(McpServerHandle {
        addr,
        token,
        manifest_path,
        manifest: Mutex::new(manifest),
        chat_keys,
        gateway,
        shutdown_tx: Mutex::new(Some(shutdown_tx)),
        server_task: Some(server_task),
    })
}
