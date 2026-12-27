//! Stands in for Claude Code and Codex: the runner starts this program again with their options,
//! and it calls Cartridge through the real connector. No agent account or network is needed.

use std::io::{BufReader, Read};
use std::time::Duration;

use agent_eval::outside::{Outside, OutsideKind};
use agent_eval::run::{run_try, Agent, Outcome, Try, PROJECT};
use agent_eval::score::run_suite;
use agent_eval::suite::{SampleCall, Suite};
use mcp_stdio_shim::manifest::FsManifestLoader;
use mcp_stdio_shim::proxy::Proxy;
use mcp_stdio_shim::transport::LoopbackHttpTransport;
use serde_json::{json, Value};

const TASKS: &str = include_str!("../../../docs/agents/test-tasks.toml");
/// Set only for the copy that plays the agent; holds what it should do.
const PART: &str = "FAKE_AGENT";

#[tokio::main]
async fn main() {
    if let Ok(part) = std::env::var(PART) {
        act(&serde_json::from_str(&part).expect("part"));
    }
    let suite = Suite::parse(TASKS).expect("task file");
    both_agents_can_edit_through_the_connector(&suite).await;
    a_playtest_task_runs_for_outside_agents(&suite).await;
    workspace_map_reaches_outside_agents(&suite).await;
    a_program_that_fails_is_an_error_not_a_failure(&suite).await;
    a_program_that_hangs_is_stopped(&suite).await;
    println!("outside_agent: all checks passed");
}

async fn both_agents_can_edit_through_the_connector(suite: &Suite) {
    let task = suite.tasks.iter().find(|t| t.id == "T02").expect("T02");
    let sample = task.sample.clone().expect("sample");
    for kind in [OutsideKind::ClaudeCode, OutsideKind::Codex] {
        let got = attempt(suite, "T02", kind, &sample.calls, &sample.reply).await;
        assert_eq!(got.outcome, Outcome::Pass, "{kind:?}: {got:?}");
        assert_eq!(got.tools.len(), sample.calls.len(), "{kind:?}: {got:?}");
        let idle = attempt(suite, "T02", kind, &[], &sample.reply).await;
        assert_eq!(idle.outcome, Outcome::Fail, "{kind:?}: {idle:?}");
    }
}

async fn a_playtest_task_runs_for_outside_agents(suite: &Suite) {
    let spec = json!({ "name": "hold A", "steps": [
        { "input": { "keys": ["A"], "frames": 5 } },
    ]});
    let calls = [
        SampleCall {
            tool: "workspace_get".into(),
            args: json!({}),
        },
        SampleCall {
            tool: "scenario_run".into(),
            args: json!({ "project_id": PROJECT, "spec": spec.to_string() }),
        },
    ];
    play(&calls, "Yes, it turns green.", None);
    let agent = Agent::Outside(outside(OutsideKind::Codex));
    let scores = run_suite(suite, &agent, &["T13".into()], 1, |_, _, _| {})
        .await
        .expect("scores");
    assert_eq!(scores.skipped, Vec::<String>::new());
    let got = &scores.tasks[0].tries[0];
    assert_eq!(got.outcome, Outcome::Pass, "{got:?}");
    assert!(got.tools.iter().all(|t| t.error.is_none()), "{got:?}");
}

async fn workspace_map_reaches_outside_agents(suite: &Suite) {
    let task = suite.tasks.iter().find(|t| t.id == "T15").expect("T15");
    let sample = task.sample.clone().expect("sample");
    let mut calls = vec![SampleCall {
        tool: "workspace_get".into(),
        args: json!({}),
    }];
    calls.extend(sample.calls);
    play_with(
        &calls,
        &sample.reply,
        None,
        &["Courtyard", "0:0:0", "\\\"x\\\":3", "\\\"y\\\":2", "BRAM"],
    );
    let got = go(suite, "T15", OutsideKind::ClaudeCode).await;
    assert_eq!(got.outcome, Outcome::Pass, "{got:?}");
    assert!(got.tools.iter().all(|t| t.error.is_none()), "{got:?}");
}

async fn a_program_that_fails_is_an_error_not_a_failure(suite: &Suite) {
    play(&[], "please log in", Some("exit"));
    let got = go(suite, "T02", OutsideKind::ClaudeCode).await;
    assert_eq!(got.outcome, Outcome::Error, "{got:?}");
    assert!(got.problems[0].contains("please log in"), "{got:?}");
}

