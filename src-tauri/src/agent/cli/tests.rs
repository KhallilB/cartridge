use std::env::consts::EXE_SUFFIX;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{find, AgentState, CliKind};
use crate::agent::config::{AgentConfigStore, AgentError};
use crate::agent::config_tests::MemorySecretStore;
use crate::agent::host_tests::setup_host;
use crate::mcp::outside_agents::AgentPlaces;

/// A file that can be started, as far as finding it goes.
fn put(folder: &tempfile::TempDir, name: &str) -> PathBuf {
    let path = folder.path().join(name);
    std::fs::write(&path, "#!/bin/sh\n").expect("file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let runnable = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&path, runnable).expect("permissions");
    }
    path
}

#[test]
fn an_agent_needs_its_program_and_cartridges_helper() {
    let folder = tempfile::tempdir().expect("folder");
    let places = AgentPlaces {
        bin_dirs: vec![folder.path().into()],
        claude_config: PathBuf::new(),
        codex_config: PathBuf::new(),
    };
    let helper = folder.path().join("helper");
    let find = || find(&places, CliKind::Codex, &helper, None);

    assert_eq!(find(), Err(AgentState::NotFound));
    if cfg!(windows) {
        put(&folder, "codex.cmd");
        assert!(matches!(find(), Err(AgentState::Unusable { .. })));
    }
    let program = put(&folder, &format!("codex{EXE_SUFFIX}"));
    assert_eq!(find(), Err(AgentState::HelperMissing));
    put(&folder, "helper");
    assert_eq!(find(), Ok(program));
}

#[test]
fn a_program_chosen_by_hand_serves_while_it_is_there() {
    let folder = tempfile::tempdir().expect("folder");
    let places = AgentPlaces {
        bin_dirs: Vec::new(),
        claude_config: PathBuf::new(),
        codex_config: PathBuf::new(),
    };
    let helper = put(&folder, "helper");
    let chosen = put(&folder, &format!("chosen{EXE_SUFFIX}"));
    let find = || find(&places, CliKind::Codex, &helper, Some(&chosen));

    assert_eq!(find(), Ok(chosen.clone()));
    std::fs::remove_file(&chosen).expect("removed, as by an update");
    assert_eq!(find(), Err(AgentState::NotFound));
}

#[tokio::test]
async fn only_a_program_that_starts_without_a_shell_can_be_chosen() {
    let (dir, host, ..) = setup_host("choose-program").await;
    let folder = tempfile::tempdir().expect("folder");
    let good = put(&folder, &format!("made-up{EXE_SUFFIX}"));
    let mut refused = vec![
        PathBuf::from("made-up"),
        folder.path().into(),
        folder.path().join("missing"),
    ];
    if cfg!(unix) {
        let plain = folder.path().join("not-a-program");
        std::fs::write(&plain, "#!/bin/sh\n").expect("file");
        // The system would hand this one to a shell.
        let headerless = put(&folder, "headerless");
        std::fs::write(&headerless, "echo made-up\n").expect("file");
        refused.extend([plain, headerless]);
    }

    for path in refused {
        let error = host.set_program(CliKind::Codex, &path);
        assert!(
            matches!(error, Err(AgentError::InvalidParams(_))),
            "{path:?}"
        );
    }
    let agy = host.set_program(CliKind::Agy, &good);
    assert_eq!(agy, Err(AgentError::NotLimited(CliKind::Agy)));
    // A compiled program has no `#!` line.
    let built = Path::new(scripted_agent::PROGRAM);
    host.set_program(CliKind::ClaudeCode, built).expect("built");
    host.set_program(CliKind::Codex, &good).expect("script");

    let restarted = AgentConfigStore::new(&dir, Arc::new(MemorySecretStore::new()));
    assert_eq!(
        restarted.program(CliKind::ClaudeCode).as_deref(),
        Some(built)
    );
    assert_eq!(restarted.program(CliKind::Codex), Some(good));
    let _ = std::fs::remove_dir_all(&dir);
}
