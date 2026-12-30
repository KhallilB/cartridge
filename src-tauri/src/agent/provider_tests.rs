use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use reqwest::Client;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use crate::agent::config::{AgentConfig, AgentError, ProviderKind, SecretString};
use crate::agent::guidance::GUIDANCE;
use crate::agent::providers::{
    http_client, list_models, stream_turn, test_connection, ChatMessage, LIST_TIMEOUT,
};
use crate::runtime::registry::{CommandMeta, RiskLevel};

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
    let (text, calls, _) = stream_turn(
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
    let (oai_text, ..) = stream_turn(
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
    let (gem_text, gem_calls, _) = stream_turn(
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
    let (_, calls, _) = stream_turn(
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
    let (reply, ..) = stream_turn(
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

fn cfg(provider: ProviderKind, base: &str) -> AgentConfig {
    AgentConfig {
        provider,
        model: "m".into(),
        base_url: Some(base.into()),
    }
}

async fn turn(
    cfg: &AgentConfig,
    tools: &[CommandMeta],
    cancel: &CancellationToken,
) -> Result<String, AgentError> {
    let key = SecretString::new("sk-secret");
    let user = [ChatMessage::User("hi".into())];
    let client = http_client()?;
    stream_turn(&client, cfg, Some(&key), &user, tools, cancel, |_| {})
        .await
        .map(|(text, ..)| text)
}

#[tokio::test]
async fn a_reply_the_model_cut_short_is_an_error_not_a_finished_answer() {
    let sse = |v: serde_json::Value| post(move || async move { format!("data: {v}\n\n") });
    let base = spawn_mock(
        Router::new()
            .route(
                "/v1/messages",
                sse(json!({"type": "message_delta", "delta": {"stop_reason": "max_tokens"}})),
            )
            .route(
                "/chat/completions",
                sse(json!({"choices": [{"delta": {"content": "Half"}, "finish_reason": "length"}]})),
            )
            .route(
                "/v1beta/models/m:streamGenerateContent",
                sse(json!({"candidates": [{"content": {"parts": [{"text": "Half"}]}, "finishReason": "MAX_TOKENS"}]})),
            ),
    )
    .await;
    for provider in [
        ProviderKind::Anthropic,
        ProviderKind::OpenAiCompatible,
        ProviderKind::Gemini,
    ] {
        let err = turn(&cfg(provider, &base), &[], &CancellationToken::new())
            .await
            .expect_err("cut-off reply");
        assert!(err.to_string().contains("stopped early"), "{err}");
    }
}

#[tokio::test]
async fn every_provider_sends_the_guidance() {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&sent);
    let base = spawn_mock(
        Router::new().fallback(move |Json(body): Json<Value>| async move {
            seen.lock().expect("lock").push(body);
            "data: {}\n\n"
        }),
    )
    .await;
    for provider in [
        ProviderKind::Anthropic,
        ProviderKind::Gemini,
        ProviderKind::OpenAi,
        ProviderKind::OpenAiCompatible,
    ] {
        turn(&cfg(provider, &base), &[], &CancellationToken::new())
            .await
            .expect("turn");
        let body = sent.lock().expect("lock").pop().expect("request");
        match provider {
            ProviderKind::Anthropic => {
                assert_eq!(body["system"], GUIDANCE);
                assert_eq!(body["messages"], json!([{"role": "user", "content": "hi"}]));
            }
            ProviderKind::Gemini => {
                assert_eq!(body["systemInstruction"]["parts"][0]["text"], GUIDANCE);
                assert_eq!(body["contents"][0]["parts"][0]["text"], "hi");
            }
            ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => assert_eq!(
                body["messages"],
                json!([
                    {"role": "system", "content": GUIDANCE},
                    {"role": "user", "content": "hi"}
                ]),
                "{provider:?}"
            ),
        }
    }
}

#[tokio::test]
async fn gemini_tools_use_the_field_that_accepts_full_json_schema() {
    // Gemini's `parameters` rejects `additionalProperties`, which every command schema has.
    let base = spawn_mock(Router::new().route(
        "/v1beta/models/m:streamGenerateContent",
        post(|Json(body): Json<serde_json::Value>| async move {
            let tool = &body["tools"][0]["functionDeclarations"][0];
            let ok = tool.get("parameters").is_none()
                && tool["parametersJsonSchema"]["additionalProperties"] == json!(false);
            let text = if ok { "accepted" } else { "rejected" };
            let reply = json!({"candidates": [{"content": {"parts": [{"text": text}]}, "finishReason": "STOP"}]});
            format!("data: {reply}\n\n")
        }),
    ))
    .await;
    let tool = CommandMeta {
        name: "entity_get".into(),
        description: "Read an entity".into(),
        risk: RiskLevel::ReadOnly,
        required_capabilities: vec![],
        input_schema: json!({"type": "object", "additionalProperties": false}),
    };
    let reply = turn(
        &cfg(ProviderKind::Gemini, &base),
        &[tool],
        &CancellationToken::new(),
    )
    .await
    .expect("turn");
    assert_eq!(reply, "accepted");
}

#[tokio::test]
async fn redirects_never_carry_the_api_key_to_another_host() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let leaked = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&leaked);
    let other = spawn_mock(
        Router::new().fallback(move |headers: HeaderMap| async move {
            if headers.contains_key("x-api-key") || headers.contains_key("x-goog-api-key") {
                seen.store(true, Ordering::SeqCst);
            }
            "data: {}\n\n"
        }),
    )
    .await;
    let base = spawn_mock(Router::new().fallback(move || async move {
        (StatusCode::TEMPORARY_REDIRECT, [("location", other)]).into_response()
    }))
    .await;
    for provider in [ProviderKind::Anthropic, ProviderKind::Gemini] {
        turn(&cfg(provider, &base), &[], &CancellationToken::new())
            .await
            .expect_err("a redirect is not an answer");
    }
    assert!(!leaked.load(Ordering::SeqCst), "key sent to another host");
}

#[tokio::test]
async fn stop_works_while_an_error_reply_stalls() {
    let base = spawn_mock(Router::new().fallback(|| async {
        let never = futures_util::stream::pending::<Result<Vec<u8>, std::io::Error>>();
        (StatusCode::INTERNAL_SERVER_ERROR, Body::from_stream(never)).into_response()
    }))
    .await;
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        stop.cancel();
    });
    let cfg = cfg(ProviderKind::Anthropic, &base);
    let res = tokio::time::timeout(std::time::Duration::from_secs(5), turn(&cfg, &[], &cancel))
        .await
        .expect("stop must end the turn");
    assert!(matches!(res, Err(AgentError::Cancelled)), "{res:?}");
}

