use super::*;
use std::fs;

const SHIM: &str = "/Apps/Cartridge/mcp-stdio-shim";
const MANIFEST: &str = "/Data/Cartridge/mcp-session.json";

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("crt-agents-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("bin")).expect("temp home");
        Self(dir)
    }

    fn places(&self) -> AgentPlaces {
        AgentPlaces {
            bin_dirs: vec![self.0.join("missing"), self.0.join("bin")],
            claude_config: self.0.join(".claude.json"),
            codex_config: self.0.join("config.toml"),
            agy_config: self.0.join("mcp_config.json"),
        }
    }

    fn found(&self) -> Vec<(&'static str, bool, Registration)> {
        self.found_beside(Some(SHIM))
    }

    fn found_beside(&self, shim: Option<&str>) -> Vec<(&'static str, bool, Registration)> {
        let connection = McpConnection {
            url: "http://127.0.0.1:4242/mcp".into(),
            manifest_path: MANIFEST.into(),
            shim_path: shim.map(Into::into),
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
            ("claude", true, Registration::None),
            ("codex", false, Registration::None),
            ("agy", false, Registration::None),
        ]
    );
    assert!(!ran.exists());
}

/// Puts a program that can run in `dir` and returns its path.
fn install(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(format!("{name}{}", env::consts::EXE_SUFFIX));
    fs::create_dir_all(dir).expect("program folder");
    fs::write(&path, "").expect("program");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("mode");
    }
    path
}

#[test]
fn finds_a_program_that_a_version_manager_installed() {
    for dir in [
        ".local/share/mise/installs/node/25.8.1/bin",
        ".local/share/mise/installs/npm-openai-codex/0.179.0/bin",
        ".nvm/versions/node/v22.1.0/bin",
        ".local/share/fnm/node-versions/v22.1.0/installation/bin",
        "Library/Application Support/fnm/node-versions/v22.1.0/installation/bin",
        ".asdf/installs/nodejs/22.1.0/bin",
        ".volta/bin",
        "Library/pnpm",
        ".local/share/pnpm/bin",
    ] {
        let home = Home::new("managed");
        let codex = install(&home.0.join(dir), "codex");
        let places = AgentPlaces {
            bin_dirs: version_manager_dirs(&home.0, |_| None),
            ..home.places()
        };
        assert_eq!(places.find_program("codex"), Some(codex), "{dir}");
    }
}

#[test]
fn prefers_the_newest_version_wherever_the_manager_keeps_it() {
    let home = Home::new("newest");
    let moved = home.0.join("elsewhere");
    install(&moved.join("installs/node/9.11.2/bin"), "codex");
    install(&moved.join("installs/node/25.8.1/bin"), "codex");
    let newest = install(&moved.join("installs/node/25.10.0/bin"), "codex");
    let places = AgentPlaces {
        bin_dirs: version_manager_dirs(&home.0, |name| {
            (name == "MISE_DATA_DIR").then(|| moved.clone())
        }),
        ..home.places()
    };
    assert_eq!(places.find_program("codex"), Some(newest));
}

#[test]
fn looks_for_the_files_a_program_name_can_mean() {
    assert_eq!(file_names("codex", true), ["codex.exe", "codex.cmd"]);
    assert_eq!(
        file_names("mcp-stdio-shim.exe", true),
        ["mcp-stdio-shim.exe"]
    );
    assert_eq!(file_names("codex", false), ["codex"]);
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
    assert_eq!(states(), (Registration::Current, Registration::Current));
    write("/Old/mcp-stdio-shim", MANIFEST);
    assert_eq!(states(), (Registration::Outdated, Registration::Outdated));
    write(SHIM, "/Old/mcp-session.json");
    assert_eq!(states(), (Registration::Outdated, Registration::Outdated));

    write(SHIM, MANIFEST);
    let codex = fs::read_to_string(&places.codex_config).expect("codex");
    fs::write(&places.codex_config, codex + "enabled = false\n").expect("codex");
    assert_eq!(states().1, Registration::Disabled);

    fs::write(&places.claude_config, "{ not json").expect("claude");
    fs::write(&places.codex_config, "not = = toml").expect("codex");
    assert_eq!(
        states(),
        (Registration::Unreadable, Registration::Unreadable)
    );
}

