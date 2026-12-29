use std::env::consts::EXE_SUFFIX;
use std::path::PathBuf;
use std::time::Duration;

use tokio::sync::Barrier;

use super::{find, list, AgentModel, AgentState, Billing, CliAgent, CliKind, CHOICES};
use crate::agent::config::AgentError;
use crate::mcp::outside_agents::AgentPlaces;

/// A file that can be started, as far as finding it goes.
fn put(folder: &tempfile::TempDir, name: &str) -> PathBuf {
    let path = folder.path().join(name);
    std::fs::write(&path, "").expect("file");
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
    let find = || find(&places, CliKind::Codex, &helper);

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

/// The window never names what Cartridge will run.
#[test]
fn no_agent_command_takes_a_path_from_the_window() {
    let bridge = include_str!("../../runtime/bridge.rs");
    let commands = bridge.split("#[tauri::command]").skip(1);
    let signatures = commands.filter_map(|command| command.split_once('{'));
    for (signature, _) in signatures.filter(|(s, _)| s.contains("fn agent_")) {
        assert!(!signature.to_lowercase().contains("path"), "{signature}");
    }
}
