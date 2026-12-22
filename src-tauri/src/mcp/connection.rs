use std::path::Path;

use serde::Serialize;
use tauri::State;

use crate::mcp::McpServerHandle;

/// How an external client reaches this session; never carries the bearer token.
#[derive(Debug, Serialize)]
pub struct McpConnection {
    pub url: String,
    pub manifest_path: String,
    pub shim_path: Option<String>,
}

impl McpServerHandle {
    pub fn connection(&self, bin_dir: &Path) -> McpConnection {
        let shim = bin_dir.join(format!("mcp-stdio-shim{}", std::env::consts::EXE_SUFFIX));
        McpConnection {
            url: format!("http://{}/mcp", self.addr()),
            manifest_path: self.manifest_path().to_string_lossy().into_owned(),
            shim_path: shim.is_file().then(|| shim.to_string_lossy().into_owned()),
        }
    }
}

pub(crate) fn current_connection(server: &McpServerHandle) -> McpConnection {
    let exe = std::env::current_exe().unwrap_or_default();
    server.connection(exe.parent().unwrap_or(Path::new("")))
}

// Tauri-only on purpose: registry commands are also callable by MCP clients.
#[tauri::command]
pub fn mcp_connection(server: State<'_, McpServerHandle>) -> McpConnection {
    current_connection(&server)
}

#[tauri::command]
pub fn mcp_session_token(server: State<'_, McpServerHandle>) -> String {
    server.session_token().to_owned()
}

#[tauri::command]
pub fn mcp_cancel(server: State<'_, McpServerHandle>) {
    server.cancel_in_flight();
}
