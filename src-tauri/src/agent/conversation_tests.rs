use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::State;
use axum::response::Response;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::agent::config::{AgentConfig, AgentConfigureInput, AgentError, ProviderKind};
use crate::agent::conversation::Conversation;
use crate::agent::host::{AgentHost, AgentSendInput};
use crate::agent::host_tests::{setup_host, spawn_mock};
use crate::agent::providers::ChatMessage;
use crate::runtime::events::{StudioEvent, StudioEventKind};

/// Plays one scripted reply (a list of SSE events) per request and keeps every request body.
#[derive(Clone, Default)]
struct Script {
    replies: Arc<Mutex<Vec<String>>>,
    bodies: Arc<Mutex<Vec<Value>>>,
}

impl Script {
    async fn serve(replies: Vec<Vec<Value>>) -> (Self, String) {
        let script = Self {
            replies: Arc::new(Mutex::new(
                replies
                    .iter()
                    .rev()
                    .map(|events| events.iter().map(|e| format!("data: {e}\n\n")).collect())
                    .collect(),
            )),
            ..Self::default()
        };
        let app = Router::new()
            .fallback(
                |State(s): State<Script>, Json(body): Json<Value>| async move {
                    s.bodies.lock().expect("bodies").push(body);
                    let sse = s.replies.lock().expect("replies").pop().unwrap_or_default();
                    Response::builder()
                        .header("content-type", "text/event-stream")
                        .body(Body::from(sse))
                        .expect("resp")
                },
            )
            .with_state(script.clone());
        let base_url = spawn_mock(app).await;
        (script, base_url)
    }

    fn body(&self, n: usize) -> Value {
        self.bodies.lock().expect("bodies")[n].clone()
    }
}

fn configure(host: &AgentHost, provider: ProviderKind, model: &str, base_url: &str) {
    host.configure(AgentConfigureInput {
        provider,
        model: model.into(),
        base_url: Some(base_url.into()),
        api_key: Some("test-key".into()),
    })
    .expect("configure");
}

async fn send(host: &AgentHost, project_id: &str, prompt: &str) -> String {
    host.send_message(AgentSendInput {
        project_id: project_id.into(),
        prompt: prompt.into(),
    })
    .await
    .expect("turn")
    .content
}

fn asked(prompt: &str) -> String {
    format!("Active Cartridge project_id: proj-1\n\n{prompt}")
}

/// Runs a tool-using turn, then "yes, but make it 50", and returns the follow-up's request body.
async fn follow_up_body(
    provider: ProviderKind,
    tool_reply: Vec<Value>,
    text_reply: Value,
) -> Value {
    let (dir, host, _writer, _events) = setup_host("follow-up").await;
    let text_reply = vec![text_reply];
    let (script, base_url) = Script::serve(vec![tool_reply, text_reply.clone(), text_reply]).await;
    configure(&host, provider, "m", &base_url);
    assert_eq!(
        send(&host, "proj-1", "Raise HP").await,
        "Shall I set it to 40?"
    );
    send(&host, "proj-1", "yes, but make it 50").await;
    let _ = std::fs::remove_dir_all(&dir);
    script.body(2)
}

/// The tool result's text, checked to be the real reply rather than an error.
fn tool_output(v: &Value) -> String {
    let text = v.as_str().expect("tool result text").to_owned();
    assert!(text.contains("proj-1"), "unexpected tool result: {text}");
    text
}

#[tokio::test]
async fn an_anthropic_follow_up_replays_the_previous_turn() {
    let body = follow_up_body(
        ProviderKind::Anthropic,
        vec![
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "toolu_1", "name": "checkpoint_list"}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": "{\"project_id\":\"proj-1\"}"}}),
        ],
        json!({"type": "content_block_delta", "delta": {"type": "text_delta", "text": "Shall I set it to 40?"}}),
    )
    .await;
    let output = tool_output(&body["messages"][2]["content"][0]["content"]);
    assert_eq!(
        body["messages"],
        json!([
            {"role": "user", "content": asked("Raise HP")},
            {"role": "assistant", "content": [{"type": "tool_use", "id": "toolu_1", "name": "checkpoint_list", "input": {"project_id": "proj-1"}}]},
            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": output, "is_error": false}]},
            {"role": "assistant", "content": [{"type": "text", "text": "Shall I set it to 40?"}]},
            {"role": "user", "content": asked("yes, but make it 50")},
        ])
    );
}

