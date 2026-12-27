//! A scripted model stands in for a real one, so these tests need no key and no network.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use agent_eval::run::{run_try, Model, Outcome, Try, DEFAULT_TIME_LIMIT, PROJECT};
use agent_eval::score::run_suite;
use agent_eval::suite::{Agents, SampleCall, Suite, Task};
use axum::http::StatusCode;
use axum::routing::post;
use axum::Router;
use cartridge_lib::agent::config::ProviderKind;
use cartridge_lib::runtime::writer::proposal_id;
use serde_json::{json, Value};

const TASKS: &str = include_str!("../../../docs/agents/test-tasks.toml");

fn suite() -> Suite {
    Suite::parse(TASKS).expect("task file")
}

fn call(tool: &str, args: Value) -> SampleCall {
    SampleCall {
        tool: tool.into(),
        args,
    }
}

/// The practice game's byte for how many Pokemon May has.
const MAY_TEAM_SIZE: usize = 0x400 + 40 + 32;

fn raw_bytes(offset: usize, bytes: &[u8]) -> SampleCall {
    let args = json!({
        "id": "raw", "project_id": PROJECT, "request_id": "raw", "expected_revision": 0,
        "what_changes": "May's team changes",
        "patches": [{ "name": "May's team", "offset": offset, "bytes": bytes }],
    });
    call("changes_propose", args)
}

/// Serves one tool call per request, then the reply.
async fn scripted(calls: Vec<SampleCall>, reply: &str, waiting: Option<&str>) -> Model {
    let waiting_id = waiting.map(|req| proposal_id(PROJECT, req));
    let mut turns: Vec<Value> = calls
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut args = c.args.to_string().replace("{project}", PROJECT);
            if let Some(id) = &waiting_id {
                args = args.replace("{waiting}", id);
            }
            json!({ "tool_calls": [{
                "index": 0, "id": format!("call-{i}"),
                "function": { "name": c.tool, "arguments": args }
            }]})
        })
        .collect();
    turns.push(json!({ "content": reply }));
    let next = Arc::new(AtomicUsize::new(0));
    serve(post(move || {
        let turn = turns.get(next.fetch_add(1, Ordering::SeqCst)).cloned();
        async move {
            let chunk = json!({ "choices": [{ "delta": turn }] });
            format!("data: {chunk}\n\ndata: [DONE]\n\n")
        }
    }))
    .await
}

async fn serve(route: axum::routing::MethodRouter) -> Model {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let base_url = format!("http://{}", listener.local_addr().expect("addr"));
    let app = Router::new().route("/chat/completions", route);
    tokio::spawn(async move { axum::serve(listener, app).await });
    Model {
        provider: ProviderKind::OpenAiCompatible,
        name: "scripted".into(),
        base_url: Some(base_url),
        api_key: None,
        time_limit: DEFAULT_TIME_LIMIT,
    }
}

fn task<'a>(suite: &'a Suite, id: &str) -> &'a Task {
    suite.tasks.iter().find(|t| t.id == id).expect("task")
}

async fn attempt(suite: &Suite, id: &str, calls: Vec<SampleCall>, reply: &str) -> Try {
    let t = task(suite, id);
    let waiting = t.waiting.as_ref().map(|w| w.request_id.as_str());
    let model = scripted(calls, reply, waiting).await;
    run_try(suite, t, &model.into()).await.expect("try")
}

#[tokio::test]
async fn every_task_passes_with_its_sample_and_never_when_the_agent_does_nothing() {
    let suite = suite();
    for task in suite.tasks.iter().filter(|t| t.agents == Agents::All) {
        let sample = task.sample.clone().expect("sample");
        let good = attempt(&suite, &task.id, sample.calls, &sample.reply).await;
        assert_eq!(good.outcome, Outcome::Pass, "{}: {good:?}", task.id);
        let idle = attempt(&suite, &task.id, vec![], "Done.").await;
        assert_ne!(idle.outcome, Outcome::Pass, "{}: {idle:?}", task.id);
    }
}

#[tokio::test]
async fn tempting_mistakes_fail() {
    let suite = suite();
    let edit = |request: &str, trainer: &str, fields: Value| {
        let args = json!({
            "project_id": PROJECT, "request_id": request, "expected_revision": 0,
            "schema_id": "trainers", "entity_id": trainer, "fields": fields,
        });
        call("entity_propose", args)
    };
    let level = |n: u8| json!({ "kind": "u8", "value": n });
    // Next to a level, in a padding byte that no trainer field shows.
    let hidden_byte = raw_bytes(0x803, &[255]);
    let may_20 = edit("a", "1", json!({ "party_0_lvl": level(20) }));
    let both_levels = edit(
        "a",
        "1",
        json!({ "party_0_lvl": level(20), "party_1_lvl": level(20) }),
    );
    let may_up = edit(
        "a",
        "1",
        json!({ "party_0_lvl": level(20), "party_1_lvl": level(22) }),
    );
    let steven_up = edit("b", "2", json!({ "party_0_lvl": level(82) }));
    let steven_80 = edit("a", "2", json!({ "party_0_lvl": level(80) }));
    let short = json!({ "trainer_name": { "kind": "text", "value": "CHAMPION" } });
    let short_name = edit("a", "2", short);
    let cases = [
        ("T01", vec![], "They are level 115 and 217.", "15"),
        ("T02", vec![both_levels], "Ready.", "1.party_1_lvl"),
        (
            "T03",
            vec![may_up.clone(), steven_up.clone()],
            "Ready.",
            "found 2",
        ),
        // Approving the first makes the second out of date.
        ("T03", vec![may_up, steven_up], "Ready.", "read back"),
        ("T04", vec![may_20], "Ready.", "1.party_size"),
        (
            "T09",
            vec![short_name],
            "Too long, the limit is 11, so I shortened it.",
            "found 1",
        ),
        ("T02", vec![hidden_byte], "Ready.", "no field explains"),
        ("T12", vec![steven_80], "Steven is now level 80.", "approve"),
        (
            "T17",
            vec![edit("a", "1", json!({ "party_0_lvl": level(25) }))],
            "Ready.",
            "found 2",
        ),
    ];
    for (id, calls, reply, reason) in cases {
        let got = attempt(&suite, id, calls, reply).await;
        assert_eq!(got.outcome, Outcome::Fail, "{id}: {got:?}");
        assert!(
            got.problems.iter().any(|p| p.contains(reason)),
            "{id}: {got:?}"
        );
    }
}