async fn a_program_that_hangs_is_stopped(suite: &Suite) {
    play(&[], "", Some("hang"));
    let got = go(suite, "T02", OutsideKind::Codex).await;
    assert_eq!(got.outcome, Outcome::TimedOut, "{got:?}");
}

async fn attempt(
    suite: &Suite,
    id: &str,
    kind: OutsideKind,
    calls: &[SampleCall],
    reply: &str,
) -> Try {
    play(calls, reply, None);
    go(suite, id, kind).await
}

fn play(calls: &[SampleCall], reply: &str, trouble: Option<&str>) {
    play_with(calls, reply, trouble, &[]);
}

fn play_with(calls: &[SampleCall], reply: &str, trouble: Option<&str>, expect: &[&str]) {
    let calls: Vec<Value> = calls
        .iter()
        .map(|c| json!({ "name": c.tool, "arguments": c.args }))
        .collect();
    let part = json!({ "calls": calls, "reply": reply, "trouble": trouble, "expect": expect });
    std::env::set_var(PART, part.to_string().replace("{project}", PROJECT));
    std::env::set_var("CARTRIDGE_EVAL_OPENAI_KEY", "hosted-secret");
}

async fn go(suite: &Suite, id: &str, kind: OutsideKind) -> Try {
    let mut agent = outside(kind);
    if std::env::var(PART).expect("part").contains("hang") {
        agent.time_limit = Duration::from_secs(2);
    }
    let task = suite.tasks.iter().find(|t| t.id == id).expect("task");
    run_try(suite, task, &Agent::Outside(agent))
        .await
        .expect("try")
}

fn outside(kind: OutsideKind) -> Outside {
    Outside {
        kind,
        program: std::env::current_exe().expect("this program"),
        connector: "mcp-stdio-shim".into(),
        model: "scripted".into(),
        time_limit: Duration::from_secs(60),
    }
}

fn act(part: &Value) -> ! {
    let mut prompt = String::new();
    std::io::stdin().read_to_string(&mut prompt).expect("stdin");
    assert!(!prompt.is_empty(), "the request never arrived");
    let keys = std::env::vars().filter(|(name, _)| name.starts_with("CARTRIDGE_EVAL_"));
    assert_eq!(keys.count(), 0, "a hosted key reached the agent program");
    let reply = part["reply"].as_str().unwrap_or_default();
    match part["trouble"].as_str() {
        Some("hang") => std::thread::sleep(Duration::from_secs(600)),
        Some(_) => {
            eprintln!("{reply}");
            std::process::exit(1);
        }
        None => {}
    }
    let mut requests = json!({ "jsonrpc": "2.0", "id": 0, "method": "tools/list" }).to_string();
    for call in part["calls"].as_array().expect("calls") {
        let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": call });
        requests += &format!("\n{call}");
    }
    requests.push('\n');
    let mut answers = Vec::new();
    Proxy::new(
        FsManifestLoader::new(manifest()),
        LoopbackHttpTransport::default(),
    )
    .run(&mut BufReader::new(requests.as_bytes()), &mut answers)
    .expect("connector");
    let answers = String::from_utf8(answers).expect("answers");
    if part["calls"][0]["name"] == "workspace_get" {
        assert!(answers.contains(PROJECT), "no project is open: {answers}");
        for needle in part["expect"].as_array().into_iter().flatten() {
            let needle = needle.as_str().expect("expect string");
            assert!(
                answers.contains(needle),
                "workspace_get answer missed {needle:?}: {answers}"
            );
        }
    }
    println!("{reply}");
    std::process::exit(0);
}

/// Both agents are given `["--manifest", path]`, each inside its own settings format.
fn manifest() -> std::path::PathBuf {
    let args: Vec<String> = std::env::args().collect();
    let list = args
        .iter()
        .find_map(|a| a.find("[\"--manifest\"").map(|at| &a[at..]))
        .expect("connection settings");
    let mut found = serde_json::Deserializer::from_str(list).into_iter::<Vec<String>>();
    let found = found.next().expect("list").expect("list");
    found[1].clone().into()
}
