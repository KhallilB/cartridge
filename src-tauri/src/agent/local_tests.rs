use std::time::Duration;

use axum::routing::get;
use axum::{Json, Router};
use reqwest::Client;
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

/// Waits as long as it takes, so a busy computer cannot fail a server that answers.
fn patient_client() -> Client {
    Client::builder().no_proxy().build().expect("client")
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
        &patient_client(),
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
async fn an_oversized_reply_does_not_hide_the_other_servers() {
    let huge = serve_models(json!({ "data": [{ "id": "x".repeat(2 * 1024 * 1024) }] })).await;
    let good = serve_models(json!({ "data": [{ "id": "ready" }] })).await;

    let found = find_models(&patient_client(), &[("Huge", &huge), ("Good", &good)]).await;

    assert_eq!(found.len(), 1);
    assert_eq!(found[0].model, "ready");
}

#[tokio::test]
async fn the_search_gives_up_on_a_server_that_never_answers() {
    let stalled = serve(Router::new().route("/v1/models", get(std::future::pending::<()>))).await;
    let client = local_client().expect("client");
    let servers = [("Stalled", stalled.as_str())];

    let search = find_models(&client, &servers);
    let found = tokio::time::timeout(Duration::from_secs(60), search).await;
    assert_eq!(found.expect("the search must end by itself"), vec![]);
}