/// Some servers of OpenAI's kind refuse a field they don't know.
#[tokio::test]
async fn a_server_that_refuses_to_count_tokens_is_asked_again_without() {
    // An answer can repeat the whole request before it says what is wrong.
    let late = format!("{} unknown field stream_options", "made up ".repeat(100));
    let named = "stream_options: extra inputs are not permitted";
    let long = "prompt is too long";
    let (own, local) = (ProviderKind::OpenAi, ProviderKind::OpenAiCompatible);
    for (provider, status, says, always, requests, expected) in [
        (own, 400, named, false, 2, "Hi"),
        (own, 422, late.as_str(), false, 2, "Hi"),
        (own, 400, long, false, 1, "PROVIDER_ERROR"),
        // Other servers may refuse the field without a word about it.
        (local, 400, "bad request", false, 2, "Hi"),
        (local, 422, "", false, 2, "Hi"),
        (local, 400, long, true, 2, "PROVIDER_ERROR"),
        (local, 500, named, false, 1, "PROVIDER_ERROR"),
    ] {
        let sent = Arc::new(Mutex::new(Vec::<Value>::new()));
        let (seen, answer) = (Arc::clone(&sent), says.to_owned());
        let base = spawn_mock(
            Router::new().fallback(move |Json(body): Json<Value>| async move {
                let refuses = always || !body["stream_options"].is_null();
                seen.lock().expect("lock").push(body);
                if refuses {
                    let status = StatusCode::from_u16(status).expect("status");
                    return (status, answer).into_response();
                }
                let reply = json!({"choices": [{"delta": {"content": "Hi"}}]});
                format!("data: {reply}\n\n").into_response()
            }),
        )
        .await;
        let cfg = cfg(provider, &base);

        let reply = turn(&cfg, &[], &CancellationToken::new()).await;

        let reply = reply.unwrap_or_else(|error| error.code().to_owned());
        assert_eq!(reply, expected, "{provider:?} HTTP {status} {says}");
        let sent = sent.lock().expect("lock");
        assert_eq!(sent.len(), requests, "{provider:?} HTTP {status} {says}");
        if let [first, second] = &sent[..] {
            let mut same = first.clone();
            same.as_object_mut()
                .expect("object")
                .remove("stream_options");
            assert_eq!(second, &same);
        }
    }
}

