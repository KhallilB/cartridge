use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::net::TcpListener;

use crate::agent::cli::{CliKind, Effort};
use crate::agent::config::{
    AgentConfigStore, AgentConfigureInput, AgentError, AgentStatus, ProviderKind, SecretStore,
    AGENT_CONFIG_FILENAME,
};
use crate::agent::config_tests::MemorySecretStore;
use crate::agent::host::{AgentHost, AgentSendInput};
use crate::mcp::outside_agents::AgentPlaces;
use crate::persistence::store::ProjectStore;
use crate::runtime::events::{EventBus, StudioEventKind};
use crate::runtime::registry::{register_core_commands, CommandRegistry};
use crate::runtime::writer::ProjectWriter;

pub(super) async fn setup_host(
    label: &str,
) -> (std::path::PathBuf, Arc<AgentHost>, ProjectWriter, EventBus) {
    setup_host_with(label, Arc::new(MemorySecretStore::new())).await
}

pub(super) async fn setup_host_with(
    label: &str,
    secrets: Arc<dyn SecretStore>,
) -> (std::path::PathBuf, Arc<AgentHost>, ProjectWriter, EventBus) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "cartridge-agent-host-{label}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");

    let store = ProjectStore::open_unchecked(&dir).expect("open store");
    let events = EventBus::default();
    let writer = ProjectWriter::spawn(store, events.clone()).expect("spawn writer");
    writer
        .create_project("proj-1", "Test ROM", b"base-rom-bytes!!")
        .await
        .expect("create project");
    let mut reg = CommandRegistry::new();
    register_core_commands(&mut reg).expect("register core");
    let cfg_store = AgentConfigStore::new(&dir, secrets);
    let host = Arc::new(
        AgentHost::new(
            cfg_store,
            Arc::new(reg),
            writer.clone(),
            events.clone(),
            Arc::new(RwLock::new(BTreeSet::new())),
        )
        .expect("agent host")
        .searching(AgentPlaces {
            bin_dirs: Vec::new(),
            claude_config: dir.join("no-claude"),
            codex_config: dir.join("no-codex"),
            agy_config: dir.join("no-agy"),
        }),
    );
    (dir, host, writer, events)
}

