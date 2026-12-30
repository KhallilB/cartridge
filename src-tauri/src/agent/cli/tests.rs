use std::collections::BTreeMap;
use std::env::consts::EXE_SUFFIX;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tauri::test::{mock_builder, mock_context, noop_assets};
use tauri::Manager;

#[cfg(unix)]
use futures_util::FutureExt;

#[cfg(unix)]
use super::as_linked;
#[cfg(unix)]
use super::chat_tests::files_with;
#[cfg(unix)]
use super::process_tests::{assert_ends, Lifeline, Script};
use super::{
    find, look, read_plan, startable, AgentModel, AgentState, Billing, CliAgent, CliKind, Effort,
};
use crate::agent::config::{AgentConfigStore, AgentError};
use crate::agent::config_tests::MemorySecretStore;
#[cfg(unix)]
use crate::agent::host::{AgentHost, AgentSendInput};
use crate::agent::host_tests::setup_host;
use crate::agent::usage::{PlanLimit, PlanUsage};
#[cfg(unix)]
use crate::mcp::chat_key::ChatKeys;
use crate::mcp::outside_agents::AgentPlaces;
use crate::runtime::bridge::agent_choose_cli;

/// A file that can be started, as far as finding it goes.
fn put(folder: &tempfile::TempDir, name: &str) -> PathBuf {
    let path = folder.path().join(name);
    // Windows starts a `.exe`, which begins with `MZ`.
    let header = if cfg!(windows) { "MZ" } else { "#!/bin/sh\n" };
    std::fs::write(&path, header).expect("file");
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
    std::fs::write(&chosen, "echo made-up\n").expect("replaced, with no header");
    assert_eq!(find(), Err(AgentState::NotFound));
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
        efforts: vec![Effort::Low, Effort::Xhigh],
        default_effort: Some(Effort::Low),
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

/// A shell script in the folder, which may be picked as an agent.
#[cfg(unix)]
fn script(folder: &tempfile::TempDir, name: &str, body: &str) -> PathBuf {
    let path = put(folder, name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("script");
    path
}

/// A stand-in that only says its version, as each agent words it.
#[cfg(unix)]
fn says(folder: &tempfile::TempDir, name: &str, version: &str) -> PathBuf {
    script(folder, name, &format!("echo '{version}'"))
}

#[cfg(unix)]
#[tokio::test]
async fn a_picked_program_is_kept_and_its_agent_looked_at_again() {
    let (dir, host, ..) = setup_host("picked-program").await;
    let folder = tempfile::tempdir().expect("folder");
    let picked = says(&folder, "made-up", "codex-cli 1.0.0");
    // With no helper beside the app, no agent is checked.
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

#[cfg(unix)]
#[tokio::test]
async fn a_program_that_is_not_that_agent_is_never_saved() {
    let (dir, host, ..) = setup_host("wrong-pick").await;
    let folder = tempfile::tempdir().expect("folder");
    let no_helper = folder.path().join("missing");
    let claude = says(&folder, "claude", "1.0.0 (Claude Code)");
    let codex = says(&folder, "codex", "codex-cli 1.0.0");
    let other = says(&folder, "other", "made-up 1.0.0");
    let failing = script(&folder, "failing", "echo 'codex-cli 1.0.0'; exit 1");
    let pick = |kind, path| host.program_picked(kind, Some(path), &no_helper);

    pick(CliKind::ClaudeCode, &claude).await.expect("claude");
    pick(CliKind::Codex, &codex).await.expect("codex");
    for (kind, wrong, why) in [
        (CliKind::Codex, &other, "That isn't Codex."),
        (CliKind::Codex, &claude, "That isn't Codex."),
        (CliKind::Codex, &failing, "That isn't Codex."),
        (CliKind::ClaudeCode, &codex, "That isn't Claude Code."),
    ] {
        let refused = pick(kind, wrong).await;
        assert_eq!(refused, Err(AgentError::InvalidParams(why.into())));
    }

    let saved = AgentConfigStore::new(&dir, Arc::new(MemorySecretStore::new()));
    assert_eq!(saved.program(CliKind::ClaudeCode), Some(claude));
    assert_eq!(saved.program(CliKind::Codex), Some(codex));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The file picker may follow npm's link, and `node` is beside the link only.
#[cfg(unix)]
#[tokio::test]
async fn an_npm_link_is_kept_when_the_picker_gives_what_it_leads_to() {
    let (dir, host, ..) = setup_host("npm-pick").await;
    let folder = tempfile::tempdir().expect("folder");
    let prefix = folder.path();
    let package = prefix.join("lib/node_modules/@made-up/codex/bin");
    std::fs::create_dir_all(&package).expect("package");
    std::fs::create_dir(prefix.join("bin")).expect("bin");
    let node = says(&folder, "made-up-node", "codex-cli 1.0.0");
    std::fs::rename(node, prefix.join("bin/made-up-node")).expect("node");
    let target = package.join("codex.js");
    std::fs::rename(put(&folder, "codex.js"), &target).expect("target");
    std::fs::write(&target, "#!/usr/bin/env made-up-node\n").expect("target");
    let link = prefix.join("bin/codex");
    std::os::unix::fs::symlink(&target, &link).expect("link");

    let no_helper = prefix.join("missing");
    let picked = host.program_picked(CliKind::Codex, Some(&target), &no_helper);
    picked.await.expect("picked");

    let saved = AgentConfigStore::new(&dir, Arc::new(MemorySecretStore::new()));
    assert_eq!(saved.program(CliKind::Codex), Some(link));
    let _ = std::fs::remove_dir_all(&dir);
}

/// What the window may send each command. A path or program from it must never be run.
#[test]
fn each_agent_command_takes_exactly_its_known_arguments() {
    let bridge = include_str!("../../runtime/bridge.rs");
    let commands = bridge.split("#[tauri::command]").skip(1);
    let signatures = commands.filter_map(|command| command.split_once('{'));
    let taken: BTreeMap<&str, Vec<&str>> = signatures
        .filter_map(|(signature, _)| signature.split_once("fn "))
        .filter_map(|(_, signature)| signature.split_once('('))
        .filter(|(name, _)| name.starts_with("agent_"))
        .map(|(name, arguments)| {
            let parts: Vec<&str> = arguments.split(": ").collect();
            // Tauri fills these two in itself.
            let sent = parts.windows(2).filter(|pair| {
                !pair[1].starts_with("State<") && !pair[1].starts_with("WebviewWindow")
            });
            let names = sent.filter_map(|pair| pair[0].split_whitespace().last());
            (name, names.collect())
        })
        .collect();

    let known: [(&str, &[&str]); 13] = [
        ("agent_cancel_turn", &[]),
        ("agent_choose_cli", &["kind", "model", "effort"]),
        ("agent_choose_first_cli", &["kind"]),
        ("agent_cli_check", &["kind"]),
        ("agent_configure", &["input"]),
        ("agent_find_local_models", &[]),
        ("agent_list_models", &["input"]),
        ("agent_new_chat", &["project_id"]),
        ("agent_pick_program", &["kind"]),
        ("agent_plan_usage", &["kind"]),
        ("agent_send_message", &["input"]),
        ("agent_status", &[]),
        ("agent_test_connection", &["input"]),
    ];
    let known = known.map(|(name, names)| (name, names.to_vec()));
    assert_eq!(taken, BTreeMap::from(known));
}

#[tokio::test]
async fn the_window_saves_the_effort_with_the_agent() {
    let (dir, host, ..) = setup_host("effort-chosen").await;
    let app = mock_builder()
        .manage(host)
        .build(mock_context(noop_assets()))
        .expect("app");
    let model = Some("made-up-model".to_owned());
    let effort = Some(Effort::High);
    let saved = agent_choose_cli(CliKind::Codex, model, effort, app.state()).expect("saved");
    assert_eq!(saved.effort, effort);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_agent_reaches_the_window_in_the_shape_it_reads() {
    let ready = |billing, ends: Option<&str>| AgentState::Ready {
        billing,
        sign_in_ends: ends.map(str::to_owned),
    };
    let unusable = AgentState::Unusable {
        reason: "made up".into(),
    };
    let day = "2027-01-02T03:04:05Z";
    let states = [
        (
            ready(Billing::SignIn, Some(day)),
            json!({ "status": "ready", "billing": "sign_in", "sign_in_ends": day }),
        ),
        (
            ready(Billing::ApiKey, None),
            json!({ "status": "ready", "billing": "api_key", "sign_in_ends": null }),
        ),
        (
            ready(Billing::Other("made-up".into()), None),
            json!({ "status": "ready", "billing": { "other": "made-up" }, "sign_in_ends": null }),
        ),
        (AgentState::SignedOut, json!({ "status": "signed_out" })),
        (AgentState::NotFound, json!({ "status": "not_found" })),
        (
            AgentState::HelperMissing,
            json!({ "status": "helper_missing" }),
        ),
        (
            unusable,
            json!({ "status": "unusable", "reason": "made up" }),
        ),
    ];
    for (state, shape) in states {
        let agent = CliAgent {
            kind: CliKind::ClaudeCode,
            state,
            models: vec![model()],
        };
        let models = json!([{
            "id": "made-up", "name": "Made Up", "is_default": true,
            "efforts": ["low", "xhigh"], "default_effort": "low",
        }]);
        let shape = json!({ "kind": "claude_code", "state": shape, "models": models });
        assert_eq!(serde_json::to_value(agent).expect("json"), shape);
    }
}

#[tokio::test]
async fn only_a_ready_agent_is_asked_for_its_models() {
    let not_ready = [
        AgentState::SignedOut,
        AgentState::NotFound,
        AgentState::HelperMissing,
        AgentState::Unusable {
            reason: "made up".into(),
        },
    ];
    for state in not_ready {
        let models = async { panic!("asked for models") };
        let state = std::future::ready(state);

        look(CliKind::Codex, Duration::from_secs(5), state, models).await;
    }
}

#[cfg(unix)]
#[test]
fn only_a_full_path_can_be_started() {
    let here = std::env::current_dir().expect("folder");
    let up: PathBuf = here.ancestors().skip(1).map(|_| "..").collect();
    let relative = up.join(scripted_agent::PROGRAM.trim_start_matches('/'));

    assert!(relative.is_file(), "the same program, by a relative path");
    assert!(startable(Path::new(scripted_agent::PROGRAM)));
    assert!(!startable(&relative));
}

/// A signed-in stand-in for Claude Code with one model, which notes how it was started.
#[cfg(unix)]
fn stand_in_claude(folder: &tempfile::TempDir, name: &str) -> (PathBuf, PathBuf) {
    let log = folder.path().join("asked");
    let introduction = json!({ "type": "control_response", "response": {
        "subtype": "success", "request_id": "initialize", "response": {
            "account": { "apiProvider": "firstParty", "apiKeySource": "made-up" },
            "models": [{ "value": "made-up", "displayName": "Made Up" }],
        },
    }});
    let body = format!(
        "echo \"$*\" >> '{}'\ncase \"$*\" in\n*'auth status'*) echo '{{\"loggedIn\":true}}' ;;\n\
         *) read -r line; echo '{introduction}' ;;\nesac",
        log.display()
    );
    (script(folder, name, &body), log)
}

/// What a look at that stand-in shows.
#[cfg(unix)]
fn ready_stand_in() -> CliAgent {
    CliAgent {
        kind: CliKind::ClaudeCode,
        state: AgentState::Ready {
            billing: Billing::ApiKey,
            sign_in_ends: None,
        },
        models: vec![AgentModel {
            id: "made-up".into(),
            name: "Made Up".into(),
            is_default: false,
            efforts: Vec::new(),
            default_effort: None,
        }],
    }
}

/// How a chat started the stand-in, if it did. It ends without a reply.
#[cfg(unix)]
async fn chat_start(
    host: Arc<AgentHost>,
    effort: Option<Effort>,
    folder: &tempfile::TempDir,
    helper: PathBuf,
    log: &Path,
) -> Option<String> {
    let (keys, key_folder) = (ChatKeys::default(), folder.path().to_owned());
    let host = Arc::into_inner(host).expect("the only one");
    let host = host.with_programs(move |project, agent| {
        Ok((keys.open(&key_folder, 1, project, agent)?, helper.clone()))
    });
    host.choose_cli(CliKind::ClaudeCode, None, effort)
        .expect("chosen");
    let question = AgentSendInput {
        project_id: "proj-1".into(),
        prompt: "made up".into(),
    };
    host.send_message(question).await.expect_err("no reply");
    let asked = std::fs::read_to_string(log).expect("log");
    let mut starts = asked.lines();
    starts
        .find(|line| line.contains("--mcp-config="))
        .map(str::to_owned)
}

#[cfg(unix)]
#[tokio::test]
async fn the_chosen_program_serves_the_check_the_models_and_the_chat() {
    let (dir, host, ..) = setup_host("chosen-used").await;
    let folder = tempfile::tempdir().expect("folder");
    let (chosen, log) = stand_in_claude(&folder, "chosen");
    host.set_program(CliKind::ClaudeCode, &chosen)
        .expect("picked");
    let helper = put(&folder, "helper");

    let looked = host.check_cli(CliKind::ClaudeCode, &helper).await;

    assert_eq!(looked, Ok(ready_stand_in()));
    let start = chat_start(host, None, &folder, helper, &log).await;
    assert!(start.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[tokio::test]
async fn a_damaged_list_of_programs_leaves_the_usual_search_working() {
    let (dir, host, ..) = setup_host("damaged-list").await;
    let folder = tempfile::tempdir().expect("folder");
    let (_, log) = stand_in_claude(&folder, "claude");
    let places = AgentPlaces {
        bin_dirs: vec![folder.path().into()],
        claude_config: PathBuf::new(),
        codex_config: PathBuf::new(),
        agy_config: PathBuf::new(),
    };
    let host = Arc::into_inner(host).expect("the only one");
    let host = Arc::new(host.searching(places));
    std::fs::write(dir.join("agent-programs.json"), "{ ").expect("damaged");
    let helper = put(&folder, "helper");

    let looked = host.check_cli(CliKind::ClaudeCode, &helper).await;

    assert_eq!(looked, Ok(ready_stand_in()));
    let start = chat_start(host, None, &folder, helper, &log).await;
    assert!(start.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A stand-in agent that can be picked like a real one: it never answers, and shows when it ends.
#[cfg(unix)]
fn stuck_agent(folder: &tempfile::TempDir, steps: &Script, lifeline: &Lifeline) -> PathBuf {
    let steps = steps.save("stuck.json", &lifeline.stubborn());
    let agent = put(folder, "stuck");
    let run = format!(
        "#!/bin/sh\nSCRIPTED_AGENT='{}' exec '{}'\n",
        steps.display(),
        scripted_agent::PROGRAM
    );
    std::fs::write(&agent, run).expect("script");
    agent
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
    let agent = stuck_agent(&folder, &steps, &lifeline);
    let places = AgentPlaces {
        bin_dirs: vec![folder.path().into()],
        claude_config: PathBuf::new(),
        codex_config: PathBuf::new(),
        agy_config: PathBuf::new(),
    };
    let host = Arc::into_inner(host).expect("the only one");
    let host = Arc::new(host.searching(places));
    host.set_program(CliKind::Codex, &agent).expect("picked");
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
    let agent = stuck_agent(&folder, &steps, &lifeline);
    host.set_program(CliKind::Codex, &agent).expect("picked");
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
    let agent = stuck_agent(&folder, &steps, &lifeline);
    let places = AgentPlaces {
        bin_dirs: vec![folder.path().into()],
        claude_config: PathBuf::new(),
        codex_config: PathBuf::new(),
        agy_config: PathBuf::new(),
    };
    let host = Arc::into_inner(host)
        .expect("the only one")
        .searching(places);
    host.set_program(CliKind::Codex, &agent).expect("picked");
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

#[cfg(unix)]
#[tokio::test]
async fn quitting_ends_a_pick_that_is_still_being_asked_its_version() {
    let (dir, host, ..) = setup_host("quit-while-asking").await;
    let folder = tempfile::tempdir().expect("folder");
    let (steps, lifeline) = (Script::new(), Lifeline::new().await);
    let agent = stuck_agent(&folder, &steps, &lifeline);
    let no_helper = folder.path().join("missing");
    let picking = {
        let host = Arc::clone(&host);
        let pick = async move {
            let picked = Some(agent.as_path());
            host.program_picked(CliKind::Codex, picked, &no_helper)
                .await
        };
        tokio::spawn(pick)
    };
    let asked = lifeline.connected().await;

    host.shut_down().await;

    assert!(has_ended(asked), "quitting left a program running");
    assert_eq!(picking.await.expect("joined"), Err(AgentError::Cancelled));
    let saved = AgentConfigStore::new(&dir, Arc::new(MemorySecretStore::new()));
    assert_eq!(saved.program(CliKind::Codex), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Only the link npm made for the picked file may stand in for it.
#[cfg(unix)]
#[test]
fn the_pick_is_kept_when_the_link_beside_it_leads_elsewhere() {
    let folder = tempfile::tempdir().expect("folder");
    let prefix = folder.path();
    let package = prefix.join("lib/node_modules/@made-up/codex/bin");
    std::fs::create_dir_all(&package).expect("package");
    std::fs::create_dir(prefix.join("bin")).expect("bin");
    let picked = package.join("codex.js");
    std::fs::write(&picked, "").expect("picked");
    let other = put(&folder, "other");
    std::os::unix::fs::symlink(other, prefix.join("bin/codex")).expect("link");

    assert_eq!(as_linked(CliKind::Codex, &picked), picked);
}

#[cfg(unix)]
#[tokio::test]
async fn a_chat_passes_the_saved_effort_and_nothing_without_one() {
    for effort in [Some(Effort::Xhigh), None] {
        let (dir, host, ..) = setup_host("effort-used").await;
        let folder = tempfile::tempdir().expect("folder");
        let (program, log) = stand_in_claude(&folder, "claude");
        host.set_program(CliKind::ClaudeCode, &program)
            .expect("picked");
        let helper = put(&folder, "helper");

        let start = chat_start(host, effort, &folder, helper, &log).await;

        let start = start.expect("started");
        let passed = start.split(' ').find(|word| word.contains("effort"));
        assert_eq!(passed, effort.map(|_| "--effort=xhigh"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// `ultra` hands work to other agents, which a chat may not do.
#[test]
fn a_level_cartridge_does_not_know_is_refused() {
    let read = |level: &str| serde_json::from_value::<Effort>(json!(level)).ok();
    for level in ["none", "minimal", "low", "medium", "high", "xhigh", "max"] {
        assert_eq!(json!(read(level)), json!(level));
    }
    for level in ["ultra", "persistent", "made-up", "", "High"] {
        assert_eq!(read(level), None, "{level}");
    }
}

/// A blank id or name would make the window refuse everything about the agent.
#[tokio::test]
async fn a_model_with_a_blank_id_or_name_is_left_out() {
    let blank = |id: &str, name: &str| AgentModel {
        id: id.into(),
        name: name.into(),
        is_default: false,
        efforts: Vec::new(),
        default_effort: None,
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

#[test]
fn only_this_systems_kind_of_program_can_be_started() {
    let folder = tempfile::tempdir().expect("folder");
    let mac = cfg!(target_os = "macos");
    let headers: [(&[u8], bool); 6] = [
        (b"#!/bin/sh\n", !cfg!(windows)),
        (b"\x7fELF", cfg!(unix) && !mac),
        (b"\xcf\xfa\xed\xfe", mac),
        (b"\xce\xfa\xed\xfe", mac),
        (b"\xca\xfe\xba\xbe", mac),
        (b"MZ\x90\x00", cfg!(windows)),
    ];
    for (header, here) in headers {
        let program = put(&folder, &format!("made-up{EXE_SUFFIX}"));
        std::fs::write(&program, header).expect("file");
        assert_eq!(startable(&program), here, "{header:?}");
    }
}

#[tokio::test]
async fn a_slow_or_failing_program_only_means_the_plan_is_not_available() {
    let limit = Duration::from_millis(100);
    let slow = read_plan(limit, std::future::pending());
    let slow = tokio::time::timeout(limit * 50, slow).await;
    assert_eq!(slow, Ok(PlanUsage::NotAvailable));
    let failing = async { Err(AgentError::SignedOut) };
    assert_eq!(read_plan(limit, failing).await, PlanUsage::NotAvailable);
}

#[test]
fn the_plan_reaches_the_window_in_the_shape_it_reads() {
    let limit = PlanLimit {
        minutes: Some(300),
        model: None,
        used_percent: 12,
        resets_at: Some(1_000),
    };
    let limits = PlanUsage::Limits {
        limits: vec![limit],
    };
    let shape = json!({ "status": "limits", "limits": [
        { "minutes": 300, "model": null, "used_percent": 12, "resets_at": 1_000 },
    ]});
    for (usage, shape) in [
        (limits, shape),
        (PlanUsage::NoPlanLimit, json!({ "status": "no_plan_limit" })),
        (
            PlanUsage::NotAvailable,
            json!({ "status": "not_available" }),
        ),
    ] {
        assert_eq!(serde_json::to_value(usage).expect("json"), shape);
    }
}

/// A stand-in for Claude Code whose plan resets at a date that is easy to find again.
#[cfg(unix)]
fn claude_with_a_plan(folder: &tempfile::TempDir) -> PathBuf {
    let answer = |id: &str, response: serde_json::Value| {
        json!({ "type": "control_response", "response": {
            "subtype": "success", "request_id": id, "response": response,
        }})
    };
    let account = json!({ "account": { "apiProvider": "firstParty" } });
    let window = json!({ "utilization": 41, "resets_at": "2195-01-01T00:05:00Z" });
    let plan = json!({ "rate_limits": { "five_hour": window } });
    let body = format!(
        "read -r line; echo '{}'\nread -r line; echo '{}'",
        answer("initialize", account),
        answer("usage", plan)
    );
    script(folder, "claude", &body)
}

#[cfg(unix)]
#[tokio::test]
async fn reading_the_plan_leaves_nothing_behind_and_disturbs_no_look() {
    let (dir, host, _writer, events) = setup_host("plan").await;
    let mut seen = events.subscribe();
    let folder = tempfile::tempdir().expect("folder");
    let (steps, lifeline) = (Script::new(), Lifeline::new().await);
    let stuck = stuck_agent(&folder, &steps, &lifeline);
    host.set_program(CliKind::ClaudeCode, &stuck)
        .expect("picked");
    let helper = put(&folder, "helper");
    let look = {
        let (host, helper) = (Arc::clone(&host), helper.clone());
        tokio::spawn(async move { host.check_cli(CliKind::ClaudeCode, &helper).await })
    };
    let _running = lifeline.connected().await;
    host.set_program(CliKind::ClaudeCode, &claude_with_a_plan(&folder))
        .expect("picked");

    let read = host.plan_usage(CliKind::ClaudeCode, &helper).await;

    let limits = vec![PlanLimit {
        minutes: Some(300),
        model: None,
        used_percent: 41,
        resets_at: Some(7_100_352_300),
    }];
    assert_eq!(read, PlanUsage::Limits { limits });
    assert!(!look.is_finished(), "it ended a look at the same agent");
    assert!(seen.try_recv().is_err(), "it was published");
    assert_eq!(
        files_with(&dir, &["7100352300", "2195-01-01"]),
        Vec::<PathBuf>::new()
    );
    for kind in [CliKind::Codex, CliKind::Agy] {
        let read = host.plan_usage(kind, &helper).await;
        assert_eq!(read, PlanUsage::NotAvailable, "{kind:?}");
    }
    host.shut_down().await;
    let after = host.plan_usage(CliKind::ClaudeCode, &helper).await;
    assert_eq!(after, PlanUsage::NotAvailable);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[tokio::test]
async fn a_newer_plan_read_ends_the_older_one_and_quitting_ends_them_all() {
    let (dir, host, ..) = setup_host("plan-reads").await;
    let folder = tempfile::tempdir().expect("folder");
    let (steps, lifeline) = (Script::new(), Lifeline::new().await);
    let agent = stuck_agent(&folder, &steps, &lifeline);
    host.set_program(CliKind::Codex, &agent).expect("picked");
    let helper = put(&folder, "helper");
    let read = || {
        let (host, helper) = (Arc::clone(&host), helper.clone());
        tokio::spawn(async move { host.plan_usage(CliKind::Codex, &helper).await })
    };

    let older = read();
    let first = lifeline.connected().await;
    let newer = read();
    // Sooner than the 20 seconds after which Codex is given up anyway.
    let ended = tokio::time::timeout(Duration::from_secs(10), assert_ends(first));
    ended.await.expect("the newer one ended it");
    assert_eq!(older.await.expect("joined"), PlanUsage::NotAvailable);

    let second = lifeline.connected().await;
    assert!(!newer.is_finished(), "the newer one ended too");
    host.shut_down().await;
    assert!(has_ended(second), "quitting left a program running");
    assert_eq!(newer.await.expect("joined"), PlanUsage::NotAvailable);
    let _ = std::fs::remove_dir_all(&dir);
}
