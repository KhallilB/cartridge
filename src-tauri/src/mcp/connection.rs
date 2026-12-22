use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Value};
use tauri::State;

use crate::mcp::McpServerHandle;
use crate::runtime::registry::ErrorPayload;

/// How an external client reaches this session; never carries the bearer token.
#[derive(Debug, Serialize)]
pub struct McpConnection {
    pub url: String,
    pub manifest_path: String,
    pub shim_path: Option<String>,
}

/// Detection and registration state for an external MCP client config file.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct McpClientStatus {
    pub id: String,
    pub label: String,
    pub config_path: String,
    pub detected: bool,
    pub registered: bool,
    pub shim_ready: bool,
    pub entry_preview: String,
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

pub(crate) fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn claude_entry(shim_path: &str, manifest_path: &str) -> Value {
    json!({
        "type": "stdio",
        "command": shim_path,
        "args": ["--manifest", manifest_path]
    })
}

fn codex_table(shim_path: &str, manifest_path: &str) -> toml::value::Table {
    let mut table = toml::value::Table::new();
    table.insert("command".into(), toml::Value::String(shim_path.into()));
    table.insert(
        "args".into(),
        toml::Value::Array(vec![
            toml::Value::String("--manifest".into()),
            toml::Value::String(manifest_path.into()),
        ]),
    );
    table
}

pub(crate) fn inspect_claude(home: &Path, conn: &McpConnection) -> McpClientStatus {
    let config_path = home.join(".claude.json");
    let detected = config_path.is_file() || home.join(".claude").is_dir();
    let shim_display = conn.shim_path.as_deref().unwrap_or("mcp-stdio-shim");
    let entry = claude_entry(shim_display, &conn.manifest_path);
    let registered = fs::read_to_string(&config_path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("mcpServers")?.get("cartridge").cloned())
        .is_some();
    let preview = serde_json::to_string_pretty(&json!({ "mcpServers": { "cartridge": entry } }))
        .unwrap_or_default();
    McpClientStatus {
        id: "claude".into(),
        label: "Claude Code".into(),
        config_path: config_path.to_string_lossy().into_owned(),
        detected,
        registered,
        shim_ready: conn.shim_path.is_some(),
        entry_preview: preview,
    }
}

pub(crate) fn inspect_codex(home: &Path, conn: &McpConnection) -> McpClientStatus {
    let codex_dir = home.join(".codex");
    let config_path = codex_dir.join("config.toml");
    let detected = config_path.is_file() || codex_dir.is_dir();
    let shim_display = conn.shim_path.as_deref().unwrap_or("mcp-stdio-shim");
    let registered = fs::read_to_string(&config_path)
        .ok()
        .and_then(|s| toml::from_str::<toml::Value>(&s).ok())
        .and_then(|v| v.get("mcp_servers")?.get("cartridge").cloned())
        .is_some();
    let mut root = toml::value::Table::new();
    let mut servers = toml::value::Table::new();
    servers.insert(
        "cartridge".into(),
        toml::Value::Table(codex_table(shim_display, &conn.manifest_path)),
    );
    root.insert("mcp_servers".into(), toml::Value::Table(servers));
    let preview = toml::to_string_pretty(&toml::Value::Table(root)).unwrap_or_default();
    McpClientStatus {
        id: "codex".into(),
        label: "Codex CLI".into(),
        config_path: config_path.to_string_lossy().into_owned(),
        detected,
        registered,
        shim_ready: conn.shim_path.is_some(),
        entry_preview: preview.trim_end().into(),
    }
}