#[tokio::test]
async fn an_openai_compatible_follow_up_replays_the_previous_turn() {
    let body = follow_up_body(
        ProviderKind::OpenAiCompatible,
        vec![json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_1", "function": {"name": "checkpoint_list", "arguments": "{\"project_id\":\"proj-1\"}"}}]}}]})],
        json!({"choices": [{"delta": {"content": "Shall I set it to 40?"}}]}),
    )
    .await;
    let output = tool_output(&body["messages"][2]["content"]);
    assert_eq!(
        body["messages"],
        json!([
            {"role": "user", "content": asked("Raise HP")},
            {"role": "assistant", "content": "", "tool_calls": [{"id": "call_1", "type": "function", "function": {"name": "checkpoint_list", "arguments": "{\"project_id\":\"proj-1\"}"}}]},
            {"role": "tool", "tool_call_id": "call_1", "content": output},
            {"role": "assistant", "content": "Shall I set it to 40?"},
            {"role": "user", "content": asked("yes, but make it 50")},
        ])
    );
}

#[tokio::test]
async fn a_gemini_follow_up_replays_the_previous_turn_with_its_thought_signature() {
    let body = follow_up_body(
        ProviderKind::Gemini,
        vec![json!({"candidates": [{"content": {"parts": [{"functionCall": {"name": "checkpoint_list", "args": {"project_id": "proj-1"}}, "thoughtSignature": "sig-1"}]}}]})],
        json!({"candidates": [{"content": {"parts": [{"text": "Shall I set it to 40?"}]}}]}),
    )
    .await;
    let output =
        tool_output(&body["contents"][2]["parts"][0]["functionResponse"]["response"]["output"]);
    assert_eq!(
        body["contents"],
        json!([
            {"role": "user", "parts": [{"text": asked("Raise HP")}]},
            {"role": "model", "parts": [{"functionCall": {"name": "checkpoint_list", "args": {"project_id": "proj-1"}}, "thoughtSignature": "sig-1"}]},
            {"role": "user", "parts": [{"functionResponse": {"name": "checkpoint_list", "response": {"output": output}}}]},
            {"role": "model", "parts": [{"text": "Shall I set it to 40?"}]},
            {"role": "user", "parts": [{"text": asked("yes, but make it 50")}]},
        ])
    );
}

#[tokio::test]
async fn gemini_gets_parallel_tool_results_together_with_their_call_ids() {
    let (dir, host, _writer, _events) = setup_host("gemini-parallel").await;
    let args = json!({"project_id": "proj-1"});
    let calls = json!([
        {"functionCall": {"id": "fc-1", "name": "checkpoint_list", "args": args}, "thoughtSignature": "sig-1"},
        {"functionCall": {"id": "fc-2", "name": "checkpoint_list", "args": args}},
    ]);
    let text = json!({"candidates": [{"content": {"parts": [{"text": "Done"}]}}]});
    let (script, base_url) = Script::serve(vec![
        vec![json!({"candidates": [{"content": {"parts": calls}}]})],
        vec![text],
    ])
    .await;
    configure(&host, ProviderKind::Gemini, "m", &base_url);
    send(&host, "proj-1", "List them").await;

    let contents = script.body(1)["contents"].clone();
    assert_eq!(contents[1], json!({"role": "model", "parts": calls}));
    let results = contents[2]["parts"].as_array().expect("result parts");
    let ids: Vec<_> = results
        .iter()
        .map(|p| p["functionResponse"]["id"].as_str())
        .collect();
    assert_eq!(ids, [Some("fc-1"), Some("fc-2")]);
    assert_eq!(contents.as_array().map(Vec::len), Some(3));
    let _ = std::fs::remove_dir_all(&dir);
}

