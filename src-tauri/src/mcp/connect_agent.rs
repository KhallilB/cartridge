use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde_json::value::RawValue;
use serde_json::{json, Value};
use tauri::State;
use toml_edit::{value, Array, DocumentMut, Item, Table};

use crate::mcp::connection::{current_connection, McpConnection};
use crate::mcp::outside_agents::{outside_agents, AgentPlaces, ConnectableAgent, OutsideAgent};
use crate::mcp::McpServerHandle;
use crate::runtime::registry::ErrorPayload;

fn refuse(code: &str, message: impl Into<String>) -> ErrorPayload {
    ErrorPayload {
        code: code.into(),
        message: message.into(),
    }
}

/// Adds or replaces the `cartridge` entry in one agent's settings, and nothing else (ADR-0014).
pub fn connect(
    agent: ConnectableAgent,
    places: &AgentPlaces,
    connection: &McpConnection,
) -> Result<(), ErrorPayload> {
    let shim = connection.shim_path.as_deref().ok_or_else(|| {
        refuse(
            "SHIM_MISSING",
            "The mcp-stdio-shim helper is not beside the app.",
        )
    })?;
    let manifest = connection.manifest_path.as_str();
    let path = match agent {
        ConnectableAgent::Claude => &places.claude_config,
        ConnectableAgent::Codex => &places.codex_config,
        ConnectableAgent::Agy => &places.agy_config,
    };
    let args = ["--manifest", manifest];
    update_file(path, |text| {
        let edited = match agent {
            ConnectableAgent::Claude => {
                let entry = json!({ "type": "stdio", "command": shim, "args": args });
                with_json_entry(text, &entry)
            }
            ConnectableAgent::Codex => with_codex_entry(text, shim, manifest),
            ConnectableAgent::Agy => {
                let entry = json!({ "command": shim, "args": args, "disabled": false });
                with_json_entry(text, &entry)
            }
        };
        edited.ok_or_else(|| {
            let message = format!(
                "{} has a mistake in it. Nothing was changed.",
                path.display()
            );
            refuse("INVALID_CONFIG", message)
        })
    })
}

type Members<'a> = BTreeMap<String, &'a RawValue>;

fn with_json_entry(text: &str, entry: &Value) -> Option<String> {
    let text = if text.trim().is_empty() { "{}" } else { text };
    let entry = entry.to_string();
    let root: Members = serde_json::from_str(text).ok()?;
    let servers = root.get("mcpServers").map_or("{}", |raw| raw.get());
    let members: Members = serde_json::from_str(servers).ok()?;
    let servers = set_member(servers, &members, "cartridge", &entry)?;
    set_member(text, &root, "mcpServers", &servers)
}

/// Edits the text in place: writing the whole file back would reorder keys and round numbers.
fn set_member(object: &str, members: &Members, key: &str, json: &str) -> Option<String> {
    let (start, end, new) = match members.get(key) {
        Some(old) => {
            let start = (old.get().as_ptr() as usize).checked_sub(object.as_ptr() as usize)?;
            (start, start.checked_add(old.get().len())?, json.to_owned())
        }
        None => {
            let start = object.find('{')?.checked_add(1)?;
            let comma = if members.is_empty() { "" } else { "," };
            (start, start, format!("\"{key}\":{json}{comma}"))
        }
    };
    Some(format!(
        "{}{new}{}",
        object.get(..start)?,
        object.get(end..)?
    ))
}

fn with_codex_entry(text: &str, shim: &str, manifest: &str) -> Option<String> {
    let mut settings: DocumentMut = text.parse().ok()?;
    let mut servers = Table::new();
    servers.set_implicit(true);
    let servers = settings
        .entry("mcp_servers")
        .or_insert(Item::Table(servers))
        .as_table_like_mut()?;
    let mut entry = Table::new();
    entry.insert("command", value(shim));
    entry.insert("args", value(Array::from_iter(["--manifest", manifest])));
    servers.insert("cartridge", Item::Table(entry));
    Some(settings.to_string())
}

fn update_file(
    path: &Path,
    edit: impl FnOnce(&str) -> Result<String, ErrorPayload>,
) -> Result<(), ErrorPayload> {
    let failed = |e: io::Error| {
        refuse(
            "IO_ERROR",
            format!("{} was not changed: {e}", path.display()),
        )
    };
    // Settings are often a link into a dotfiles folder, and a rename would replace the link.
    let target = match fs::canonicalize(path) {
        Ok(target) => target,
        Err(e) if e.kind() == ErrorKind::NotFound && !path.is_symlink() => path.to_owned(),
        Err(e) => return Err(failed(e)),
    };
    let before = read_if_present(&target).map_err(failed)?;
    let after = edit(before.as_deref().unwrap_or_default())?;
    if before.as_ref() == Some(&after) {
        return Ok(());
    }

    let staged = Staged::write(&target, &after).map_err(failed)?;
    // The agent may have saved while this ran, and its version must win.
    if read_if_present(&target).map_err(failed)? != before {
        let message = "The agent saved its settings at the same moment. Try again.";
        return Err(refuse("CONFIG_CHANGED", message));
    }
    fs::rename(&staged.0, &target).map_err(failed)
}

fn read_if_present(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// A finished copy beside the settings file, removed unless it was renamed into place.
struct Staged(PathBuf);

impl Staged {
    fn write(target: &Path, text: &str) -> io::Result<Self> {
        if let Some(folder) = target.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut name = target.file_name().unwrap_or_default().to_owned();
        name.push(format!(".cartridge-{}.tmp", std::process::id()));
        let path = target.with_file_name(name);

        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        // These files can hold keys, so the copy is private from the start.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&path)?;
        let staged = Self(path);
        file.write_all(text.as_bytes())?;
        if let Ok(existing) = fs::metadata(target) {
            file.set_permissions(existing.permissions())?;
        }
        file.sync_all()?;
        Ok(staged)
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

// Tauri-only on purpose: an agent must never be able to edit another agent's settings.
#[tauri::command(async)]
pub fn mcp_connect_agent(
    agent: ConnectableAgent,
    server: State<'_, McpServerHandle>,
) -> Result<OutsideAgent, ErrorPayload> {
    let places = AgentPlaces::on_this_computer()?;
    let connection = current_connection(&server);
    connect(agent, &places, &connection)?;
    let found = outside_agents(&places, &connection);
    let updated = found.into_iter().find(|a| a.id == agent.id());
    updated.ok_or_else(|| refuse("INTERNAL", "The agent was not found again."))
}

#[cfg(test)]
#[path = "connect_agent_tests.rs"]
mod tests;