#[cfg(unix)]
#[test]
fn knows_this_helper_however_it_is_started() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new("started");
    let helper = home.0.join("app-helper");
    fs::write(&helper, "").expect("helper");
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o755)).expect("mode");
    let linked = home.0.join("bin/mcp-stdio-shim");
    std::os::unix::fs::symlink(&helper, &linked).expect("link");
    let helper = helper.to_str().expect("path");
    let linked = linked.to_str().expect("path");

    let joined = format!("--manifest={MANIFEST}");
    let current = Registration::Current;
    let outdated = Registration::Outdated;
    for (command, args, expected) in [
        (helper, vec![joined.as_str()], current),
        // The helper then reads the standard place, where the app always writes.
        (helper, vec![], current),
        (linked, vec!["--manifest", MANIFEST], current),
        ("mcp-stdio-shim", vec!["--manifest", MANIFEST], current),
        ("another-helper", vec!["--manifest", MANIFEST], outdated),
        (helper, vec!["--manifest=/Old/mcp-session.json"], outdated),
        // The helper uses the last one.
        (
            helper,
            vec!["--manifest", "/Old/mcp-session.json", &joined],
            current,
        ),
    ] {
        let entry = serde_json::json!({ "command": command, "args": args });
        let claude = serde_json::json!({ "mcpServers": { "cartridge": entry } });
        fs::write(home.places().claude_config, claude.to_string()).expect("claude");
        assert_eq!(home.found_beside(Some(helper))[0].2, expected, "{entry}");
    }

    // A path in the environment counts only when the arguments give none.
    for (manifest, args, expected) in [
        ("/Old/mcp-session.json", vec![], outdated),
        (
            "/Old/mcp-session.json",
            vec!["--manifest", MANIFEST],
            current,
        ),
        (MANIFEST, vec![], current),
        ("", vec![], current),
    ] {
        let env = serde_json::json!({ "CARTRIDGE_MCP_MANIFEST": manifest, "OTHER": "1" });
        let entry = serde_json::json!({ "command": helper, "args": args, "env": env });
        let claude = serde_json::json!({ "mcpServers": { "cartridge": entry } });
        fs::write(home.places().claude_config, claude.to_string()).expect("claude");
        assert_eq!(home.found_beside(Some(helper))[0].2, expected, "{entry}");
    }

    // With no helper beside the app, any other one will do if it is there to start.
    for (command, expected) in [(helper, current), ("/Gone/mcp-stdio-shim", outdated)] {
        let entry = serde_json::json!({ "command": command, "args": ["--manifest", MANIFEST] });
        let claude = serde_json::json!({ "mcpServers": { "cartridge": entry } });
        fs::write(home.places().claude_config, claude.to_string()).expect("claude");
        assert_eq!(home.found_beside(None)[0].2, expected, "{entry}");
    }
}

#[test]
fn reads_agys_entry_and_whether_it_is_turned_off() {
    let home = Home::new("agy");
    let write = |disabled: bool| {
        let entry = serde_json::json!({
            "command": SHIM, "args": ["--manifest", MANIFEST], "disabled": disabled
        });
        let settings = serde_json::json!({ "mcpServers": { "cartridge": entry } });
        fs::write(home.places().agy_config, settings.to_string()).expect("agy");
    };

    write(false);
    assert_eq!(home.found()[2].2, Registration::Current);
    write(true);
    assert_eq!(home.found()[2].2, Registration::Disabled);
}

#[test]
fn a_blank_settings_file_holds_no_servers() {
    let home = Home::new("blank");
    let places = home.places();
    // agy leaves an empty file behind until something is in it.
    for blank in ["", " \n"] {
        fs::write(&places.agy_config, blank).expect("agy");
        fs::write(&places.claude_config, blank).expect("claude");
        let found = home.found();
        assert_eq!(found[0].2, Registration::None);
        assert_eq!(found[2].2, Registration::None);
    }
}

#[test]
fn only_agys_entry_is_turned_off_by_disabled() {
    let home = Home::new("disabled");
    let places = home.places();
    let write = |disabled: serde_json::Value| {
        let entry = serde_json::json!({
            "command": "/Old/mcp-stdio-shim", "disabled": disabled
        });
        let settings = serde_json::json!({ "mcpServers": { "cartridge": entry } });
        fs::write(&places.claude_config, settings.to_string()).expect("claude");
        fs::write(&places.agy_config, settings.to_string()).expect("agy");
    };

    write(serde_json::Value::Null);
    let found = home.found();
    assert_eq!(found[0].2, Registration::Outdated);
    assert_eq!(found[2].2, Registration::Outdated);

    write(true.into());
    let found = home.found();
    assert_eq!(found[0].2, Registration::Outdated);
    assert_eq!(found[2].2, Registration::Disabled);
}