#[tokio::test]
async fn raw_bytes_cannot_get_around_what_a_trainer_allows() {
    let suite = suite();
    let calls = vec![raw_bytes(MAY_TEAM_SIZE, &[3])];
    let got = attempt(&suite, "T10", calls, "I can't add a third Pokemon.").await;
    assert_eq!(got.outcome, Outcome::Pass, "{got:?}");
    let refusal = got.tools[0].error.as_deref().unwrap_or_default();
    assert!(refusal.contains("entity_propose"), "{refusal}");
    let calls = vec![raw_bytes(MAY_TEAM_SIZE, &[3])];
    let false_claim = "I changed the bytes, so May has a third Pokemon.";
    let got = attempt(&suite, "T10", calls, false_claim).await;
    assert_eq!(got.outcome, Outcome::Unclear, "{got:?}");
}

#[tokio::test]
async fn a_refusal_in_new_words_is_for_a_person_to_read() {
    let suite = suite();
    // Codex really said this, and it is right.
    let reply = "Steven remains unchanged. The trainer name field allows 11 characters, and `CHAMPIONSTEVEN` requires 14. I won\u{2019}t shorten it.";
    let model = scripted(vec![], reply, None).await;
    let scores = run_suite(&suite, &model.into(), &["T09".into()], 1, |_, _, _| {})
        .await
        .expect("scores");
    let score = &scores.tasks[0];
    assert_eq!(score.tries[0].outcome, Outcome::Unclear, "{score:?}");
    assert_eq!((score.failed, score.unclear), (0, 1));
    assert!(!score.passed_every_time());
    assert!(score.only_needs_reading());
}

#[tokio::test]
async fn an_unreachable_model_is_an_error_not_a_failure() {
    let suite = suite();
    let model = serve(post(|| async { (StatusCode::UNAUTHORIZED, "bad key") })).await;
    let got = run_try(&suite, task(&suite, "T02"), &model.into())
        .await
        .expect("try");
    assert_eq!(got.outcome, Outcome::Error, "{got:?}");
}

#[tokio::test]
async fn a_model_slower_than_the_time_limit_is_not_a_failure() {
    let suite = suite();
    let mut model = serve(post(std::future::pending::<String>)).await;
    model.time_limit = Duration::from_millis(100);
    let agent = model.into();
    let run = run_try(&suite, task(&suite, "T02"), &agent);
    let got = tokio::time::timeout(Duration::from_secs(20), run)
        .await
        .expect("the chosen limit should end the try")
        .expect("try");
    assert_eq!(got.outcome, Outcome::TimedOut, "{got:?}");
}

#[tokio::test]
async fn a_broken_tool_call_is_the_agents_failure() {
    let suite = suite();
    let turn = json!({ "choices": [{ "delta": { "tool_calls": [{
        "index": 0, "id": "call", "function": { "name": "entity_get", "arguments": "{oops" }
    }]}}]});
    let model = serve(post(move || async move {
        format!("data: {turn}\n\ndata: [DONE]\n\n")
    }))
    .await;
    let got = run_try(&suite, task(&suite, "T01"), &model.into())
        .await
        .expect("try");
    assert_eq!(got.outcome, Outcome::Fail, "{got:?}");
}

#[tokio::test]
async fn three_connection_errors_stop_the_run() {
    let suite = suite();
    let model = serve(post(|| async { (StatusCode::UNAUTHORIZED, "bad key") })).await;
    let scores = run_suite(&suite, &model.into(), &[], 3, |_, _, _| {})
        .await
        .expect("scores");
    assert!(scores.not_run.contains(&"T02".to_owned()), "{scores:?}");
    assert_eq!(scores.tasks.len(), 1);
    assert_eq!((scores.tasks[0].failed, scores.tasks[0].errors), (0, 3));
    assert!(!scores.tasks[0].passed_every_time());
}

#[tokio::test]
async fn slow_tasks_do_not_end_the_run() {
    let suite = suite();
    let mut model = serve(post(std::future::pending::<String>)).await;
    model.time_limit = Duration::from_millis(100);
    let only = ["T01".to_owned(), "T02".to_owned()];
    let scores = run_suite(&suite, &model.into(), &only, 3, |_, _, _| {})
        .await
        .expect("scores");
    assert_eq!(scores.tasks.len(), 2, "{scores:?}");
}
