use std::env::consts::EXE_SUFFIX;
use std::path::PathBuf;
#[cfg(unix)]
use std::pin::pin;
#[cfg(unix)]
use std::sync::Arc;
use std::time::Duration;

#[cfg(unix)]
use futures_util::FutureExt;

#[cfg(unix)]
use super::process_tests::{assert_ends, Lifeline, Script};
use super::{find, look, AgentModel, AgentState, Billing, CliAgent, CliKind};
use crate::agent::config::AgentError;
#[cfg(unix)]
use crate::agent::host_tests::setup_host;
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
async fn a_ready_agent_is_shown_with_its_models() {
    let looked = look(
        CliKind::Codex,
        Duration::from_secs(5),
        async { ready() },
        async { Ok(vec![model()]) },
    );

    let expected = CliAgent {
        kind: CliKind::Codex,
        state: ready(),
        models: vec![model()],
    };
    assert_eq!(looked.await, expected);
}

#[tokio::test]
async fn an_agent_that_hangs_says_so() {
    let looked = look(
        CliKind::ClaudeCode,
        Duration::from_millis(100),
        std::future::pending(),
        async { Ok(vec![model()]) },
    )
    .await;

    let reason = "Claude Code took too long to answer.".into();
    assert_eq!(looked.state, AgentState::Unusable { reason });
    assert_eq!(looked.models, []);
}

#[tokio::test]
async fn an_agent_that_cant_list_models_is_still_shown() {
    let looked = look(
        CliKind::Codex,
        Duration::from_secs(5),
        async { ready() },
        async { Err(AgentError::Stopped("made up".into())) },
    )
    .await;

    assert_eq!(looked.state, ready());
    assert_eq!(looked.models, []);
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

/// A stand-in Codex that never answers, and shows when it ends.
#[cfg(unix)]
fn stuck_codex(folder: &tempfile::TempDir, steps: &Script, lifeline: &Lifeline) {
    let steps = steps.save("stuck.json", &lifeline.stubborn());
    let agent = put(folder, "codex");
    let run = format!(
        "#!/bin/sh\nSCRIPTED_AGENT='{}' exec '{}'\n",
        steps.display(),
        scripted_agent::PROGRAM
    );
    std::fs::write(&agent, run).expect("script");
}

/// Read without waiting, so nothing else gets to run first.
#[cfg(unix)]
fn has_ended(program: tokio::net::TcpStream) -> bool {
    use std::io::Read;
    let mut program = program.into_std().expect("socket");
    matches!(program.read(&mut [0]), Ok(0))
}

#[cfg(unix)]
#[tokio::test]
async fn a_stuck_agent_holds_nothing_back_from_the_other() {
    let (dir, host, ..) = setup_host("one-stuck").await;
    let folder = tempfile::tempdir().expect("folder");
    let (steps, lifeline) = (Script::new(), Lifeline::new().await);
    stuck_codex(&folder, &steps, &lifeline);
    let places = AgentPlaces {
        bin_dirs: vec![folder.path().into()],
        claude_config: PathBuf::new(),
        codex_config: PathBuf::new(),
    };
    let host = Arc::into_inner(host).expect("the only one");
    let host = Arc::new(host.searching(places));
    let helper = put(&folder, "helper");
    let codex = {
        let (host, helper) = (Arc::clone(&host), helper.clone());
        tokio::spawn(async move { host.check_cli(CliKind::Codex, &helper).await })
    };
    let _running = lifeline.connected().await;

    let claude = host.check_cli(CliKind::ClaudeCode, &helper);
    let claude = tokio::time::timeout(Duration::from_secs(5), claude).await;

    let claude = claude.expect("not held back").expect("looked");
    assert_eq!(claude.state, AgentState::NotFound);
    assert!(
        !codex.is_finished(),
        "codex answered, so nothing was tested"
    );
    host.shut_down().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[tokio::test]
async fn a_newer_look_ends_the_older_one_and_quitting_ends_them_all() {
    let (dir, host, ..) = setup_host("looks").await;
    let folder = tempfile::tempdir().expect("folder");
    let (steps, lifeline) = (Script::new(), Lifeline::new().await);
    stuck_codex(&folder, &steps, &lifeline);
    let places = AgentPlaces {
        bin_dirs: vec![folder.path().into()],
        claude_config: PathBuf::new(),
        codex_config: PathBuf::new(),
    };
    let host = Arc::into_inner(host).expect("the only one");
    let host = Arc::new(host.searching(places));
    let helper = put(&folder, "helper");
    let look = || {
        let (host, helper) = (Arc::clone(&host), helper.clone());
        tokio::spawn(async move { host.check_cli(CliKind::Codex, &helper).await })
    };

    let older = look();
    let first = lifeline.connected().await;
    let newer = look();
    assert_ends(first).await;
    assert_eq!(older.await.expect("joined"), Err(AgentError::Cancelled));

    let second = lifeline.connected().await;
    host.shut_down().await;
    assert!(has_ended(second), "quitting left a program running");
    assert_eq!(newer.await.expect("joined"), Err(AgentError::Cancelled));
    let after = host.check_cli(CliKind::Codex, &helper).await;
    assert_eq!(after, Err(AgentError::Cancelled));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Polled by hand, so nothing is left to timing.
#[cfg(unix)]
#[tokio::test]
async fn a_newer_look_waits_until_the_older_one_has_ended() {
    let (dir, host, ..) = setup_host("turns").await;
    let folder = tempfile::tempdir().expect("folder");
    let (steps, lifeline) = (Script::new(), Lifeline::new().await);
    stuck_codex(&folder, &steps, &lifeline);
    let places = AgentPlaces {
        bin_dirs: vec![folder.path().into()],
        claude_config: PathBuf::new(),
        codex_config: PathBuf::new(),
    };
    let host = Arc::into_inner(host)
        .expect("the only one")
        .searching(places);
    let helper = put(&folder, "helper");

    let mut older = pin!(host.check_cli(CliKind::Codex, &helper));
    assert_eq!(older.as_mut().now_or_never(), None);
    // Without the helper, a look that didn't wait would answer at once.
    std::fs::remove_file(&helper).expect("removed");
    let mut newer = pin!(host.check_cli(CliKind::Codex, &helper));
    assert_eq!(newer.as_mut().now_or_never(), None, "did not wait");

    assert_eq!(older.await, Err(AgentError::Cancelled));
    let newer = newer.await.map(|looked| looked.state);
    assert_eq!(newer, Ok(AgentState::HelperMissing));
    host.shut_down().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// A blank id or name would make the window refuse everything about the agent.
#[tokio::test]
async fn a_model_with_a_blank_id_or_name_is_left_out() {
    let blank = |id: &str, name: &str| AgentModel {
        id: id.into(),
        name: name.into(),
        is_default: false,
    };
    let listed = vec![blank("", "No id"), blank("no-name", " "), model()];

    let looked = look(
        CliKind::Codex,
        Duration::from_secs(5),
        async { ready() },
        async { Ok(listed) },
    )
    .await;

    assert_eq!(looked.models, [model()]);
}
