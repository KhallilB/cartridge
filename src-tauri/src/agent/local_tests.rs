use std::time::{Duration, Instant};

use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::net::TcpListener;

use crate::agent::local::{find_models, local_client, LocalModel};

async fn serve(router: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    format!("http://{addr}/v1")
}

async fn serve_models(body: Value) -> String {
    serve(Router::new().route("/v1/models", get(move || async move { Json(body) }))).await
}

#[tokio::test]
async fn lists_models_from_each_server_that_answers() {
    let first = serve_models(json!({ "data": [{ "id": "qwen3:8b" }, { "id": "llama3.2" }] })).await;
    let second = serve_models(json!({ "data": [{ "id": "gemma-3" }, { "name": "no id" }] })).await;
    let not_a_model_server = serve_models(json!({ "hello": "world" })).await;

    let found = find_models(
        &local_client().expect("client"),
        &[
            ("Ollama", &first),
            ("Off", "http://127.0.0.1:1/v1"),
            ("Other", &not_a_model_server),
            ("LM Studio", &second),
        ],
    )
    .await;

    let model = |server: &str, base_url: &str, model: &str| LocalModel {
        server: server.into(),
        base_url: base_url.into(),
        model: model.into(),
    };
    assert_eq!(
        found,
        vec![
            model("Ollama", &first, "qwen3:8b"),
            model("Ollama", &first, "llama3.2"),
            model("LM Studio", &second, "gemma-3"),
        ]
    );
}

#[tokio::test]
async fn a_stalled_or_oversized_server_cannot_hold_up_the_others() {
    let stalled = serve(Router::new().route(
        "/v1/models",
        get(|| async {
            tokio::time::sleep(Duration::from_secs(30)).await;
            Json(json!({ "data": [{ "id": "late" }] }))
        }),
    ))
    .await;
    let huge = serve_models(json!({ "data": [{ "id": "x".repeat(2 * 1024 * 1024) }] })).await;
    let good = serve_models(json!({ "data": [{ "id": "ready" }] })).await;

    let started = Instant::now();
    let found = find_models(
        &local_client().expect("client"),
        &[("Stalled", &stalled), ("Huge", &huge), ("Good", &good)],
    )
    .await;

    assert_eq!(found.len(), 1);
    assert_eq!(found[0].model, "ready");
    assert!(started.elapsed() < Duration::from_secs(5));
}
