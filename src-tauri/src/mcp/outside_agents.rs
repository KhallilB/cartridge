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
    /// Codex keeps the entry but does not start it.
    Disabled,
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutsideAgent {
    pub id: &'static str,
    pub installed: bool,
    /// Null for an agent that has to be connected again at each launch.
    pub registration: Option<Registration>,
}

/// Where agents and their settings live on this computer.
#[derive(Debug, Clone)]
pub struct AgentPlaces {
    pub bin_dirs: Vec<PathBuf>,
    pub claude_config: PathBuf,
    pub codex_config: PathBuf,
}

impl AgentPlaces {
    pub fn on_this_computer() -> Option<Self> {
        let folder = |name: &str| {
            env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let home = folder("HOME").or_else(|| folder("USERPROFILE"))?;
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
        Some(Self {
            bin_dirs,
            claude_config: folder("CLAUDE_CONFIG_DIR")
                .unwrap_or_else(|| home.clone())
                .join(".claude.json"),
            codex_config: folder("CODEX_HOME")
                .unwrap_or_else(|| home.join(".codex"))
                .join("config.toml"),
        })
    }

    /// Looks for the file only; running an outside program needs its own decision (ADR-0001).
    fn has_program(&self, name: &str) -> bool {
        let endings: &[&str] = if cfg!(windows) {
            &[".exe", ".cmd"]
        } else {
            &[""]
        };
        let mut files = self.bin_dirs.iter().flat_map(|dir| {
            endings
                .iter()
                .map(move |ending| dir.join(format!("{name}{ending}")))
        });
        files.any(|file| is_program(&file))
    }
}

#[cfg(unix)]
fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_program(path: &Path) -> bool {
    path.is_file()
}

#[derive(Default, Deserialize)]
struct ServerEntry {
    #[serde(default)]
    command: String,
    #[serde(default)]
    args: Vec<String>,
    /// Codex only; absent means on.
    enabled: Option<bool>,
}

#[derive(Default, Deserialize)]
struct Servers {
    cartridge: Option<ServerEntry>,
}

#[derive(Deserialize)]
struct ClaudeSettings {
    #[serde(default, rename = "mcpServers")]
    servers: Servers,
}

#[derive(Deserialize)]
struct CodexSettings {
    #[serde(default, rename = "mcp_servers")]
    servers: Servers,
}

fn registration(
    config: &Path,
    connection: &McpConnection,
    parse: impl FnOnce(&str) -> Option<Servers>,
) -> Registration {
    let text = match fs::read_to_string(config) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Registration::None,
        Err(_) => return Registration::Unreadable,
    };
    let Some(servers) = parse(&text) else {
        return Registration::Unreadable;
    };
    let Some(entry) = servers.cartridge else {
        return Registration::None;
    };
    if entry.enabled == Some(false) {
        return Registration::Disabled;
    }
    // Without a helper beside the app, any helper that reads this session's file will do.
    let same_helper = connection
        .shim_path
        .as_ref()
        .is_none_or(|shim| *shim == entry.command);
    if same_helper && entry.args.contains(&connection.manifest_path) {
        Registration::Current
    } else {
        Registration::Outdated
    }
}

pub fn outside_agents(places: &AgentPlaces, connection: &McpConnection) -> Vec<OutsideAgent> {
    let claude = registration(&places.claude_config, connection, |text| {
        serde_json::from_str::<ClaudeSettings>(text)
            .ok()
            .map(|s| s.servers)
    });
    let codex = registration(&places.codex_config, connection, |text| {
        toml::from_str::<CodexSettings>(text)
            .ok()
            .map(|s| s.servers)
    });
    [
        ("claude", Some(claude)),
        ("codex", Some(codex)),
        ("agy", None),
    ]
    .map(|(id, registration)| OutsideAgent {
        id,
        installed: places.has_program(id),
        registration,
    })
    .into()
}

