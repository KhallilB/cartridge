use std::collections::BTreeSet;
use std::sync::{Arc, RwLock};

use serde_json::Value;
use tauri::{AppHandle, Emitter, State};
use tokio::sync::broadcast::error::RecvError;

use crate::agent::config::{AgentConfigureInput, AgentStatus};
use crate::agent::host::{AgentHost, AgentSendInput, AgentTurnReply};
use crate::runtime::events::EventBus;
use crate::runtime::registry::{
    CallerKind, CommandContext, CommandMeta, CommandRegistry, ErrorPayload, RuntimeError,
};
use crate::runtime::writer::ProjectWriter;

pub const STUDIO_EVENT_CHANNEL: &str = "studio-event";

/// Tauri-managed delivery state bridging WebView IPC to the core runtime.
pub struct RuntimeState {
    registry: Arc<CommandRegistry>,
    writer: ProjectWriter,
    events: EventBus,
    capabilities: Arc<RwLock<BTreeSet<String>>>,
}

impl RuntimeState {
    pub fn new(registry: Arc<CommandRegistry>, writer: ProjectWriter, events: EventBus) -> Self {
        Self {
            registry,
            writer,
            events,
            capabilities: Arc::new(RwLock::new(BTreeSet::new())),
        }
    }

    pub fn capabilities_handle(&self) -> Arc<RwLock<BTreeSet<String>>> {
        Arc::clone(&self.capabilities)
    }

    pub fn capabilities(&self) -> Result<BTreeSet<String>, RuntimeError> {
        self.capabilities
            .read()
            .map(|g| g.clone())
            .map_err(|_| RuntimeError::Internal("lock poisoned".into()))
    }

    pub fn set_capabilities(&self, caps: BTreeSet<String>) -> Result<(), RuntimeError> {
        *self
            .capabilities
            .write()
            .map_err(|_| RuntimeError::Internal("lock poisoned".into()))? = caps;
        Ok(())
    }

    pub fn registry(&self) -> &Arc<CommandRegistry> {
        &self.registry
    }
    pub fn writer(&self) -> &ProjectWriter {
        &self.writer
    }
    pub fn events(&self) -> &EventBus {
        &self.events
    }
}

#[tauri::command]
pub fn command_list(state: State<'_, RuntimeState>) -> Result<Vec<CommandMeta>, ErrorPayload> {
    let caps = state.capabilities().map_err(|e| e.to_payload())?;
    Ok(state.registry.list_commands(&caps))
}

#[tauri::command]
pub async fn command_invoke(
    name: String,
    params: Value,
    state: State<'_, RuntimeState>,
) -> Result<Value, ErrorPayload> {
    let active_capabilities = state.capabilities().map_err(|e| e.to_payload())?;
    let ctx = CommandContext {
        caller: CallerKind::Ui,
        active_capabilities,
        writer: state.writer.clone(),
        events: state.events.clone(),
    };
    state
        .registry
        .dispatch(&name, params, &ctx)
        .await
        .map_err(|e| e.to_payload())
}

#[tauri::command]
pub fn agent_configure(
    input: AgentConfigureInput,
    agent: State<'_, Arc<AgentHost>>,
) -> Result<AgentStatus, ErrorPayload> {
    agent.configure(input).map_err(|e| e.to_payload())
}

#[tauri::command]
pub fn agent_status(agent: State<'_, Arc<AgentHost>>) -> Result<AgentStatus, ErrorPayload> {
    agent.status().map_err(|e| e.to_payload())
}

#[tauri::command]
pub async fn agent_test_connection(
    input: AgentConfigureInput,
    agent: State<'_, Arc<AgentHost>>,
) -> Result<Value, ErrorPayload> {
    agent
        .test_connection(input)
        .await
        .map_err(|e| e.to_payload())
}

#[tauri::command]
pub async fn agent_send_message(
    input: AgentSendInput,
    agent: State<'_, Arc<AgentHost>>,
) -> Result<AgentTurnReply, ErrorPayload> {
    agent.send_message(input).await.map_err(|e| e.to_payload())
}