#[tokio::test]
async fn stop_works_during_the_try_without_the_token_count() {
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let base = spawn_mock(
        Router::new().fallback(move |Json(body): Json<Value>| async move {
            if !body["stream_options"].is_null() {
                return StatusCode::BAD_REQUEST;
            }
            stop.cancel();
            std::future::pending().await
        }),
    )
    .await;
    let cfg = cfg(ProviderKind::OpenAiCompatible, &base);
    let limit = std::time::Duration::from_secs(5);

    let reply = tokio::time::timeout(limit, turn(&cfg, &[], &cancel)).await;

    assert_eq!(reply.expect("in time"), Err(AgentError::Cancelled));
}

fn page_of(uri: axum::http::Uri, name: &str) -> String {
    let url = url::Url::parse(&format!("http://mock{uri}")).expect("url");
    let found = url.query_pairs().find(|(key, _)| key == name);
    found
        .map(|(_, value)| value.into_owned())
        .unwrap_or_default()
}

async fn listed(provider: ProviderKind, base: &str, key: Option<&str>) -> Vec<(String, String)> {
    let client = http_client().expect("client");
    let key = key.map(SecretString::new);
    let models = list_models(LIST_TIMEOUT, &client, &cfg(provider, base), key.as_ref())
        .await
        .expect("listed")
        .models;
    models.into_iter().map(|m| (m.id, m.name)).collect()
}

fn pairs(rows: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = |(id, name): &(&str, &str)| (id.to_string(), name.to_string());
    rows.iter().map(owned).collect()
}

