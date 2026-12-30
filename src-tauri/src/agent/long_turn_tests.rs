use serde_json::{json, Value};

use crate::agent::config::{AgentError, ProviderKind};
use crate::agent::conversation_tests::{configure, say, send, Script};
use crate::agent::host::{AgentSendInput, MAX_TOOL_ROUNDS, TOO_MANY_ROUNDS};
use crate::agent::host_tests::setup_host;
use crate::agent::usage::{ChatTokens, ChatUsage};

const LOCAL: ProviderKind = ProviderKind::OpenAiCompatible;

/// One request for a tool, in each provider's own format.
fn call(provider: ProviderKind) -> Vec<Value> {
    match provider {
        ProviderKind::Anthropic => vec![
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "c", "name": "checkpoint_list"}}),
        ],
        ProviderKind::Gemini => vec![
            json!({"candidates": [{"content": {"parts": [{"functionCall": {"name": "checkpoint_list", "args": {}}}]}}]}),
        ],
        ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => vec![
            json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "c", "function": {"name": "checkpoint_list", "arguments": "{}"}}]}}]}),
        ],
    }
}

fn answer(provider: ProviderKind, text: &str) -> Vec<Value> {
    match provider {
        ProviderKind::Anthropic => {
            vec![
                json!({"type": "content_block_delta", "delta": {"type": "text_delta", "text": text}}),
            ]
        }
        ProviderKind::Gemini => {
            vec![json!({"candidates": [{"content": {"parts": [{"text": text}]}}]})]
        }
        ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => say(text),
    }
}

/// Every allowed round of tool calls, then `rest`.
fn out_of_rounds(provider: ProviderKind, rest: Vec<Vec<Value>>) -> Vec<Vec<Value>> {
    let mut replies = vec![call(provider); MAX_TOOL_ROUNDS];
    replies.extend(rest);
    replies
}

#[tokio::test]
async fn a_turn_that_runs_out_of_tool_calls_still_answers_the_person() {
    for (provider, field, off) in [
        (
            ProviderKind::Anthropic,
            "tool_choice",
            json!({"type": "none"}),
        ),
        (
            ProviderKind::Gemini,
            "toolConfig",
            json!({"functionCallingConfig": {"mode": "NONE"}}),
        ),
        (LOCAL, "tool_choice", json!("none")),
    ] {
        let (dir, host, _writer, _events) = setup_host("out-of-rounds").await;
        let done = answer(provider, "One change waits for you.");
        let (script, base_url) = Script::serve(out_of_rounds(provider, vec![done])).await;
        configure(&host, provider, "m", &base_url);
        assert_eq!(
            send(&host, "proj-1", "Raise HP").await,
            "One change waits for you.",
            "{provider:?}"
        );
        assert!(script.body(MAX_TOOL_ROUNDS - 1)[field].is_null());
        assert_eq!(script.body(MAX_TOOL_ROUNDS)[field], off, "{provider:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[tokio::test]
async fn the_next_request_does_not_repeat_that_tool_calls_ran_out() {
    let (dir, host, _writer, _events) = setup_host("ran-out-once").await;
    let replies = out_of_rounds(LOCAL, vec![say("Done."), say("Sure.")]);
    let (script, base_url) = Script::serve(replies).await;
    configure(&host, LOCAL, "m", &base_url);
    send(&host, "proj-1", "Raise HP").await;
    send(&host, "proj-1", "Now lower it").await;
    let last = script.body(MAX_TOOL_ROUNDS)["messages"].clone();
    let next = script.body(MAX_TOOL_ROUNDS + 1);
    let (last, repeated) = (
        last.as_array().unwrap(),
        next["messages"].as_array().unwrap(),
    );
    assert_eq!(last.last().unwrap()["role"], "user", "asks for a summary");
    assert!(!repeated.contains(last.last().unwrap()));
    assert!(next["tool_choice"].is_null(), "tools work again");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Some servers ignore the request to stop calling tools.
#[tokio::test]
async fn a_tool_call_after_the_limit_never_runs() {
    let (dir, host, _writer, _events) = setup_host("ignores-limit").await;
    let mut both = say("Here is where I got to.");
    both.extend(call(LOCAL));
    let (_script, base_url) = Script::serve(out_of_rounds(LOCAL, vec![both])).await;
    configure(&host, LOCAL, "m", &base_url);
    let input = |prompt: &str| AgentSendInput {
        project_id: "proj-1".into(),
        prompt: prompt.into(),
    };
    let reply = host.send_message(input("one")).await.expect("reply");
    assert_eq!(reply.content, "Here is where I got to.");
    assert_eq!(reply.tool_calls, MAX_TOOL_ROUNDS);

    let (_script, base_url) = Script::serve(out_of_rounds(LOCAL, vec![call(LOCAL)])).await;
    configure(&host, LOCAL, "m", &base_url);
    let err = host.send_message(input("two")).await.expect_err("silent");
    assert_eq!(
        err.to_string(),
        AgentError::Provider(TOO_MANY_ROUNDS.into()).to_string()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The last request holds the whole chat, so its count is how full the chat is.
#[tokio::test]
async fn a_reply_says_how_many_tokens_the_provider_counted() {
    let counted = |provider: ProviderKind, tokens: u64| match provider {
        ProviderKind::Anthropic => vec![
            json!({"type": "message_start", "message": {"usage": {"input_tokens": tokens - 7, "output_tokens": 1}}}),
            json!({"type": "message_delta", "delta": {}, "usage": {"output_tokens": 7}}),
        ],
        ProviderKind::Gemini => vec![json!({"usageMetadata": {"totalTokenCount": tokens}})],
        ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => {
            vec![json!({"choices": [], "usage": {"total_tokens": tokens}})]
        }
    };
    let ask = json!({"include_usage": true});
    for (provider, asks) in [
        (ProviderKind::Anthropic, Value::Null),
        (ProviderKind::Gemini, Value::Null),
        (ProviderKind::OpenAi, ask.clone()),
        (LOCAL, ask),
    ] {
        let (dir, host, _writer, _events) = setup_host("counted").await;
        let first = [call(provider), counted(provider, 100)].concat();
        // Whatever follows the count doesn't take it back.
        let after = vec![json!({"type": "message_stop"})];
        let last = [answer(provider, "Done."), counted(provider, 150), after].concat();
        let silent = answer(provider, "Again.");
        let (script, base_url) = Script::serve(vec![first, last, silent]).await;
        configure(&host, provider, "m", &base_url);

        for used in [Some(150), None] {
            let input = AgentSendInput {
                project_id: "proj-1".into(),
                prompt: "Raise HP".into(),
            };
            let reply = host.send_message(input).await.expect("reply");
            let tokens = used.map(|used| ChatTokens { used, window: None });
            let limits = Vec::new();
            assert_eq!(reply.usage, ChatUsage { limits, tokens }, "{provider:?}");
        }
        assert_eq!(script.body(0)["stream_options"], asks, "{provider:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
