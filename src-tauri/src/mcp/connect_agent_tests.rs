use std::fs;
use std::path::PathBuf;

use super::*;
use crate::mcp::outside_agents::{outside_agents, Registration};

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("crt-connect-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp home");
        Self(dir)
    }

    fn places(&self) -> AgentPlaces {
        AgentPlaces {
            bin_dirs: vec![],
            claude_config: self.0.join(".claude.json"),
            codex_config: self.0.join(".codex/config.toml"),
            agy_config: self.0.join(".gemini/config/mcp_config.json"),
        }
    }

    fn connect_all(&self) {
        use ConnectableAgent::{Agy, Claude, Codex};
        for agent in [Claude, Codex, Agy] {
            connect(agent, &self.places(), &connection()).expect("connected");
        }
        for agent in outside_agents(&self.places(), &connection()) {
            assert_eq!(agent.registration, Registration::Current, "{}", agent.id);
        }
    }

    fn file_count(&self) -> usize {
        fs::read_dir(&self.0).expect("home").count()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn connection() -> McpConnection {
    McpConnection {
        url: "http://127.0.0.1:4242/mcp".into(),
        manifest_path: "/Data/it's \"here\"/mcp-session.json".into(),
        shim_path: Some("/Apps/Cartridge/mcp-stdio-shim".into()),
    }
}

#[test]
fn connecting_changes_only_the_cartridge_entry() {
    let home = Home::new("keeps");
    let places = home.places();
    // Key order, spacing and long numbers must all survive.
    let before = "{ \"zeta\": 0.12345678901234567890,\n\t\"mcpServers\" : ";
    let other = r#"{"command":  "foo", "n": 1e2}"#;
    let after = ",\n  \"alpha\": {\"b\":1,\"a\":2} }\n";
    let claude =
        format!("{before}{{\"other\": {other}, \"cartridge\": {{\"url\": \"old\"}}}}{after}");
    fs::write(&places.claude_config, claude).expect("claude");
    fs::create_dir(home.0.join(".codex")).expect("folder");
    let codex = "# my notes\nmodel = \"o3\" # fast\n\n[mcp_servers.other]\ncommand = \"foo\"\n";
    fs::write(&places.codex_config, codex).expect("codex");

    let off = r#"{"command": "foo", "disabled": true}"#;
    fs::create_dir_all(home.0.join(".gemini/config")).expect("folder");
    let agy =
        format!(r#"{{"mcpServers": {{"other": {off}, "cartridge": {{"serverUrl": "old"}}}}}}"#);
    fs::write(&places.agy_config, agy).expect("agy");

    home.connect_all();

    let agy = fs::read_to_string(&places.agy_config).expect("agy");
    assert!(agy.contains(off) && !agy.contains("old"), "{agy}");
    let agy: serde_json::Value = serde_json::from_str(&agy).expect("JSON");
    let expected = json!({
        "command": "/Apps/Cartridge/mcp-stdio-shim",
        "args": ["--manifest", connection().manifest_path],
        "disabled": false,
    });
    assert_eq!(agy["mcpServers"]["cartridge"], expected);
    let claude = fs::read_to_string(&places.claude_config).expect("claude");
    assert!(
        claude.starts_with(before) && claude.ends_with(after),
        "{claude}"
    );
    assert!(claude.contains(other), "{claude}");
    assert!(!claude.contains("old"), "{claude}");
    let codex_now = fs::read_to_string(&places.codex_config).expect("codex");
    assert!(codex_now.starts_with(codex), "{codex_now}");
}

#[test]
fn connects_when_there_are_no_settings_or_no_servers_yet() {
    let home = Home::new("fresh");
    home.connect_all();
    let cases = [
        ("{}", ""),
        ("{\"theme\": \"dark\"}", "model = \"o3\"\n"),
        (
            "{\"mcpServers\": {}}",
            "mcp_servers = { other = { command = \"foo\" } }\n",
        ),
        (
            "{\"mcpServers\": {}}",
            "mcp_servers.other.command = \"foo\"\n",
        ),
        // Connecting an entry the user had turned off turns it back on.
        ("{}", "[mcp_servers.cartridge]\nenabled = false\n"),
    ];
    // agy leaves an empty file behind until something is in it.
    fs::create_dir_all(home.0.join(".gemini/config")).expect("folder");
    fs::write(home.places().agy_config, "").expect("agy");
    for (claude, codex) in cases {
        fs::write(home.places().claude_config, claude).expect("claude");
        fs::write(home.places().codex_config, codex).expect("codex");
        home.connect_all();
    }
}

#[test]
fn refuses_what_it_cannot_edit_safely_and_leaves_the_file_alone() {
    let home = Home::new("refuses");
    let places = home.places();
    fs::create_dir(home.0.join(".codex")).expect("folder");
    let cases = [
        (
            ConnectableAgent::Claude,
            &places.claude_config,
            "{ not json",
        ),
        (ConnectableAgent::Claude, &places.claude_config, "[]"),
        (
            ConnectableAgent::Claude,
            &places.claude_config,
            "{\"mcpServers\": []}",
        ),
        (
            ConnectableAgent::Codex,
            &places.codex_config,
            "not = = toml",
        ),
        (
            ConnectableAgent::Codex,
            &places.codex_config,
            "mcp_servers = 3\n",
        ),
    ];
    for (agent, path, text) in cases {
        fs::write(path, text).expect("settings");
        let err = connect(agent, &places, &connection()).expect_err(text);
        assert_eq!(err.code, "INVALID_CONFIG", "{text}");
        assert_eq!(fs::read_to_string(path).expect("settings"), text);
    }

    let no_helper = McpConnection {
        shim_path: None,
        ..connection()
    };
    let err = connect(ConnectableAgent::Claude, &places, &no_helper).expect_err("no helper");
    assert_eq!(err.code, "SHIM_MISSING");
}

#[test]
fn gives_way_when_the_agent_saves_its_settings_at_the_same_moment() {
    let home = Home::new("race");
    let path = home.places().claude_config;
    fs::write(&path, "first").expect("settings");

    let result = update_file(&path, |_| {
        fs::write(&path, "saved by the agent").expect("settings");
        Ok("ours".into())
    });

    assert_eq!(result.expect_err("changed").code, "CONFIG_CHANGED");
    assert_eq!(
        fs::read_to_string(&path).expect("settings"),
        "saved by the agent"
    );
    assert_eq!(home.file_count(), 1);
}

#[cfg(unix)]
#[test]
fn keeps_settings_private_and_follows_a_linked_file() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new("private");
    let mode = |path: &Path| fs::metadata(path).expect("meta").permissions().mode() & 0o777;
    home.connect_all();
    assert_eq!(mode(&home.places().claude_config), 0o600);

    let real = home.0.join("dotfiles.json");
    fs::write(&real, "{}").expect("settings");
    fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).expect("mode");
    fs::remove_file(home.places().claude_config).expect("remove");
    std::os::unix::fs::symlink(&real, home.places().claude_config).expect("link");
    home.connect_all();
    assert!(home.places().claude_config.is_symlink());
    assert!(fs::read_to_string(&real)
        .expect("settings")
        .contains("cartridge"));
    assert_eq!(mode(&real), 0o640);
}