#[tokio::test]
async fn lists_models_from_each_provider() {
    let app = Router::new()
        .route(
            "/v1/models",
            get(|headers: HeaderMap, uri: axum::http::Uri| async move {
                assert_eq!(headers["x-api-key"], "made-up-key");
                assert!(!uri.to_string().contains("made-up-key"));
                Json(match page_of(uri, "after_id").as_str() {
                    "" => json!({"data": [{"id": "made-up-one", "display_name": "Made Up One"}],
                                 "has_more": true, "last_id": "made-up-one"}),
                    "made-up-one" => json!({"data": [{"id": "made-up-two"}],
                                            "has_more": false, "last_id": "made-up-two"}),
                    other => panic!("after {other}"),
                })
            }),
        )
        .route(
            "/v1beta/models",
            get(|headers: HeaderMap, uri: axum::http::Uri| async move {
                assert_eq!(headers["x-goog-api-key"], "made-up-key");
                assert!(!uri.to_string().contains("made-up-key"));
                Json(match page_of(uri, "pageToken").as_str() {
                    "" => json!({"models": [
                        {"name": "models/made-up-chat", "displayName": "Made Up Chat",
                         "supportedGenerationMethods": ["generateContent", "countTokens"]},
                        {"name": "models/made-up-vectors",
                         "supportedGenerationMethods": ["embedContent"]}
                    ], "nextPageToken": "p 2&"}),
                    // Says nothing about what it can do, so it stays.
                    "p 2&" => json!({"models": [{"name": "models/made-up-quiet"}]}),
                    other => panic!("token {other}"),
                })
            }),
        )
        .route(
            "/models",
            get(|headers: HeaderMap| async move {
                assert_eq!(headers["authorization"], "Bearer made-up-key");
                Json(json!({"object": "list", "data": [
                    {"id": "made-up-embed"}, {"id": "made-up-chat"}, {"id": "made-up-chat"}, {"id": " "}
                ]}))
            }),
        )
        // Ollama's answer with nothing installed.
        .route("/none/models", get(|| async { Json(json!({"object": "list", "data": null})) }));
    let base = spawn_mock(app).await;
    let key = Some("made-up-key");

    assert_eq!(
        listed(ProviderKind::Anthropic, &base, key).await,
        pairs(&[
            ("made-up-one", "Made Up One"),
            ("made-up-two", "made-up-two")
        ])
    );
    assert_eq!(
        listed(ProviderKind::Gemini, &base, key).await,
        pairs(&[
            ("made-up-chat", "Made Up Chat"),
            ("made-up-quiet", "made-up-quiet")
        ])
    );
    for provider in [ProviderKind::OpenAi, ProviderKind::OpenAiCompatible] {
        assert_eq!(
            listed(provider, &base, key).await,
            pairs(&[
                ("made-up-embed", "made-up-embed"),
                ("made-up-chat", "made-up-chat")
            ])
        );
    }
    let none = format!("{base}/none");
    assert_eq!(
        listed(ProviderKind::OpenAiCompatible, &none, None).await,
        pairs(&[])
    );
}

#[tokio::test]
async fn a_model_list_that_cannot_be_read_says_why_without_the_reply() {
    let elsewhere = spawn_mock(Router::new().route(
        "/models",
        get(|| async { panic!("the key followed a redirect") as &str }),
    ))
    .await;
    let reply = |status: StatusCode, body: String| get(move || async move { (status, body) });
    let big = json!({"data": [{"id": "x".repeat(1024 * 1024)}]}).to_string();
    let app = Router::new()
        .route(
            "/denied/models",
            reply(StatusCode::UNAUTHORIZED, "no made-up-key".into()),
        )
        .route(
            "/missing/models",
            reply(StatusCode::NOT_FOUND, "made-up-key".into()),
        )
        .route(
            "/broken/models",
            reply(StatusCode::INTERNAL_SERVER_ERROR, "made-up-key".into()),
        )
        .route(
            "/page/models",
            reply(StatusCode::OK, "<p>made-up-key</p>".into()),
        )
        .route(
            "/other/models",
            reply(StatusCode::OK, "{\"made-up-key\": []}".into()),
        )
        .route("/big/models", reply(StatusCode::OK, big))
        .route(
            "/moved/models",
            get(move || async move {
                (
                    StatusCode::FOUND,
                    [("location", format!("{elsewhere}/models"))],
                )
            }),
        );
    let base = spawn_mock(app).await;
    let client = http_client().expect("client");
    let key = SecretString::new("made-up-key");
    for (at, why) in [
        ("denied", "didn't accept the API key"),
        ("missing", "no model list"),
        ("broken", "HTTP 500"),
        ("page", "wasn't a model list"),
        ("other", "wasn't a model list"),
        ("big", "too large"),
        ("moved", "redirects"),
    ] {
        let cfg = cfg(ProviderKind::OpenAiCompatible, &format!("{base}/{at}"));
        let err = list_models(LIST_TIMEOUT, &client, &cfg, Some(&key))
            .await
            .expect_err(at);
        assert_eq!(err.code(), "PROVIDER_ERROR", "{at}");
        assert!(err.to_string().contains(why), "{at}: {err}");
        assert!(!err.to_string().contains("made-up-key"), "{at}: {err}");
    }
}

