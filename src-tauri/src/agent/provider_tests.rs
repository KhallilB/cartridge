use axum::body::Body;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use reqwest::Client;
use serde_json::json;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use crate::agent::config::{AgentConfig, AgentError, ProviderKind, SecretString};
use crate::agent::providers::{stream_turn, test_connection, ChatMessage};

async fn spawn_mock(router: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn anthropic_openai_gemini_stream_text_tool_calls_and_redact_errors() {
    let app = Router::new()
        .route(
            "/v1/models",
            get(|headers: HeaderMap| async move {
                if headers.get("x-api-key").and_then(|v| v.to_str().ok()) == Some("sk-ant-key") {
                    (StatusCode::OK, Json(json!({"data": []}))).into_response()
                } else {
                    (StatusCode::UNAUTHORIZED, "denied sk-ant-bad").into_response()
                }
            }),
        )
        .route(
            "/v1/messages",
            post(|| async {
                let sse = format!(
                    "data: {}\n\ndata: {}\n\ndata: {}\n\n",
                    json!({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "tu_1", "name": "agent_focus"}}),
                    json!({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": "{\"entity_id\":\"0x1\"}"}}),
                    json!({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "Done — ready"}}),
                );
                Response::builder()
                    .header("content-type", "text/event-stream")
                    .body(Body::from(sse))
                    .expect("resp")
            }),
        )
        .route(
            "/chat/completions",
            post(|| async {
                // Split multi-byte em-dash across two chunks to verify UTF-8 byte buffering.
                let full = format!(
                    "data: {}\n\ndata: [DONE]\n\n",
                    json!({"choices": [{"delta": {"content": "Hi — OK"}}]})
                );
                let bytes = full.into_bytes();
                let split = bytes.iter().position(|&b| b == 0xE2).expect("em-dash") + 1;
                let part1 = bytes[..split].to_vec();
                let part2 = bytes[split..].to_vec();
                let stream = futures_util::stream::iter(vec![
                    Ok::<_, std::io::Error>(part1),
                    Ok::<_, std::io::Error>(part2),
                ]);
                Response::builder()
                    .header("content-type", "text/event-stream")
                    .body(Body::from_stream(stream))
                    .expect("resp")
            }),
        )
        .route(
            "/v1beta/models/gemini-2.5-pro:streamGenerateContent",
            post(|headers: HeaderMap| async move {
                let key = headers
                    .get("x-goog-api-key")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                if key == "bad-gem-key" {
                    return (StatusCode::UNAUTHORIZED, format!("bad {key}")).into_response();
                }
                let sse = format!(
                    "data: {}\n\n",
                    json!({"candidates": [{"content": {"parts": [{"text": "Gem ok"}, {"functionCall": {"name": "checkpoint_list", "args": {"project_id": "p1"}}}]}}]})
                );
                Response::builder()
                    .header("content-type", "text/event-stream")
                    .body(Body::from(sse))
                    .expect("resp")
            }),
        );

    let base = spawn_mock(app).await;
    let client = Client::new();
    let cancel = CancellationToken::new();

    // Anthropic: test_connection + streaming tool_use + text.
    let ant_cfg = AgentConfig {
        provider: ProviderKind::Anthropic,
        model: "claude-sonnet-4-5".into(),
        base_url: Some(base.clone()),
    };
    let ant_key = SecretString::new("sk-ant-key");
    test_connection(&client, &ant_cfg, Some(&ant_key))
        .await
        .expect("anthropic models ok");
    let bad_ant = SecretString::new("sk-ant-bad");
    let err = test_connection(&client, &ant_cfg, Some(&bad_ant))
        .await
        .expect_err("bad key fails");
    assert_eq!(err.code(), "PROVIDER_ERROR");
    assert!(!err.to_string().contains("sk-ant-bad"));

    let mut deltas = Vec::new();
    let (text, calls) = stream_turn(
        &client,
        &ant_cfg,
        Some(&ant_key),
        &[ChatMessage::User("hi".into())],
        &[],
        &cancel,
        |d| deltas.push(d.to_owned()),
    )
    .await
    .expect("anthropic stream");
    assert_eq!(text, "Done — ready");
    assert_eq!(deltas, vec!["Done — ready"]);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].name, "agent_focus");
    assert_eq!(calls[0].arguments, json!({"entity_id": "0x1"}));

    // OpenAI-compatible: split UTF-8 chunk preserved intact.
    let oai_cfg = AgentConfig {
        provider: ProviderKind::OpenAiCompatible,
        model: "local".into(),
        base_url: Some(base.clone()),
    };
    let (oai_text, _) = stream_turn(
        &client,
        &oai_cfg,
        None,
        &[ChatMessage::User("hi".into())],
        &[],
        &cancel,
        |_| {},
    )
    .await
    .expect("openai stream");
    assert_eq!(oai_text, "Hi — OK");

    // Gemini: text + functionCall + redacted error.
    let gem_cfg = AgentConfig {
        provider: ProviderKind::Gemini,
        model: "gemini-2.5-pro".into(),
        base_url: Some(base),
    };
    let (gem_text, gem_calls) = stream_turn(
        &client,
        &gem_cfg,
        Some(&SecretString::new("good-gem-key")),
        &[ChatMessage::User("hi".into())],
        &[],
        &cancel,
        |_| {},
    )
    .await
    .expect("gemini stream");
    assert_eq!(gem_text, "Gem ok");
    assert_eq!(gem_calls.len(), 1);
    assert_eq!(gem_calls[0].name, "checkpoint_list");

    let gem_err = stream_turn(
        &client,
        &gem_cfg,
        Some(&SecretString::new("bad-gem-key")),
        &[ChatMessage::User("hi".into())],
        &[],
        &cancel,
        |_| {},
    )
    .await
    .expect_err("bad gemini key fails");
    assert!(matches!(gem_err, AgentError::Provider(_)));
    assert!(!gem_err.to_string().contains("bad-gem-key"));
}

