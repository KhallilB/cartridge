use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, RwLock};

use serde_json::Value;
use tauri::{AppHandle, Emitter, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::oneshot;

use crate::agent::cli::{choosable, CliAgent, CliKind, Effort};
use crate::agent::config::{AgentConfigureInput, AgentStatus};
use crate::agent::host::{AgentHost, AgentSendInput, AgentTurnReply};
use crate::agent::local::{find_models, local_client, LocalModel, LOCAL_SERVERS};
use crate::agent::providers::ModelList;
use crate::agent::usage::PlanUsage;
use crate::mcp::connection::current_connection;
use crate::mcp::McpServerHandle;
use crate::runtime::events::EventBus;
use crate::runtime::registry::{
    CallerKind, CommandContext, CommandMeta, CommandRegistry, ErrorPayload, RuntimeError,
};
use crate::runtime::source_workspace::SourceWorkspaceRegistry;
use crate::runtime::writer::ProjectWriter;

pub const STUDIO_EVENT_CHANNEL: &str = "studio-event";

/// Tauri-managed delivery state bridging WebView IPC to the core runtime.
pub struct RuntimeState {
    registry: Arc<CommandRegistry>,
    writer: ProjectWriter,
    events: EventBus,
    capabilities: Arc<RwLock<BTreeSet<String>>>,
    source_workspaces: Arc<SourceWorkspaceRegistry>,
}

impl RuntimeState {
    pub fn new(registry: Arc<CommandRegistry>, writer: ProjectWriter, events: EventBus) -> Self {
        Self {
            registry,
            writer,
            events,
            capabilities: Arc::new(RwLock::new(BTreeSet::new())),
            source_workspaces: Arc::new(SourceWorkspaceRegistry::new()),
        }
    }

    pub fn with_source_workspaces(
        mut self,
        source_workspaces: Arc<SourceWorkspaceRegistry>,
    ) -> Self {
        self.source_workspaces = source_workspaces;
        self
    }

    pub fn source_workspaces(&self) -> &Arc<SourceWorkspaceRegistry> {
        &self.source_workspaces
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
pub async fn agent_cli_check(
    kind: CliKind,
    agent: State<'_, Arc<AgentHost>>,
    server: State<'_, McpServerHandle>,
) -> Result<CliAgent, ErrorPayload> {
    // With no helper beside the app, each installed agent says that it is missing.
    let helper = current_connection(&server).shim_path.unwrap_or_default();
    let looked = agent.check_cli(kind, Path::new(&helper)).await;
    looked.map_err(|e| e.to_payload())
}

/// Read when asked and kept nowhere.
#[tauri::command]
pub async fn agent_plan_usage(
    kind: CliKind,
    agent: State<'_, Arc<AgentHost>>,
    server: State<'_, McpServerHandle>,
) -> Result<PlanUsage, ErrorPayload> {
    let helper = current_connection(&server).shim_path.unwrap_or_default();
    Ok(agent.plan_usage(kind, Path::new(&helper)).await)
}

#[tauri::command]
pub fn agent_choose_cli(
    kind: CliKind,
    model: Option<String>,
    effort: Option<Effort>,
    agent: State<'_, Arc<AgentHost>>,
) -> Result<AgentStatus, ErrorPayload> {
    agent
        .choose_cli(kind, model, effort)
        .map_err(|e| e.to_payload())
}

/// First use's pick: it never replaces what is saved, and takes the agent's default model.
#[tauri::command]
pub fn agent_choose_first_cli(
    kind: CliKind,
    agent: State<'_, Arc<AgentHost>>,
) -> Result<AgentStatus, ErrorPayload> {
    agent.choose_first_cli(kind).map_err(|e| e.to_payload())
}

/// The desktop asks for the file, so the window never names something for Cartridge to run.
#[tauri::command]
pub async fn agent_pick_program(
    kind: CliKind,
    window: WebviewWindow,
    agent: State<'_, Arc<AgentHost>>,
    server: State<'_, McpServerHandle>,
) -> Result<Option<CliAgent>, ErrorPayload> {
    let kind = choosable(kind).map_err(|e| e.to_payload())?;
    let (send, picked) = oneshot::channel();
    let title = format!("Choose the {} program", kind.name());
    let dialog = window.dialog().file().set_title(title).set_parent(&window);
    dialog.pick_file(move |file| drop(send.send(file)));
    let file = picked.await.ok().flatten().and_then(|f| f.into_path().ok());
    let helper = current_connection(&server).shim_path.unwrap_or_default();
    let looked = agent.program_picked(kind, file.as_deref(), Path::new(&helper));
    looked.await.map_err(|e| e.to_payload())
}

#[tauri::command]
pub async fn agent_find_local_models() -> Result<Vec<LocalModel>, ErrorPayload> {
    let client = local_client().map_err(|e| ErrorPayload {
        code: "INTERNAL".into(),
        message: e.to_string(),
    })?;
    Ok(find_models(&client, &LOCAL_SERVERS).await)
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
pub async fn agent_list_models(
    input: AgentConfigureInput,
    agent: State<'_, Arc<AgentHost>>,
) -> Result<ModelList, ErrorPayload> {
    agent.list_models(input).await.map_err(|e| e.to_payload())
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
