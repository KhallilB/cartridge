use std::env::consts::EXE_SUFFIX;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Barrier;

use super::{find, list, AgentModel, AgentState, Billing, CliAgent, CliKind, CHOICES};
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
        agy_config: PathBuf::new(),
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
        agy_config: PathBuf::new(),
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

fn ready() -> AgentState {
    AgentState::Ready {
        billing: Billing::SignIn,
        sign_in_ends: None,
    }
}

fn model() -> AgentModel {
    AgentModel {
        id: "made-up".into(),
        name: "Made Up".into(),
        is_default: true,
    }
}

#[tokio::test]
async fn both_agents_are_looked_at_at_the_same_time() {
    // Neither check can finish until the other has started.
    let both = Barrier::new(2);
    let state = |_| async {
        both.wait().await;
        ready()
    };

    let listed = list(&CHOICES, Duration::from_secs(5), state, |_| async {
        Ok(vec![model()])
    });

    let expected = CHOICES.map(|kind| CliAgent {
        kind,
        state: ready(),
        models: vec![model()],
    });
    assert_eq!(listed.await, expected);
}

#[tokio::test]
async fn an_agent_that_hangs_or_cant_list_models_hides_nothing() {
    let state = |kind| async move {
        if kind == CliKind::ClaudeCode {
            std::future::pending::<()>().await;
        }
        ready()
    };
    let models = |_| async { Err(AgentError::Stopped("made up".into())) };

    let listed = list(&CHOICES, Duration::from_millis(100), state, models).await;

    let slow = AgentState::Unusable {
        reason: "Claude Code took too long to answer.".into(),
    };
    let expected = [(CliKind::ClaudeCode, slow), (CliKind::Codex, ready())];
    let expected = expected.map(|(kind, state)| CliAgent {
        kind,
        state,
        models: Vec::new(),
    });
    assert_eq!(listed, expected);
}

#[tokio::test]
async fn a_picked_program_is_kept_and_its_agent_looked_at_again() {
    let (dir, host, ..) = setup_host("picked-program").await;
    let folder = tempfile::tempdir().expect("folder");
    let picked = put(&folder, &format!("made-up{EXE_SUFFIX}"));
    // With no helper beside the app, no agent program is started.
    let no_helper = folder.path().join("missing");
    let saved = || AgentConfigStore::new(&dir, Arc::new(MemorySecretStore::new()));

    let cancelled = host.program_picked(CliKind::Codex, None, &no_helper);
    assert_eq!(cancelled.await, Ok(None));
    let refused = host.program_picked(CliKind::Codex, Some(folder.path()), &no_helper);
    assert!(matches!(refused.await, Err(AgentError::InvalidParams(_))));
    assert_eq!(saved().program(CliKind::Codex), None);

    let looked = host.program_picked(CliKind::Codex, Some(&picked), &no_helper);
    let expected = CliAgent {
        kind: CliKind::Codex,
        state: AgentState::HelperMissing,
        models: Vec::new(),
    };
    assert_eq!(looked.await, Ok(Some(expected)));
    assert_eq!(saved().program(CliKind::Codex), Some(picked));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The window may ask for the file picker, but never names what Cartridge will run.
#[test]
fn no_agent_command_takes_a_path_from_the_window() {
    let bridge = include_str!("../../runtime/bridge.rs");
    let commands = bridge.split("#[tauri::command]").skip(1);
    let signatures = commands.filter_map(|command| command.split_once('{'));
    for (signature, _) in signatures.filter(|(s, _)| s.contains("fn agent_")) {
        assert!(!signature.to_lowercase().contains("path"), "{signature}");
    }
}