#[tokio::test]
async fn a_model_list_stops_at_its_page_and_time_limits() {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    let app = Router::new()
        .route(
            "/v1/models",
            get(move || {
                let page = count.fetch_add(1, Ordering::SeqCst);
                async move {
                    let last = format!("made-up-{page}");
                    Json(json!({"data": [{"id": last}], "has_more": true, "last_id": last}))
                }
            }),
        )
        .route(
            "/slow/models",
            get(|| async { std::future::pending::<&str>().await }),
        );
    let base = spawn_mock(app).await;
    let client = http_client().expect("client");
    let endless = cfg(ProviderKind::Anthropic, &base);
    let key = SecretString::new("made-up-key");
    let models = list_models(LIST_TIMEOUT, &client, &endless, Some(&key))
        .await
        .expect("listed");
    assert_eq!(
        (asked.load(Ordering::SeqCst), models.models.len()),
        (10, 10)
    );
    assert!(models.partial, "more was left");

    let slow = cfg(ProviderKind::OpenAiCompatible, &format!("{base}/slow"));
    let limit = Duration::from_millis(50);
    let read = list_models(limit, &client, &slow, None);
    // One request alone may take much longer than this.
    let read = tokio::time::timeout(limit * 50, read).await;
    let err = read.expect("stopped in time").expect_err("slow");
    assert!(err.to_string().contains("too long"), "{err}");
}

#[tokio::test]
async fn openai_pages_are_followed_and_a_list_with_more_left_says_so() {
    let app = Router::new()
        .route(
            "/paged/models",
            get(|uri: axum::http::Uri| async move {
                Json(match page_of(uri, "after").as_str() {
                    "" => json!({"data": [{"id": "made-up-one"}], "has_more": true,
                                 "last_id": "made-up-one"}),
                    "made-up-one" => json!({"data": [{"id": "made-up-two"}], "has_more": false,
                                            "last_id": "made-up-two"}),
                    other => panic!("after {other}"),
                })
            }),
        )
        .route(
            "/plain/models",
            get(|| async { Json(json!({"data": [{"id": "made-up-one"}], "last_id": "x"})) }),
        )
        // Says there is more, but not where.
        .route(
            "/lost/models",
            get(|| async { Json(json!({"data": [{"id": "made-up-one"}], "has_more": true})) }),
        )
        .route(
            "/v1/models",
            get(|| async {
                Json(json!({"data": [{"id": "made-up-one"}], "has_more": true, "last_id": ""}))
            }),
        );
    let base = spawn_mock(app).await;
    let client = http_client().expect("client");
    let key = SecretString::new("made-up-key");
    for (provider, at, count, partial) in [
        (ProviderKind::OpenAi, "/paged", 2, false),
        (ProviderKind::OpenAiCompatible, "/plain", 1, false),
        (ProviderKind::OpenAi, "/lost", 1, true),
        (ProviderKind::Anthropic, "", 1, true),
    ] {
        let cfg = cfg(provider, &format!("{base}{at}"));
        let list = list_models(LIST_TIMEOUT, &client, &cfg, Some(&key))
            .await
            .expect(at);
        assert_eq!((list.models.len(), list.partial), (count, partial), "{at}");
    }
}