fn say(text: &str) -> Vec<Value> {
    vec![json!({"choices": [{"delta": {"content": text}}]})]
}

const LOCAL: ProviderKind = ProviderKind::OpenAiCompatible;

/// The user prompts in a request, oldest first.
fn prompts(body: &Value) -> Vec<String> {
    let messages = body["messages"].as_array().expect("messages");
    messages
        .iter()
        .filter(|m| m["role"] == "user")
        .filter_map(|m| {
            m["content"]
                .as_str()?
                .split("\n\n")
                .nth(1)
                .map(str::to_owned)
        })
        .collect()
}

fn count(rx: &mut tokio::sync::broadcast::Receiver<StudioEvent>, kind: StudioEventKind) -> usize {
    std::iter::from_fn(|| rx.try_recv().ok())
        .filter(|ev| ev.kind == kind)
        .count()
}

#[tokio::test]
async fn another_project_never_sees_the_chat_and_reopening_starts_fresh() {
    let (dir, host, _writer, _events) = setup_host("switch").await;
    let (script, base_url) = Script::serve(vec![say("a"), say("b"), say("c")]).await;
    configure(&host, LOCAL, "m", &base_url);
    send(&host, "proj-1", "one").await;
    send(&host, "proj-2", "two").await;
    send(&host, "proj-1", "three").await;
    assert_eq!(prompts(&script.body(1)), ["two"]);
    assert_eq!(prompts(&script.body(2)), ["three"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn changing_the_provider_settings_clears_the_chat_but_resaving_them_keeps_it() {
    let (dir, host, _writer, events) = setup_host("reconfigure").await;
    let (script, base_url) = Script::serve(vec![say("a"), say("b"), say("c")]).await;
    let mut rx = events.subscribe();
    configure(&host, LOCAL, "m", &base_url);
    send(&host, "proj-1", "one").await;

    configure(&host, LOCAL, "m", &base_url);
    send(&host, "proj-1", "two").await;
    assert_eq!(prompts(&script.body(1)), ["one", "two"]);
    assert_eq!(count(&mut rx, StudioEventKind::AgentChatCleared), 0);

    configure(&host, LOCAL, "other-model", &base_url);
    assert_eq!(count(&mut rx, StudioEventKind::AgentChatCleared), 1);
    send(&host, "proj-1", "three").await;
    assert_eq!(prompts(&script.body(2)), ["three"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn new_chat_forgets_only_the_named_project() {
    let (dir, host, _writer, events) = setup_host("new-chat").await;
    let (script, base_url) = Script::serve(vec![say("a"), say("b"), say("c")]).await;
    configure(&host, LOCAL, "m", &base_url);
    send(&host, "proj-1", "one").await;

    host.new_chat("proj-2");
    send(&host, "proj-1", "two").await;
    assert_eq!(prompts(&script.body(1)), ["one", "two"]);

    let mut rx = events.subscribe();
    host.new_chat("proj-1");
    assert_eq!(count(&mut rx, StudioEventKind::AgentChatCleared), 1);
    send(&host, "proj-1", "three").await;
    assert_eq!(prompts(&script.body(2)), ["three"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_turn_that_failed_after_a_tool_call_is_not_replayed() {
    let (dir, host, _writer, _events) = setup_host("failed").await;
    let call = vec![
        json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "c", "function": {"name": "checkpoint_list", "arguments": "{}"}}]}}]}),
    ];
    let (script, base_url) =
        Script::serve(vec![call, vec![json!({"error": "overloaded"})], say("ok")]).await;
    configure(&host, LOCAL, "m", &base_url);
    let input = AgentSendInput {
        project_id: "proj-1".into(),
        prompt: "one".into(),
    };
    host.send_message(input).await.expect_err("provider error");
    send(&host, "proj-1", "two").await;
    assert_eq!(
        script.body(2)["messages"],
        json!([{"role": "user", "content": asked("two")}])
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn an_empty_final_reply_is_not_replayed_because_anthropic_rejects_empty_messages() {
    let (dir, host, _writer, _events) = setup_host("empty").await;
    let (script, base_url) = Script::serve(vec![vec![json!({"type": "message_stop"})]; 2]).await;
    configure(&host, ProviderKind::Anthropic, "m", &base_url);
    send(&host, "proj-1", "one").await;
    send(&host, "proj-1", "two").await;
    assert_eq!(
        script.body(1)["messages"],
        json!([
            {"role": "user", "content": asked("one")},
            {"role": "user", "content": asked("two")},
        ])
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn the_prompt_is_published_before_the_reply() {
    let (dir, host, _writer, events) = setup_host("prompt-event").await;
    let (_script, base_url) = Script::serve(vec![say("hi")]).await;
    configure(&host, LOCAL, "m", &base_url);
    let mut rx = events.subscribe();
    send(&host, "proj-1", "  hello  ").await;
    let first = rx.try_recv().expect("prompt event");
    let second = rx.try_recv().expect("reply event");
    assert_eq!(first.kind, StudioEventKind::AgentPrompt);
    assert_eq!(first.payload["text"], "hello");
    assert_eq!(second.kind, StudioEventKind::AgentMessage);
    assert_eq!(first.payload["turn_id"], second.payload["turn_id"]);
    let _ = std::fs::remove_dir_all(&dir);
}

fn config() -> AgentConfig {
    AgentConfig {
        provider: LOCAL,
        model: "m".into(),
        base_url: None,
    }
}

fn user(text: impl Into<String>) -> Vec<ChatMessage> {
    vec![ChatMessage::User(text.into())]
}

fn history(chat: &Conversation) -> Vec<String> {
    let (_turn, messages) = chat.begin(u64::MAX, "p", &config());
    messages
        .into_iter()
        .map(|m| match m {
            ChatMessage::User(t) => t,
            other => panic!("unexpected {other:?}"),
        })
        .collect()
}

#[test]
fn a_turn_that_was_stopped_replaced_or_cleared_cannot_enter_the_history() {
    let chat = Conversation::default();
    let (stopped, _) = chat.begin(1, "p", &config());
    assert!(chat.cancel());
    assert_eq!(stopped.finish(user("stopped")), Err(AgentError::Cancelled));

    let (replaced, _) = chat.begin(2, "p", &config());
    let (cleared, _) = chat.begin(3, "p", &config());
    assert!(replaced.cancel.is_cancelled());
    assert_eq!(
        replaced.finish(user("replaced")),
        Err(AgentError::Cancelled)
    );
    assert!(chat.clear("p"));
    assert!(cleared.cancel.is_cancelled());
    assert_eq!(cleared.finish(user("cleared")), Err(AgentError::Cancelled));

    let (kept, _) = chat.begin(4, "p", &config());
    assert_eq!(kept.finish(user("kept")), Ok(()));
    assert_eq!(history(&chat), ["kept"]);
}

#[test]
fn history_drops_the_oldest_whole_turns_and_always_keeps_the_newest() {
    let chat = Conversation::default();
    let add = |n: u64, text: String| {
        let (turn, _) = chat.begin(n, "p", &config());
        turn.finish(user(text)).expect("finish");
    };
    for n in 1..=22 {
        add(n, n.to_string());
    }
    let kept = history(&chat);
    assert_eq!(kept.len(), 20);
    assert_eq!(kept[0], "3");

    add(23, "x".repeat(199_998));
    assert_eq!(history(&chat)[0], "22", "only what still fits stays");
    add(24, "y".repeat(300_000));
    assert_eq!(history(&chat).len(), 1);
}