// Tauri-only on purpose: an MCP client has no need to know what else is installed.
#[tauri::command(async)]
pub fn mcp_outside_agents(
    server: State<'_, McpServerHandle>,
) -> Result<Vec<OutsideAgent>, ErrorPayload> {
    let places = AgentPlaces::on_this_computer().ok_or_else(|| ErrorPayload {
        code: "IO_ERROR".into(),
        message: "The home folder is not set.".into(),
    })?;
    Ok(outside_agents(&places, &current_connection(&server)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const SHIM: &str = "/Apps/Cartridge/mcp-stdio-shim";
    const MANIFEST: &str = "/Data/Cartridge/mcp-session.json";

    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("crt-agents-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("bin")).expect("temp home");
            Self(dir)
        }

        fn places(&self) -> AgentPlaces {
            AgentPlaces {
                bin_dirs: vec![self.0.join("missing"), self.0.join("bin")],
                claude_config: self.0.join(".claude.json"),
                codex_config: self.0.join("config.toml"),
            }
        }

        fn found(&self) -> Vec<(&'static str, bool, Option<Registration>)> {
            let connection = McpConnection {
                url: "http://127.0.0.1:4242/mcp".into(),
                manifest_path: MANIFEST.into(),
                shim_path: Some(SHIM.into()),
            };
            let agents = outside_agents(&self.places(), &connection);
            let row = |a: OutsideAgent| (a.id, a.installed, a.registration);
            agents.into_iter().map(row).collect()
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[cfg(unix)]
    #[test]
    fn finds_programs_on_disk_without_running_them() {
        use std::os::unix::fs::PermissionsExt;
        let home = Home::new("programs");
        let ran = home.0.join("ran");
        let program = |name: &str, mode: u32| {
            let path = home.0.join("bin").join(name);
            fs::write(&path, format!("#!/bin/sh\ntouch '{}'\n", ran.display())).expect("program");
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).expect("mode");
        };
        program("claude", 0o755);
        program("codex", 0o644);

        assert_eq!(
            home.found(),
            vec![
                ("claude", true, Some(Registration::None)),
                ("codex", false, Some(Registration::None)),
                ("agy", false, None),
            ]
        );
        assert!(!ran.exists());
    }

    #[test]
    fn tells_a_current_connection_from_an_old_or_unreadable_one() {
        let home = Home::new("registered");
        let places = home.places();
        let states = || {
            let found = home.found();
            (found[0].2, found[1].2)
        };
        let write = |shim: &str, manifest: &str| {
            let claude = serde_json::json!({ "mcpServers": { "cartridge": {
                "command": shim, "args": ["--manifest", manifest]
            }}});
            fs::write(&places.claude_config, claude.to_string()).expect("claude");
            let codex = format!(
                "[mcp_servers.cartridge]\ncommand = '{shim}'\nargs = ['--manifest', '{manifest}']\n"
            );
            fs::write(&places.codex_config, codex).expect("codex");
        };

        write(SHIM, MANIFEST);
        assert_eq!(
            states(),
            (Some(Registration::Current), Some(Registration::Current))
        );
        write("/Old/mcp-stdio-shim", MANIFEST);
        assert_eq!(
            states(),
            (Some(Registration::Outdated), Some(Registration::Outdated))
        );
        write(SHIM, "/Old/mcp-session.json");
        assert_eq!(
            states(),
            (Some(Registration::Outdated), Some(Registration::Outdated))
        );

        write(SHIM, MANIFEST);
        let codex = fs::read_to_string(&places.codex_config).expect("codex");
        fs::write(&places.codex_config, codex + "enabled = false\n").expect("codex");
        assert_eq!(states().1, Some(Registration::Disabled));

        fs::write(&places.claude_config, "{ not json").expect("claude");
        fs::write(&places.codex_config, "not = = toml").expect("codex");
        assert_eq!(
            states(),
            (
                Some(Registration::Unreadable),
                Some(Registration::Unreadable)
            )
        );
    }
}