#[tokio::test]
async fn an_answer_of_the_wrong_shape_is_not_an_empty_list() {
    let reply = |body: serde_json::Value| get(move || async move { Json(body) });
    let app = Router::new()
        .route(
            "/failed/v1beta/models",
            reply(json!({"error": {"message": "made up"}})),
        )
        .route("/said/v1beta/models", reply(json!({"message": "made up"})))
        .route(
            "/names/v1beta/models",
            reply(json!({"models": ["made-up"]})),
        )
        .route("/names/models", reply(json!({"data": ["made-up"]})))
        .route(
            "/other/models",
            reply(json!({"data": [{"model": "made-up"}]})),
        )
        .route("/none/v1beta/models", reply(json!({})))
        .route("/none/models", reply(json!({"data": []})));
    let base = spawn_mock(app).await;
    let client = http_client().expect("client");
    for (provider, at, is_list) in [
        (ProviderKind::Gemini, "failed", false),
        (ProviderKind::Gemini, "said", false),
        (ProviderKind::Gemini, "names", false),
        (ProviderKind::OpenAiCompatible, "names", false),
        (ProviderKind::OpenAiCompatible, "other", false),
        (ProviderKind::Gemini, "none", true),
        (ProviderKind::OpenAiCompatible, "none", true),
    ] {
        let cfg = cfg(provider, &format!("{base}/{at}"));
        match list_models(LIST_TIMEOUT, &client, &cfg, None).await {
            Ok(list) => assert!(is_list && list.models.is_empty(), "{at}: {list:?}"),
            Err(err) => {
                assert!(!is_list, "{at}: {err}");
                assert_eq!(err.to_string(), "The reply wasn't a model list.", "{at}");
            }
        }
    }
}

#[tokio::test]
async fn a_row_that_cannot_be_read_is_skipped_and_the_list_says_so() {
    let reply = |body: serde_json::Value| get(move || async move { Json(body) });
    let app = Router::new()
        .route(
            "/models",
            reply(json!({"data": [{"id": "a"}, {"id": null}, {"id": "c"}]})),
        )
        .route(
            "/v1beta/models",
            reply(json!({"models": [{"name": "models/a"}, "b", {"name": "models/c"}]})),
        );
    let base = spawn_mock(app).await;
    let client = http_client().expect("client");
    for provider in [ProviderKind::OpenAiCompatible, ProviderKind::Gemini] {
        let list = list_models(LIST_TIMEOUT, &client, &cfg(provider, &base), None)
            .await
            .expect("listed");
        let ids: Vec<_> = list.models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!((ids, list.partial), (vec!["a", "c"], true), "{provider}");
    }
}

#[tokio::test]
async fn a_server_that_does_not_move_on_is_not_asked_again_and_again() {
    let asked = Arc::new(AtomicUsize::new(0));
    let (deaf, stuck) = (Arc::clone(&asked), Arc::clone(&asked));
    let app = Router::new()
        // Ignores `after`: the same page every time.
        .route(
            "/deaf/models",
            get(move || {
                let n = deaf.fetch_add(1, Ordering::SeqCst);
                async move {
                    let last = format!("made-up-cursor-{n}");
                    Json(json!({"data": [{"id": "a"}], "has_more": true, "last_id": last}))
                }
            }),
        )
        // New models, but never a new place to go on from.
        .route(
            "/stuck/models",
            get(move || {
                let n = stuck.fetch_add(1, Ordering::SeqCst);
                async move {
                    let id = format!("made-up-{n}");
                    Json(json!({"data": [{"id": id}], "has_more": true, "last_id": "same"}))
                }
            }),
        );
    let base = spawn_mock(app).await;
    let client = http_client().expect("client");
    for (at, count) in [("deaf", 1), ("stuck", 2)] {
        asked.store(0, Ordering::SeqCst);
        let cfg = cfg(ProviderKind::OpenAiCompatible, &format!("{base}/{at}"));
        let list = list_models(LIST_TIMEOUT, &client, &cfg, None)
            .await
            .expect(at);
        let seen = (
            asked.load(Ordering::SeqCst),
            list.models.len(),
            list.partial,
        );
        // It says there is more, so the list may not be whole.
        assert_eq!(seen, (2, count, true), "{at}");
    }
}
