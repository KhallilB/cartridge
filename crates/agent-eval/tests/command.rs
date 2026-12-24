use std::process::Command;
use std::sync::{Arc, Mutex};

use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::Router;

#[tokio::test(flavor = "multi_thread")]
async fn a_hosted_key_is_never_sent_to_a_local_server() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    let app = Router::new().route(
        "/chat/completions",
        post(move |headers: HeaderMap| async move {
            log.lock().expect("log").push(headers);
            StatusCode::INTERNAL_SERVER_ERROR
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    tokio::spawn(async move { axum::serve(listener, app).await });

    let mut run = Command::new(env!("CARGO_BIN_EXE_agent-eval"));
    run.args(["--provider", "local", "--model", "m", "--task", "T01"])
        .args(["--tries", "1", "--base-url", &url])
        .env("CARTRIDGE_EVAL_ANTHROPIC_KEY", "hosted-secret")
        .env("CARTRIDGE_EVAL_OPENAI_KEY", "hosted-secret")
        .env("CARTRIDGE_EVAL_GEMINI_KEY", "hosted-secret");
    tokio::task::spawn_blocking(move || run.output().expect("run"))
        .await
        .expect("join");

    let requests = seen.lock().expect("log");
    assert_eq!(requests.len(), 1);
    assert!(!format!("{requests:?}").contains("hosted-secret"));
}
