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

#[derive(Debug, Clone, serde::Serialize)]
pub struct LocalModelOption {
    pub runtime: String,
    pub base_url: String,
    pub model: String,
}

#[tauri::command]
pub async fn agent_discover_local() -> Vec<LocalModelOption> {
    let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_millis(800))
        .build()
    else {
        return Vec::new();
    };
    let mut found = Vec::new();

    if let Ok(resp) = client.get("http://127.0.0.1:11434/api/tags").send().await {
        if let Ok(body) = resp.json::<Value>().await {
            if let Some(models) = body.get("models").and_then(|v| v.as_array()) {
                for item in models {
                    if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
                        found.push(LocalModelOption {
                            runtime: "Ollama".into(),
                            base_url: "http://127.0.0.1:11434/v1".into(),
                            model: name.into(),
                        });
                    }
                }
            }
        }
    }

    if let Ok(resp) = client.get("http://127.0.0.1:1234/v1/models").send().await {
        if let Ok(body) = resp.json::<Value>().await {
            if let Some(data) = body.get("data").and_then(|v| v.as_array()) {
                for item in data {
                    if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                        found.push(LocalModelOption {
                            runtime: "LM Studio".into(),
                            base_url: "http://127.0.0.1:1234/v1".into(),
                            model: id.into(),
                        });
                    }
                }
            }
        }
    }

    found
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
