use std::time::Duration;

use futures_util::future::join_all;
use futures_util::StreamExt;
use reqwest::redirect::Policy;
use reqwest::{Client, Response};
use serde::{Deserialize, Serialize};

/// Model servers that listen on a fixed port on this computer.
pub const LOCAL_SERVERS: [(&str, &str); 2] = [
    ("Ollama", "http://127.0.0.1:11434/v1"),
    ("LM Studio", "http://127.0.0.1:1234/v1"),
];

const SEARCH_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_REPLY_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalModel {
    pub server: String,
    pub base_url: String,
    pub model: String,
}

#[derive(Deserialize)]
struct ModelList {
    data: Vec<ModelEntry>,
}

#[derive(Deserialize)]
struct ModelEntry {
    #[serde(default)]
    id: String,
}

/// Stays on this computer: a system proxy or a redirect could send the request elsewhere.
pub fn local_client() -> reqwest::Result<Client> {
    Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .timeout(SEARCH_TIMEOUT)
        .build()
}

/// Asks every server at once. One that is off, slow or not a model server adds nothing.
pub async fn find_models(client: &Client, servers: &[(&str, &str)]) -> Vec<LocalModel> {
    let searches = servers.iter().map(|&(server, base_url)| async move {
        let ids = list_models(client, base_url).await.unwrap_or_default();
        ids.into_iter().map(move |model| LocalModel {
            server: server.into(),
            base_url: base_url.into(),
            model,
        })
    });
    join_all(searches).await.into_iter().flatten().collect()
}

/// `None` if the reply holds more than `max` bytes; reading stops there.
pub(super) async fn body_within(reply: Response, max: usize) -> reqwest::Result<Option<Vec<u8>>> {
    let mut chunks = reply.bytes_stream();
    let mut body = Vec::new();
    while let Some(chunk) = chunks.next().await {
        body.extend_from_slice(&chunk?);
        if body.len() > max {
            return Ok(None);
        }
    }
    Ok(Some(body))
}

async fn list_models(client: &Client, base_url: &str) -> Option<Vec<String>> {
    let reply = client.get(format!("{base_url}/models")).send().await.ok()?;
    let reply = reply.error_for_status().ok()?;
    let body = body_within(reply, MAX_REPLY_BYTES).await.ok()??;
    let list: ModelList = serde_json::from_slice(&body).ok()?;
    let ids = list.data.into_iter().map(|entry| entry.id);
    Some(ids.filter(|id| !id.trim().is_empty()).collect())
}
