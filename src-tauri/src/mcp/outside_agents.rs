use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::mcp::connection::{current_connection, McpConnection};
use crate::mcp::McpServerHandle;
use crate::runtime::registry::ErrorPayload;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Registration {
    None,
    Current,
    /// Points at another copy of Cartridge, such as an old install.
    Outdated,
    /// The agent keeps the entry but does not start it.
    Disabled,
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutsideAgent {
    pub id: &'static str,
    pub installed: bool,
    pub registration: Registration,
}

/// An agent whose settings file can point it at Cartridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectableAgent {
    Claude,
    Codex,
    Agy,
}

impl ConnectableAgent {
    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Agy => "agy",
        }
    }
}

/// Where agents and their settings live on this computer.
#[derive(Debug, Clone)]
pub struct AgentPlaces {
    pub bin_dirs: Vec<PathBuf>,
    pub claude_config: PathBuf,
    pub codex_config: PathBuf,
    pub agy_config: PathBuf,
}

impl AgentPlaces {
    pub fn on_this_computer() -> Result<Self, ErrorPayload> {
        let folder = |name: &str| {
            env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let home = folder("HOME")
            .or_else(|| folder("USERPROFILE"))
            .ok_or_else(|| ErrorPayload {
                code: "IO_ERROR".into(),
                message: "The home folder is not set.".into(),
            })?;
        let path = env::var_os("PATH").unwrap_or_default();
        let mut bin_dirs: Vec<PathBuf> = env::split_paths(&path).collect();
        // An app opened from Finder gets a short PATH without these.
        bin_dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
        let in_home = [
            ".local/bin",
            ".claude/local",
            ".npm-global/bin",
            ".bun/bin",
            ".cargo/bin",
        ];
        bin_dirs.extend(in_home.map(|dir| home.join(dir)));
        bin_dirs.extend(version_manager_dirs(&home, folder));
        Ok(Self {
            bin_dirs,
            claude_config: folder("CLAUDE_CONFIG_DIR")
                .unwrap_or_else(|| home.clone())
                .join(".claude.json"),
            codex_config: folder("CODEX_HOME")
                .unwrap_or_else(|| home.join(".codex"))
                .join("config.toml"),
            agy_config: home.join(".gemini/config/mcp_config.json"),
        })
    }

    /// Looks for the file only; only `agent/cli/` may start one (ADR-0022).
    pub(crate) fn find_program(&self, name: &str) -> Option<PathBuf> {
        let names = file_names(name, cfg!(windows));
        let mut files = self
            .bin_dirs
            .iter()
            .flat_map(|dir| names.iter().map(move |name| dir.join(name)));
        files.find(|file| is_program(file))
    }
}

/// Program folders of version managers, newest version first. Finder's PATH has none of them.
fn version_manager_dirs(home: &Path, folder: impl Fn(&str) -> Option<PathBuf>) -> Vec<PathBuf> {
    let at = |name: &str, default: &str| folder(name).unwrap_or_else(|| home.join(default));
    let node_versions = [
        (at("NVM_DIR", ".nvm").join("versions/node"), "bin"),
        (
            at("FNM_DIR", ".local/share/fnm").join("node-versions"),
            "installation/bin",
        ),
        (
            home.join("Library/Application Support/fnm/node-versions"),
            "installation/bin",
        ),
    ];
    // These two keep every tool's versions, one folder per tool.
    let tools = [
        at("MISE_DATA_DIR", ".local/share/mise"),
        at("ASDF_DATA_DIR", ".asdf"),
    ];
    let tools = tools.iter().flat_map(|dir| entries(&dir.join("installs")));

    let mut found: Vec<(Vec<u64>, PathBuf)> = node_versions
        .into_iter()
        .chain(tools.map(|tool| (tool, "bin")))
        .flat_map(|(dir, bin)| {
            let versions = entries(&dir).into_iter();
            versions.map(move |dir| (version_of(&dir), dir.join(bin)))
        })
        .collect();
    found.sort_by(|a, b| b.cmp(a));

    let pnpm = ["Library/pnpm", ".local/share/pnpm"].map(|dir| home.join(dir));
    let pnpm = folder("PNPM_HOME").into_iter().chain(pnpm);
    let one_folder = std::iter::once(at("VOLTA_HOME", ".volta").join("bin"))
        .chain(pnpm.flat_map(|dir| [dir.join("bin"), dir]));
    found
        .into_iter()
        .map(|(_, dir)| dir)
        .chain(one_folder)
        .collect()
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .map(|found| found.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default()
}

/// Numbers compare as numbers, so 25.10 is newer than 25.8. A name such as `latest` comes last.
fn version_of(dir: &Path) -> Vec<u64> {
    let name = dir.file_name().unwrap_or_default().to_string_lossy();
    let parts = name.trim_start_matches('v').split('.');
    parts.map_while(|part| part.parse().ok()).collect()
}

/// Windows adds an ending only to a name that has none.
fn file_names(name: &str, windows: bool) -> Vec<String> {
    if windows && Path::new(name).extension().is_none() {
        [".exe", ".cmd"]
            .map(|ending| format!("{name}{ending}"))
            .to_vec()
    } else {
        vec![name.to_owned()]
    }
}

#[cfg(unix)]
pub(crate) fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
pub(crate) fn is_program(path: &Path) -> bool {
    path.is_file()
}

#[derive(Default, Deserialize)]
struct HelperEnv {
    #[serde(default, rename = "CARTRIDGE_MCP_MANIFEST")]
    manifest: String,
}

#[derive(Default, Deserialize)]
struct ServerEntry {
    #[serde(default)]
    command: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: HelperEnv,
    /// Codex only; absent means on.
    enabled: Option<bool>,
    /// agy only.
    disabled: Option<bool>,
}

#[derive(Default, Deserialize)]
struct Servers {
    cartridge: Option<ServerEntry>,
}

#[derive(Deserialize)]
struct JsonSettings {
    #[serde(default, rename = "mcpServers")]
    servers: Servers,
}

#[derive(Deserialize)]
struct CodexSettings {
    #[serde(default, rename = "mcp_servers")]
    servers: Servers,
}

/// Without a helper beside the app, any other one will do if it is there to start.
fn starts_helper(places: &AgentPlaces, command: &str, shim: Option<&str>) -> bool {
    let is_bare_name = Path::new(command).components().count() == 1;
    let program = if is_bare_name {
        places.find_program(command)
    } else {
        Some(command.into())
    };
    let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    program.is_some_and(|program| match shim {
        Some(shim) => real(&program) == real(Path::new(shim)),
        None => is_program(&program),
    })
}

/// Same order as the helper: last argument, environment, then the place the app writes to.
fn reads_session(ServerEntry { args, env, .. }: &ServerEntry, manifest: &str) -> bool {
    let path_at = |(at, arg): (usize, &String)| match arg.strip_prefix("--manifest=") {
        Some(path) => Some(path.to_owned()),
        None if arg == "--manifest" => args.get(at + 1).cloned(),
        None => None,
    };
    let path = args.iter().enumerate().rev().find_map(path_at);
    let path = path.unwrap_or_else(|| env.manifest.clone());
    path.is_empty() || path == manifest
}

fn registration(
    places: &AgentPlaces,
    config: &Path,
    connection: &McpConnection,
    parse: impl FnOnce(&str) -> Option<Servers>,
    off_by_disabled: bool,
) -> Registration {
    let text = match fs::read_to_string(config) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Registration::None,
        Err(_) => return Registration::Unreadable,
    };
    if text.trim().is_empty() {
        return Registration::None;
    }
    let Some(servers) = parse(&text) else {
        return Registration::Unreadable;
    };
    let Some(entry) = servers.cartridge else {
        return Registration::None;
    };
    let disabled = off_by_disabled && entry.disabled == Some(true);
    if entry.enabled == Some(false) || disabled {
        return Registration::Disabled;
    }
    let starts = starts_helper(places, &entry.command, connection.shim_path.as_deref());
    if starts && reads_session(&entry, &connection.manifest_path) {
        Registration::Current
    } else {
        Registration::Outdated
    }
}

/// Claude Code and agy both keep their servers under `mcpServers`.
fn json_servers(text: &str) -> Option<Servers> {
    let settings = serde_json::from_str::<JsonSettings>(text).ok();
    settings.map(|settings| settings.servers)
}

pub fn outside_agents(places: &AgentPlaces, connection: &McpConnection) -> Vec<OutsideAgent> {
    let claude = registration(
        places,
        &places.claude_config,
        connection,
        json_servers,
        false,
    );
    let agy = registration(places, &places.agy_config, connection, json_servers, true);
    let codex_servers = |text: &str| {
        let settings = toml::from_str::<CodexSettings>(text).ok();
        settings.map(|settings| settings.servers)
    };
    let codex = registration(
        places,
        &places.codex_config,
        connection,
        codex_servers,
        false,
    );
    [("claude", claude), ("codex", codex), ("agy", agy)]
        .map(|(id, registration)| OutsideAgent {
            id,
            installed: places.find_program(id).is_some(),
            registration,
        })
        .into()
}

// Tauri-only on purpose: an MCP client has no need to know what else is installed.
#[tauri::command(async)]
pub fn mcp_outside_agents(
    server: State<'_, McpServerHandle>,
) -> Result<Vec<OutsideAgent>, ErrorPayload> {
    let places = AgentPlaces::on_this_computer()?;
    Ok(outside_agents(&places, &current_connection(&server)))
}

#[cfg(test)]
#[path = "outside_agents_tests.rs"]
mod tests;