fn write_atomic(path: &Path, contents: &str) -> Result<(), ErrorPayload> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| ErrorPayload {
            code: "IO_ERROR".into(),
            message: format!("failed to create config directory: {e}"),
        })?;
    }
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .ok()
            .map(|m| m.permissions().mode() & 0o777)
            .unwrap_or(0o600)
    };
    let tmp = path.with_extension("cartridge.tmp");
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(mode);
    }
    let mut file = opts.open(&tmp).map_err(|e| ErrorPayload {
        code: "IO_ERROR".into(),
        message: format!("failed to write temporary config: {e}"),
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(fs::Permissions::from_mode(mode));
    }
    file.write_all(contents.as_bytes())
        .map_err(|e| ErrorPayload {
            code: "IO_ERROR".into(),
            message: format!("failed to write config contents: {e}"),
        })?;
    file.sync_all().ok();
    drop(file);
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        ErrorPayload {
            code: "IO_ERROR".into(),
            message: format!("failed to replace config file: {e}"),
        }
    })
}

fn register_client_at(
    home: &Path,
    client_id: &str,
    conn: &McpConnection,
) -> Result<McpClientStatus, ErrorPayload> {
    let shim_path = conn.shim_path.as_deref().ok_or_else(|| ErrorPayload {
        code: "SHIM_MISSING".into(),
        message: "mcp-stdio-shim is not beside Cartridge. Build it first before connecting.".into(),
    })?;
    match client_id {
        "claude" => {
            let path = home.join(".claude.json");
            let mut root = if path.is_file() {
                let raw = fs::read_to_string(&path).map_err(|e| ErrorPayload {
                    code: "IO_ERROR".into(),
                    message: format!("failed to read {}: {e}", path.display()),
                })?;
                serde_json::from_str::<Value>(&raw).map_err(|e| ErrorPayload {
                    code: "INVALID_CONFIG".into(),
                    message: format!("{} is not valid JSON: {e}", path.display()),
                })?
            } else {
                json!({})
            };
            let obj = root.as_object_mut().ok_or_else(|| ErrorPayload {
                code: "INVALID_CONFIG".into(),
                message: format!("{} must contain a JSON object at top level", path.display()),
            })?;
            let servers = obj
                .entry("mcpServers")
                .or_insert_with(|| json!({}))
                .as_object_mut()
                .ok_or_else(|| ErrorPayload {
                    code: "INVALID_CONFIG".into(),
                    message: "mcpServers in ~/.claude.json must be a JSON object".into(),
                })?;
            servers.insert(
                "cartridge".into(),
                claude_entry(shim_path, &conn.manifest_path),
            );
            let rendered = serde_json::to_string_pretty(&root).map_err(|e| ErrorPayload {
                code: "INTERNAL".into(),
                message: format!("failed to serialize config: {e}"),
            })?;
            write_atomic(&path, &format!("{rendered}\n"))?;
            Ok(inspect_claude(home, conn))
        }
        "codex" => {
            let path = home.join(".codex").join("config.toml");
            let mut root = if path.is_file() {
                let raw = fs::read_to_string(&path).map_err(|e| ErrorPayload {
                    code: "IO_ERROR".into(),
                    message: format!("failed to read {}: {e}", path.display()),
                })?;
                toml::from_str::<toml::Value>(&raw).map_err(|e| ErrorPayload {
                    code: "INVALID_CONFIG".into(),
                    message: format!("{} is not valid TOML: {e}", path.display()),
                })?
            } else {
                toml::Value::Table(toml::value::Table::new())
            };
            let table = root.as_table_mut().ok_or_else(|| ErrorPayload {
                code: "INVALID_CONFIG".into(),
                message: format!("{} must contain a TOML table at top level", path.display()),
            })?;
            let servers = table
                .entry("mcp_servers")
                .or_insert_with(|| toml::Value::Table(toml::value::Table::new()))
                .as_table_mut()
                .ok_or_else(|| ErrorPayload {
                    code: "INVALID_CONFIG".into(),
                    message: "mcp_servers in ~/.codex/config.toml must be a TOML table".into(),
                })?;
            servers.insert(
                "cartridge".into(),
                toml::Value::Table(codex_table(shim_path, &conn.manifest_path)),
            );
            let rendered = toml::to_string_pretty(&root).map_err(|e| ErrorPayload {
                code: "INTERNAL".into(),
                message: format!("failed to serialize config: {e}"),
            })?;
            write_atomic(&path, &rendered)?;
            Ok(inspect_codex(home, conn))
        }
        _ => Err(ErrorPayload {
            code: "INVALID_PARAMS".into(),
            message: format!("unsupported MCP client: {client_id}"),
        }),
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

#[tauri::command]
pub fn mcp_detect_clients(server: State<'_, McpServerHandle>) -> Vec<McpClientStatus> {
    let Some(home) = home_dir() else {
        return Vec::new();
    };
    let conn = current_connection(&server);
    vec![inspect_claude(&home, &conn), inspect_codex(&home, &conn)]
}

#[tauri::command]
pub fn mcp_register_client(
    client_id: String,
    server: State<'_, McpServerHandle>,
) -> Result<McpClientStatus, ErrorPayload> {
    let home = home_dir().ok_or_else(|| ErrorPayload {
        code: "IO_ERROR".into(),
        message: "home directory is not set".into(),
    })?;
    let conn = current_connection(&server);
    register_client_at(&home, &client_id, &conn)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("cartridge-mcp-reg-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp home");
        dir
    }

    #[test]
    fn registers_claude_and_codex_preserving_existing_config() {
        let home = temp_home("preserve");
        let conn = McpConnection {
            url: "http://127.0.0.1:4242/mcp".into(),
            manifest_path: "/app/mcp-session.json".into(),
            shim_path: Some("/app/mcp-stdio-shim".into()),
        };

        fs::write(
            home.join(".claude.json"),
            r#"{"theme":"dark","mcpServers":{"other":{"command":"foo"}}}"#,
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(home.join(".claude.json"), fs::Permissions::from_mode(0o600))
                .unwrap();
        }
        let claude = register_client_at(&home, "claude", &conn).unwrap();
        assert!(claude.registered);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(home.join(".claude.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        let parsed: Value =
            serde_json::from_str(&fs::read_to_string(home.join(".claude.json")).unwrap()).unwrap();
        assert_eq!(parsed["theme"], "dark");
        assert_eq!(parsed["mcpServers"]["other"]["command"], "foo");
        assert_eq!(
            parsed["mcpServers"]["cartridge"]["command"],
            "/app/mcp-stdio-shim"
        );

        fs::create_dir_all(home.join(".codex")).unwrap();
        fs::write(home.join(".codex/config.toml"), "model = \"o3\"\n").unwrap();
        let codex = register_client_at(&home, "codex", &conn).unwrap();
        assert!(codex.registered);
        let toml_val: toml::Value =
            toml::from_str(&fs::read_to_string(home.join(".codex/config.toml")).unwrap()).unwrap();
        assert_eq!(toml_val["model"].as_str(), Some("o3"));
        assert_eq!(
            toml_val["mcp_servers"]["cartridge"]["command"].as_str(),
            Some("/app/mcp-stdio-shim")
        );

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn fails_closed_when_shim_missing_or_config_invalid() {
        let home = temp_home("fail-closed");
        let no_shim = McpConnection {
            url: "http://127.0.0.1:4242/mcp".into(),
            manifest_path: "/app/mcp-session.json".into(),
            shim_path: None,
        };
        let err = register_client_at(&home, "claude", &no_shim).unwrap_err();
        assert_eq!(err.code, "SHIM_MISSING");

        let conn = McpConnection {
            shim_path: Some("/app/mcp-stdio-shim".into()),
            ..no_shim
        };
        fs::write(home.join(".claude.json"), "{not json").unwrap();
        let err = register_client_at(&home, "claude", &conn).unwrap_err();
        assert_eq!(err.code, "INVALID_CONFIG");
        assert_eq!(
            fs::read_to_string(home.join(".claude.json")).unwrap(),
            "{not json"
        );

        let _ = fs::remove_dir_all(&home);
    }
}