#[tokio::test]
async fn preserves_gemini_thought_signature_rejects_inline_sse_errors_and_malformed_tool_args() {
    use axum::extract::State;
    use serde_json::Value;
    use std::sync::{Arc, RwLock};

    let captured_replay = Arc::new(RwLock::new(None::<Value>));
    let app = Router::new()
        .route(
            "/v1beta/models/gemini-2.5-pro:streamGenerateContent",
            post(|State(cap): State<Arc<RwLock<Option<Value>>>>, Json(body): Json<Value>| async move {
                if body["contents"].as_array().is_some_and(|a| a.len() > 1) {
                    *cap.write().expect("write replay") = Some(body);
                    let sse = format!(
                        "data: {}\n\n",
                        json!({"candidates": [{"content": {"parts": [{"text": "replayed ok"}]}}]})
                    );
                    return Response::builder()
                        .header("content-type", "text/event-stream")
                        .body(Body::from(sse))
                        .expect("resp");
                }
                let sse = format!(
                    "data: {}\n\n",
                    json!({"candidates": [{"content": {"parts": [{
                        "functionCall": {"name": "agent_focus", "args": {"entity_id": "1"}},
                        "thoughtSignature": "opaque-sig-abc123"
                    }]}}]})
                );
                Response::builder()
                    .header("content-type", "text/event-stream")
                    .body(Body::from(sse))
                    .expect("resp")
            }),
        )
        .route(
            "/v1/messages",
            post(|| async {
                let sse = format!(
                    "event: error\ndata: {}\n\n",
                    json!({"type": "error", "error": {"type": "overloaded_error", "message": "failed for sk-ant-secret"}})
                );
                Response::builder()
                    .header("content-type", "text/event-stream")
                    .body(Body::from(sse))
                    .expect("resp")
            }),
        )
        .route(
            "/chat/completions",
            post(|| async {
                let sse = format!(
                    "data: {}\n\ndata: [DONE]\n\n",
                    json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "c1", "function": {"name": "changes_propose", "arguments": "{\"truncated\":"}}]}}]})
                );
                Response::builder()
                    .header("content-type", "text/event-stream")
                    .body(Body::from(sse))
                    .expect("resp")
            }),
        )
        .with_state(captured_replay.clone());

    let base = spawn_mock(app).await;
    let client = Client::new();
    let cancel = CancellationToken::new();

    // 1. Gemini thoughtSignature captured and replayed unchanged on next turn.
    let gem_cfg = AgentConfig {
        provider: ProviderKind::Gemini,
        model: "gemini-2.5-pro".into(),
        base_url: Some(base.clone()),
    };
    let (_, calls) = stream_turn(
        &client,
        &gem_cfg,
        Some(&SecretString::new("gem-key")),
        &[ChatMessage::User("inspect".into())],
        &[],
        &cancel,
        |_| {},
    )
    .await
    .expect("gemini turn 1");
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].thought_signature.as_deref(),
        Some("opaque-sig-abc123")
    );

    let history = vec![
        ChatMessage::User("inspect".into()),
        ChatMessage::Assistant {
            text: String::new(),
            tool_calls: calls,
        },
        ChatMessage::ToolResult {
            call_id: "gemini_0".into(),
            name: "agent_focus".into(),
            content: "{}".into(),
            is_error: false,
        },
    ];
    let (reply, _) = stream_turn(
        &client,
        &gem_cfg,
        Some(&SecretString::new("gem-key")),
        &history,
        &[],
        &cancel,
        |_| {},
    )
    .await
    .expect("gemini turn 2");
    assert_eq!(reply, "replayed ok");
    let replayed = captured_replay
        .read()
        .expect("read replay")
        .clone()
        .expect("turn 2 body captured");
    assert_eq!(
        replayed
            .pointer("/contents/1/parts/0/thoughtSignature")
            .and_then(Value::as_str),
        Some("opaque-sig-abc123")
    );

    // 2. Anthropic inline SSE error inside HTTP 200 stream returns redacted Provider error.
    let ant_cfg = AgentConfig {
        provider: ProviderKind::Anthropic,
        model: "claude-sonnet-4-5".into(),
        base_url: Some(base.clone()),
    };
    let sse_err = stream_turn(
        &client,
        &ant_cfg,
        Some(&SecretString::new("sk-ant-secret")),
        &[ChatMessage::User("hi".into())],
        &[],
        &cancel,
        |_| {},
    )
    .await
    .expect_err("inline SSE error must fail");
    assert_eq!(sse_err.code(), "PROVIDER_ERROR");
    assert!(!sse_err.to_string().contains("sk-ant-secret"));

    // 3. Malformed/truncated tool arguments fail closed instead of substituting {}.
    let oai_cfg = AgentConfig {
        provider: ProviderKind::OpenAiCompatible,
        model: "local".into(),
        base_url: Some(base),
    };
    let bad_args = stream_turn(
        &client,
        &oai_cfg,
        None,
        &[ChatMessage::User("hi".into())],
        &[],
        &cancel,
        |_| {},
    )
    .await
    .expect_err("malformed tool args must fail");
    assert_eq!(bad_args.code(), "PROVIDER_ERROR");
}