#[tauri::command]
pub fn agent_cancel_turn(agent: State<'_, Arc<AgentHost>>) -> bool {
    agent.cancel_turn()
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LocalModelOption {
    pub runtime: String,
    pub base_url: String,
    pub model: String,
}

async fn discover_local_at(
    ollama_tags_url: &str,
    ollama_base_url: &str,
    lm_studio_models_url: &str,
    lm_studio_base_url: &str,
    timeout: std::time::Duration,
) -> Vec<LocalModelOption> {
    let Ok(client) = reqwest::Client::builder().timeout(timeout).build() else {
        return Vec::new();
    };
    let mut found = Vec::new();

    if let Ok(resp) = client.get(ollama_tags_url).send().await {
        if resp.status().is_success() {
            if let Ok(body) = resp.json::<Value>().await {
                if let Some(models) = body.get("models").and_then(|v| v.as_array()) {
                    for item in models {
                        if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
                            found.push(LocalModelOption {
                                runtime: "Ollama".into(),
                                base_url: ollama_base_url.into(),
                                model: name.into(),
                            });
                        }
                    }
                }
            }
        }
    }

    if let Ok(resp) = client.get(lm_studio_models_url).send().await {
        if resp.status().is_success() {
            if let Ok(body) = resp.json::<Value>().await {
                if let Some(data) = body.get("data").and_then(|v| v.as_array()) {
                    for item in data {
                        if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                            found.push(LocalModelOption {
                                runtime: "LM Studio".into(),
                                base_url: lm_studio_base_url.into(),
                                model: id.into(),
                            });
                        }
                    }
                }
            }
        }
    }

    found
}

#[tauri::command]
pub async fn agent_discover_local() -> Vec<LocalModelOption> {
    discover_local_at(
        "http://127.0.0.1:11434/api/tags",
        "http://127.0.0.1:11434/v1",
        "http://127.0.0.1:1234/v1/models",
        "http://127.0.0.1:1234/v1",
        std::time::Duration::from_millis(800),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_mock_http(
        status_line: &'static str,
        body: &'static str,
        delay_ms: u64,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut req = [0u8; 512];
                let _ = socket.read(&mut req).await;
                if delay_ms > 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                }
                let resp = format!(
                    "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn discovers_ollama_and_lm_studio_models() {
        let ollama =
            spawn_mock_http("200 OK", r#"{"models":[{"name":"qwen2.5-coder:14b"}]}"#, 0).await;
        let lm = spawn_mock_http("200 OK", r#"{"data":[{"id":"llama-3.2-3b-instruct"}]}"#, 0).await;

        let found = discover_local_at(
            &format!("{ollama}/api/tags"),
            &format!("{ollama}/v1"),
            &format!("{lm}/v1/models"),
            &format!("{lm}/v1"),
            std::time::Duration::from_millis(800),
        )
        .await;

        assert_eq!(
            found,
            vec![
                LocalModelOption {
                    runtime: "Ollama".into(),
                    base_url: format!("{ollama}/v1"),
                    model: "qwen2.5-coder:14b".into(),
                },
                LocalModelOption {
                    runtime: "LM Studio".into(),
                    base_url: format!("{lm}/v1"),
                    model: "llama-3.2-3b-instruct".into(),
                },
            ]
        );
    }

    #[tokio::test]
    async fn ignores_malformed_error_and_timed_out_servers() {
        let malformed = spawn_mock_http("200 OK", "{not json", 0).await;
        let slow = spawn_mock_http("200 OK", r#"{"data":[{"id":"slow"}]}"#, 400).await;

        let found = discover_local_at(
            &format!("{malformed}/api/tags"),
            &format!("{malformed}/v1"),
            &format!("{slow}/v1/models"),
            &format!("{slow}/v1"),
            std::time::Duration::from_millis(120),
        )
        .await;

        assert!(found.is_empty());
    }
}

#[tauri::command]
pub fn agent_new_chat(project_id: String, agent: State<'_, Arc<AgentHost>>) {
    agent.new_chat(&project_id)
}

pub fn attach_event_bridge(app: AppHandle, bus: &EventBus) {
    let mut rx = bus.subscribe();
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(event) => {
                    let _ = app.emit(STUDIO_EVENT_CHANNEL, &event);
                }
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            }
        }
    });
}