pub(super) async fn spawn_mock(router: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn streaming_tool_loop_dispatches_via_registry_emits_events_and_stages_without_committing() {
    let (dir, host, writer, events) = setup_host("tool-loop").await;
    let calls = Arc::new(AtomicUsize::new(0));
    let seen_tools = Arc::new(RwLock::new(Vec::<String>::new()));

    type ToolLoopState = (Arc<AtomicUsize>, Arc<RwLock<Vec<String>>>);
    let app = Router::new()
        .route(
            "/chat/completions",
            post(
                |State((calls, seen_tools)): State<ToolLoopState>, Json(body): Json<Value>| async move {
                    if let Some(arr) = body.get("tools").and_then(Value::as_array) {
                        let names = arr
                            .iter()
                            .filter_map(|t| t.pointer("/function/name").and_then(Value::as_str))
                            .map(str::to_owned)
                            .collect();
                        *seen_tools.write().expect("write tools") = names;
                    }
                    let round = calls.fetch_add(1, Ordering::SeqCst);
                    let sse = if round == 0 {
                        let args = json!({
                            "id": "prop-agent-1",
                            "project_id": "proj-1",
                            "request_id": "req-agent-1",
                            "expected_revision": 0,
                            "what_changes": "Something in the test game changes",
                            "patches": [{"name": "Test part", "offset": 0, "bytes": [0x42]}]
                        })
                        .to_string();
                        format!(
                            "data: {}\n\ndata: [DONE]\n\n",
                            json!({
                                "choices": [{
                                    "delta": {
                                        "tool_calls": [{
                                            "index": 0,
                                            "id": "call_1",
                                            "function": {"name": "changes_propose", "arguments": args}
                                        }]
                                    }
                                }]
                            })
                        )
                    } else {
                        format!(
                            "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
                            json!({"choices": [{"delta": {"content": "Staged "}}]}),
                            json!({"choices": [{"delta": {"content": "proposal."}}]}),
                        )
                    };
                    Response::builder()
                        .header("content-type", "text/event-stream")
                        .body(Body::from(sse))
                        .expect("resp")
                },
            ),
        )
        .with_state((calls, seen_tools.clone()));

    let base_url = spawn_mock(app).await;
    host.configure(AgentConfigureInput {
        provider: ProviderKind::OpenAiCompatible,
        model: "local-test".into(),
        base_url: Some(base_url),
        api_key: None,
    })
    .expect("configure");

    let mut rx = events.subscribe();
    let reply = host
        .send_message(AgentSendInput {
            project_id: "proj-1".into(),
            prompt: "Stage a 1-byte patch".into(),
        })
        .await
        .expect("send message");

    assert_eq!(reply.content, "Staged proposal.");
    assert_eq!(
        writer.get_project("proj-1").await.expect("proj").head_rev,
        0,
        "agent must never commit mutations without local approval"
    );

    let advertised = seen_tools.read().expect("read tools").clone();
    assert!(advertised.contains(&"changes_propose".to_owned()));
    assert!(!advertised.contains(&"changes_commit".to_owned()));
    assert!(!advertised.contains(&"changes_reject".to_owned()));
    assert!(!advertised.contains(&"checkpoint_rewind".to_owned()));

    let mut kinds = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        kinds.push(ev.kind);
    }
    assert!(kinds.contains(&StudioEventKind::AgentToolCall));
    assert!(kinds.contains(&StudioEventKind::ProposalCreated));
    assert!(kinds.contains(&StudioEventKind::AgentMessage));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn embedded_agent_commit_mutation_attempt_fails_closed_with_local_approval_required() {
    let (dir, host, writer, events) = setup_host("approval-block").await;
    let calls = Arc::new(AtomicUsize::new(0));

    let app = Router::new()
        .route(
            "/chat/completions",
            post(|State(calls): State<Arc<AtomicUsize>>| async move {
                let round = calls.fetch_add(1, Ordering::SeqCst);
                let sse = if round == 0 {
                    let args = json!({"project_id": "proj-1", "proposal_id": "prop-1"}).to_string();
                    format!(
                        "data: {}\n\ndata: [DONE]\n\n",
                        json!({
                            "choices": [{
                                "delta": {
                                    "tool_calls": [{
                                        "index": 0,
                                        "id": "call_commit",
                                        "function": {"name": "changes_commit", "arguments": args}
                                    }]
                                }
                            }]
                        })
                    )
                } else {
                    format!(
                        "data: {}\n\ndata: [DONE]\n\n",
                        json!({"choices": [{"delta": {"content": "Needs your approval."}}]}),
                    )
                };
                Response::builder()
                    .header("content-type", "text/event-stream")
                    .body(Body::from(sse))
                    .expect("resp")
            }),
        )
        .with_state(calls);

    let base_url = spawn_mock(app).await;
    host.configure(AgentConfigureInput {
        provider: ProviderKind::OpenAiCompatible,
        model: "local-test".into(),
        base_url: Some(base_url),
        api_key: None,
    })
    .expect("configure");

    let mut rx = events.subscribe();
    let reply = host
        .send_message(AgentSendInput {
            project_id: "proj-1".into(),
            prompt: "Commit directly".into(),
        })
        .await
        .expect("turn finishes with tool error");
    assert_eq!(reply.content, "Needs your approval.");
    assert_eq!(
        writer.get_project("proj-1").await.expect("proj").head_rev,
        0
    );

    let mut saw_approval_block = false;
    while let Ok(ev) = rx.try_recv() {
        if ev.kind == StudioEventKind::AgentToolCall
            && ev.payload.get("code").and_then(Value::as_str) == Some("LOCAL_APPROVAL_REQUIRED")
        {
            saw_approval_block = true;
        }
    }
    assert!(saw_approval_block, "must emit LOCAL_APPROVAL_REQUIRED");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn in_flight_turn_cancels_cleanly_via_cancellation_token() {
    let (dir, host, _writer, events) = setup_host("cancel").await;
    let app = Router::new().route(
        "/chat/completions",
        post(|| async {
            let stream = futures_util::stream::once(async {
                Ok::<_, std::io::Error>(format!(
                    "data: {}\n\n",
                    json!({"choices": [{"delta": {"content": "working..."}}]})
                ))
            })
            .chain(futures_util::stream::pending());
            Response::builder()
                .header("content-type", "text/event-stream")
                .body(Body::from_stream(stream))
                .expect("resp")
        }),
    );

    let base_url = spawn_mock(app).await;
    host.configure(AgentConfigureInput {
        provider: ProviderKind::OpenAiCompatible,
        model: "local-test".into(),
        base_url: Some(base_url),
        api_key: None,
    })
    .expect("configure");

    let mut rx = events.subscribe();
    let host_clone = Arc::clone(&host);
    let task = tokio::spawn(async move {
        host_clone
            .send_message(AgentSendInput {
                project_id: "proj-1".into(),
                prompt: "stream forever".into(),
            })
            .await
    });

    // Wait for first streamed delta before cancelling.
    tokio::time::timeout(Duration::from_secs(5), async {
        while rx.recv().await.expect("event").kind != StudioEventKind::AgentMessage {}
    })
    .await
    .expect("delta timeout");

    assert!(host.cancel_turn(), "active turn should be cancelled");
    let err = tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("cancel join timeout")
        .expect("task join")
        .expect_err("turn must return Cancelled");
    assert_eq!(err, AgentError::Cancelled);
    assert_eq!(err.code(), "TURN_CANCELLED");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn anthropic_gemini_streaming_and_secret_redaction_on_provider_error() {
    let (dir, host, _writer, events) = setup_host("providers").await;
    let secret = "sk-ant-top-secret-4242";

    let app = Router::new()
        .route(
            "/v1/models",
            get(|headers: HeaderMap| async move {
                if headers.get("x-api-key").and_then(|v| v.to_str().ok()) == Some("sk-ant-top-secret-4242") {
                    (StatusCode::OK, Json(json!({"data": []}))).into_response()
                } else {
                    (StatusCode::UNAUTHORIZED, "bad key: sk-ant-top-secret-4242").into_response()
                }
            }),
        )
        .route(
            "/v1/messages",
            post(|headers: HeaderMap| async move {
                if headers.get("x-api-key").and_then(|v| v.to_str().ok()) != Some("sk-ant-top-secret-4242") {
                    return (StatusCode::UNAUTHORIZED, "rejected sk-ant-top-secret-4242").into_response();
                }
                let sse = format!(
                    "data: {}\n\ndata: {}\n\n",
                    json!({"type": "content_block_delta", "delta": {"type": "text_delta", "text": "Hi from Anthropic"}}),
                    json!({"type": "message_stop"})
                );
                Response::builder()
                    .header("content-type", "text/event-stream")
                    .body(Body::from(sse))
                    .expect("resp")
            }),
        )
        .route(
            "/v1beta/models/gemini-2.5-pro:streamGenerateContent",
            post(|headers: HeaderMap| async move {
                let key = headers.get("x-goog-api-key").and_then(|v| v.to_str().ok()).unwrap_or("");
                if key == "bad-gemini-key" {
                    return (StatusCode::UNAUTHORIZED, format!("invalid key {key}")).into_response();
                }
                let sse = format!(
                    "data: {}\n\n",
                    json!({"candidates": [{"content": {"parts": [{"text": "Hi from Gemini"}]}}]})
                );
                Response::builder()
                    .header("content-type", "text/event-stream")
                    .body(Body::from(sse))
                    .expect("resp")
            }),
        );

    let base_url = spawn_mock(app).await;
    host.configure(AgentConfigureInput {
        provider: ProviderKind::Anthropic,
        model: "claude-sonnet-4-5".into(),
        base_url: Some(base_url.clone()),
        api_key: Some(secret.into()),
    })
    .expect("configure anthropic");
    let reply = host
        .send_message(AgentSendInput {
            project_id: "proj-1".into(),
            prompt: "hello".into(),
        })
        .await
        .expect("anthropic turn");
    assert_eq!(reply.content, "Hi from Anthropic");

    // Gemini happy path + redacted error path.
    host.configure(AgentConfigureInput {
        provider: ProviderKind::Gemini,
        model: "gemini-2.5-pro".into(),
        base_url: Some(base_url.clone()),
        api_key: Some("good-gemini-key".into()),
    })
    .expect("configure gemini");
    let g_reply = host
        .send_message(AgentSendInput {
            project_id: "proj-1".into(),
            prompt: "hello".into(),
        })
        .await
        .expect("gemini turn");
    assert_eq!(g_reply.content, "Hi from Gemini");

    let mut rx = events.subscribe();
    host.configure(AgentConfigureInput {
        provider: ProviderKind::Gemini,
        model: "gemini-2.5-pro".into(),
        base_url: Some(base_url),
        api_key: Some("bad-gemini-key".into()),
    })
    .expect("configure bad gemini");
    let err = host
        .send_message(AgentSendInput {
            project_id: "proj-1".into(),
            prompt: "hello".into(),
        })
        .await
        .expect_err("401 must fail");
    assert_eq!(err.code(), "PROVIDER_ERROR");
    assert!(!err.to_string().contains("bad-gemini-key"));

    let ev = std::iter::from_fn(|| rx.try_recv().ok())
        .find(|ev| ev.kind == StudioEventKind::AgentError)
        .expect("agent.error event");
    assert!(!ev.payload.to_string().contains("bad-gemini-key"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn testing_a_connection_never_changes_the_saved_settings() {
    let (dir, host, _writer, _events) = setup_host("test-connection").await;
    let app = Router::new().route(
        "/v1/models",
        get(|headers: HeaderMap| async move {
            if headers.get("x-api-key").is_some_and(|k| k == "good-key") {
                (StatusCode::OK, Json(json!({"data": []}))).into_response()
            } else {
                (StatusCode::UNAUTHORIZED, "rejected bad-key").into_response()
            }
        }),
    );
    let base_url = spawn_mock(app).await;
    let settings = |model: &str, key: Option<&str>| AgentConfigureInput {
        provider: ProviderKind::Anthropic,
        model: model.into(),
        base_url: Some(base_url.clone()),
        api_key: key.map(str::to_owned),
    };

    host.test_connection(settings("draft", Some("good-key")))
        .await
        .expect("a first setup can be tested before it is saved");
    assert!(!host.status().expect("status").configured);

    let saved = host
        .configure(settings("saved", Some("good-key")))
        .expect("configure");
    let err = host
        .test_connection(settings("draft", Some("bad-key")))
        .await
        .expect_err("wrong key");
    assert!(!err.to_string().contains("bad-key"));
    assert_eq!(host.status().expect("status"), saved);
    host.test_connection(settings("saved", None))
        .await
        .expect("a blank key tests the one already saved, which is unchanged");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn the_model_list_uses_the_key_saved_for_that_address_only() {
    let (dir, host, _writer, events) = setup_host("list-models").await;
    let app = Router::new().route(
        "/v1/models",
        get(|headers: HeaderMap| async move {
            assert!(headers.get("x-api-key").is_some_and(|k| k == "made-up-key"));
            Json(json!({"data": [{"id": "made-up-model"}]}))
        }),
    );
    let base_url = spawn_mock(app).await;
    let saved = host
        .configure(AgentConfigureInput {
            provider: ProviderKind::Anthropic,
            model: "my-own-model".into(),
            base_url: Some(base_url.clone()),
            api_key: Some("made-up-key".into()),
        })
        .expect("configure");
    let mut rx = events.subscribe();
    let ask = |base_url: &str| {
        host.list_models(AgentConfigureInput {
            provider: ProviderKind::Anthropic,
            model: String::new(),
            base_url: Some(base_url.into()),
            api_key: None,
        })
    };

    let models = ask(&base_url).await.expect("listed");
    assert_eq!(models.models[0].id, "made-up-model");
    // Another address has no saved key, so nothing is sent to it.
    let err = ask(&format!("{base_url}/other")).await.expect_err("no key");
    assert_eq!(err.code(), "INVALID_PARAMS");
    assert_eq!(host.status().expect("status"), saved);
    assert!(rx.try_recv().is_err(), "listing tells nobody");
    let _ = std::fs::remove_dir_all(&dir);
}

struct LockedKeychain;

impl SecretStore for LockedKeychain {
    fn get_secret(&self, _: &str) -> Result<Option<String>, AgentError> {
        Err(AgentError::Keychain(
            "Platform secure storage failure: -25308".into(),
        ))
    }
    fn set_secret(&self, _: &str, _: &str) -> Result<(), AgentError> {
        unreachable!("listing saves nothing")
    }
    fn delete_secret(&self, _: &str) -> Result<(), AgentError> {
        unreachable!("listing saves nothing")
    }
}

#[tokio::test]
async fn a_locked_keychain_is_said_in_plain_words() {
    let (dir, host, ..) = setup_host_with("list-locked", Arc::new(LockedKeychain)).await;
    let err = host
        .list_models(AgentConfigureInput {
            provider: ProviderKind::Anthropic,
            model: String::new(),
            base_url: None,
            api_key: None,
        })
        .await
        .expect_err("no key");
    assert_eq!(
        err.to_string(),
        "Couldn't read the saved key from the keychain. Unlock it, or type the key again."
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn includes_project_id_in_provider_context_and_blocks_control_tools_before_dispatch() {
    use crate::runtime::registry::{CommandMeta, RiskLevel};
    use std::sync::atomic::AtomicBool;

    let dir =
        std::env::temp_dir().join(format!("cartridge-agent-allowlist-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");

    let store = ProjectStore::open_unchecked(&dir).expect("open store");
    let events = EventBus::default();
    let writer = ProjectWriter::spawn(store, events.clone()).expect("spawn writer");
    writer
        .create_project("proj-selected-99", "Test ROM", b"base-rom-bytes!!")
        .await
        .expect("create project");

    let control_invoked = Arc::new(AtomicBool::new(false));
    let control_flag = Arc::clone(&control_invoked);
    let mut reg = CommandRegistry::new();
    register_core_commands(&mut reg).expect("register core");
    reg.register(
        CommandMeta {
            name: "emu_input".into(),
            description: "Press GBA buttons".into(),
            risk: RiskLevel::Control,
            required_capabilities: vec![],
            input_schema: json!({"type": "object", "additionalProperties": false, "required": [], "properties": {}}),
        },
        Arc::new(move |_p, _c| {
            control_flag.store(true, Ordering::SeqCst);
            Box::pin(async { Ok(json!({"pressed": true})) })
        }),
    )
    .expect("register control command");

    let cfg_store = AgentConfigStore::new(&dir, Arc::new(MemorySecretStore::new()));
    let host = Arc::new(
        AgentHost::new(
            cfg_store,
            Arc::new(reg),
            writer,
            events.clone(),
            Arc::new(RwLock::new(BTreeSet::new())),
        )
        .expect("host"),
    );

    type CaptureState = (Arc<AtomicUsize>, Arc<RwLock<Option<Value>>>);
    let calls = Arc::new(AtomicUsize::new(0));
    let first_body = Arc::new(RwLock::new(None::<Value>));
    let app = Router::new()
        .route(
            "/chat/completions",
            post(
                |State((calls, cap)): State<CaptureState>, Json(body): Json<Value>| async move {
                    let round = calls.fetch_add(1, Ordering::SeqCst);
                    let sse = if round == 0 {
                        *cap.write().expect("write cap") = Some(body);
                        format!(
                            "data: {}\n\ndata: [DONE]\n\n",
                            json!({"choices": [{"delta": {"tool_calls": [{
                                "index": 0, "id": "c_ctrl",
                                "function": {"name": "emu_input", "arguments": "{}"}
                            }]}}]})
                        )
                    } else {
                        format!(
                            "data: {}\n\ndata: [DONE]\n\n",
                            json!({"choices": [{"delta": {"content": "Control blocked."}}]})
                        )
                    };
                    Response::builder()
                        .header("content-type", "text/event-stream")
                        .body(Body::from(sse))
                        .expect("resp")
                },
            ),
        )
        .with_state((calls, first_body.clone()));

    let base_url = spawn_mock(app).await;
    host.configure(AgentConfigureInput {
        provider: ProviderKind::OpenAiCompatible,
        model: "local".into(),
        base_url: Some(base_url),
        api_key: None,
    })
    .expect("configure");

    let reply = host
        .send_message(AgentSendInput {
            project_id: "proj-selected-99".into(),
            prompt: "List checkpoints".into(),
        })
        .await
        .expect("turn completes");
    assert_eq!(reply.content, "Control blocked.");
    assert!(
        !control_invoked.load(Ordering::SeqCst),
        "RiskLevel::Control command must be blocked before CommandRegistry::dispatch"
    );
    let req_body = first_body
        .read()
        .expect("read cap")
        .clone()
        .expect("captured first request");
    assert!(
        req_body.to_string().contains("proj-selected-99"),
        "provider context must include selected project_id"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

use futures_util::StreamExt;

#[tokio::test]
async fn agy_is_never_the_chats_agent() {
    let (dir, host, ..) = setup_host("no-agy").await;
    let refused = Some(AgentError::NotLimited(CliKind::Agy));

    assert_eq!(host.choose_cli(CliKind::Agy, None, None).err(), refused);
    let no_helper = std::path::Path::new("missing");
    let looked = host.check_cli(CliKind::Agy, no_helper).await;
    assert_eq!(looked.err(), refused);
    assert!(!dir.join(AGENT_CONFIG_FILENAME).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn first_use_saves_its_pick_only_over_nothing() {
    let (dir, host, ..) = setup_host("first-use").await;
    let agy = Some(AgentError::NotLimited(CliKind::Agy));
    assert_eq!(host.choose_first_cli(CliKind::Agy).err(), agy);

    let first = host.choose_first_cli(CliKind::Codex).expect("first");
    assert_eq!((first.cli, first.model), (Some(CliKind::Codex), None));
    assert_eq!(first.effort, None);

    host.choose_cli(CliKind::ClaudeCode, Some("made-up-model".into()), None)
        .expect("chosen");
    let kept = host.choose_first_cli(CliKind::Codex).expect("kept");
    assert_eq!(kept.cli, Some(CliKind::ClaudeCode));
    assert_eq!(kept.model.as_deref(), Some("made-up-model"));

    host.configure(local_model()).expect("configured");
    let kept = host.choose_first_cli(CliKind::Codex).expect("kept");
    assert_eq!((kept.cli, kept.model.as_deref()), (None, Some("made-up")));

    // Settings that can't be read may hold the person's choice, so they are left alone.
    std::fs::write(dir.join(AGENT_CONFIG_FILENAME), "{").expect("write");
    let unread = host.choose_first_cli(CliKind::Codex).err();
    assert_eq!(unread, Some(AgentError::DamagedSettings));
    let left = std::fs::read_to_string(dir.join(AGENT_CONFIG_FILENAME)).expect("read");
    assert_eq!(left, "{");
    let _ = std::fs::remove_dir_all(&dir);
}

fn local_model() -> AgentConfigureInput {
    AgentConfigureInput {
        provider: ProviderKind::OpenAiCompatible,
        model: "made-up".into(),
        base_url: Some("http://127.0.0.1:1/v1".into()),
        api_key: None,
    }
}

#[tokio::test]
async fn first_use_never_overwrites_a_setup_saved_at_the_same_time() {
    let (dir, host, ..) = setup_host("first-use-race").await;
    type ByHand = fn(&AgentHost) -> Result<AgentStatus, AgentError>;
    let by_hand: [(ByHand, Option<CliKind>); 2] = [
        (|host| host.configure(local_model()), None),
        (
            |host| host.choose_cli(CliKind::ClaudeCode, None, None),
            Some(CliKind::ClaudeCode),
        ),
    ];
    for (save, kept) in by_hand {
        for _ in 0..200 {
            let _ = std::fs::remove_file(dir.join(AGENT_CONFIG_FILENAME));
            std::thread::scope(|scope| {
                scope.spawn(|| save(&host).expect("saved"));
                scope.spawn(|| host.choose_first_cli(CliKind::Codex).expect("first"));
            });
            assert_eq!(host.status().expect("status").cli, kept);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn an_agent_program_that_cannot_be_limited_never_answers() {
    let (dir, host, _writer, events) = setup_host("not-limited").await;
    for cli in [CliKind::ClaudeCode, CliKind::Codex, CliKind::Agy] {
        // agy can't be chosen, but an edited settings file can still name it.
        let saved = json!({ "cli": cli }).to_string();
        std::fs::write(dir.join(AGENT_CONFIG_FILENAME), saved).expect("write");
        let mut rx = events.subscribe();

        let sent = host.send_message(AgentSendInput {
            project_id: "proj-1".into(),
            prompt: "hello".into(),
        });

        let error = sent.await.expect_err("refused");
        assert_eq!(error, AgentError::NotLimited(cli));
        let shown = [rx.try_recv(), rx.try_recv()].map(|e| e.expect("event"));
        assert_eq!(shown[0].kind, StudioEventKind::AgentPrompt);
        assert_eq!(shown[1].kind, StudioEventKind::AgentError);
        assert_eq!(shown[1].payload["code"], "AGENT_NOT_LIMITED");
        assert_eq!(shown[1].payload["turn_id"], shown[0].payload["turn_id"]);
        host.new_chat("proj-1");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn choosing_another_agent_model_or_effort_starts_a_new_chat() {
    let (dir, host, _writer, events) = setup_host("choice").await;
    let choose = |model: Option<&str>, effort| {
        let status = host.choose_cli(CliKind::Codex, model.map(str::to_owned), effort);
        assert_eq!(status.expect("choose").effort, effort);
    };
    let begin_chat = || {
        host.send_message(AgentSendInput {
            project_id: "proj-1".into(),
            prompt: "hello".into(),
        })
    };
    choose(None, None);
    let _ = begin_chat().await;
    let mut rx = events.subscribe();

    choose(None, None);
    assert!(rx.try_recv().is_err(), "the same choice keeps the chat");
    choose(Some("made-up-model"), None);
    let cleared = rx.try_recv().expect("event");
    assert_eq!(cleared.kind, StudioEventKind::AgentChatCleared);

    let _ = begin_chat().await;
    let mut rx = events.subscribe();
    choose(Some("made-up-model"), Some(Effort::High));
    let cleared = rx.try_recv().expect("event");
    assert_eq!(cleared.kind, StudioEventKind::AgentChatCleared);
    let _ = std::fs::remove_dir_all(&dir);
}
