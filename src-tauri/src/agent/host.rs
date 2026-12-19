use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::agent::config::{
    AgentConfig, AgentConfigStore, AgentConfigureInput, AgentError, AgentStatus, SecretString,
};
use crate::agent::providers::{self, ChatMessage};
use crate::runtime::events::{EventBus, StudioEventKind};
use crate::runtime::registry::{
    CallerKind, CommandContext, CommandRegistry, RiskLevel, RuntimeError,
};
use crate::runtime::writer::ProjectWriter;

const MAX_TOOL_ROUNDS: usize = 8;
static TURN_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentSendInput {
    pub project_id: String,
    pub prompt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTurnReply {
    pub turn_id: String,
    pub content: String,
    pub tool_calls: usize,
}

pub struct AgentHost {
    config: AgentConfigStore,
    registry: Arc<CommandRegistry>,
    writer: ProjectWriter,
    events: EventBus,
    capabilities: Arc<RwLock<BTreeSet<String>>>,
    client: Client,
    active_turn: Mutex<Option<(u64, CancellationToken)>>,
}

impl AgentHost {
    pub fn new(
        config: AgentConfigStore,
        registry: Arc<CommandRegistry>,
        writer: ProjectWriter,
        events: EventBus,
        capabilities: Arc<RwLock<BTreeSet<String>>>,
    ) -> Result<Self, AgentError> {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| AgentError::Internal(e.to_string()))?;
        Ok(Self {
            config,
            registry,
            writer,
            events,
            capabilities,
            client,
            active_turn: Mutex::new(None),
        })
    }

    pub fn configure(&self, input: AgentConfigureInput) -> Result<AgentStatus, AgentError> {
        self.config.configure(input)
    }

    pub fn status(&self) -> Result<AgentStatus, AgentError> {
        self.config.status()
    }

    pub async fn test_connection(&self) -> Result<Value, AgentError> {
        let (cfg, secret) = self.config.load_active()?;
        providers::test_connection(&self.client, &cfg, secret.as_ref()).await?;
        Ok(json!({ "ok": true, "provider": cfg.provider, "model": cfg.model }))
    }

    pub fn cancel_turn(&self) -> bool {
        let mut g = self.active_turn.lock().unwrap_or_else(|e| e.into_inner());
        g.take().is_some_and(|(_, token)| {
            token.cancel();
            true
        })
    }

    pub async fn send_message(&self, input: AgentSendInput) -> Result<AgentTurnReply, AgentError> {
        let (project_id, prompt) = (
            input.project_id.trim().to_owned(),
            input.prompt.trim().to_owned(),
        );
        if project_id.is_empty() || prompt.is_empty() {
            return Err(AgentError::InvalidParams(
                "project_id and prompt must be non-empty".into(),
            ));
        }
        let (cfg, secret) = self.config.load_active()?;
        let turn_num = TURN_SEQ.fetch_add(1, Ordering::Relaxed);
        let turn_id = format!("turn-{turn_num}");
        let cancel = CancellationToken::new();
        if let Some((_, prev)) = self
            .active_turn
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace((turn_num, cancel.clone()))
        {
            prev.cancel();
        }
        let _guard = ActiveTurnGuard {
            slot: &self.active_turn,
            turn_num,
        };
        let res = self
            .run_loop(
                &project_id,
                &turn_id,
                prompt,
                &cfg,
                secret.as_ref(),
                &cancel,
            )
            .await;
        if let Err(ref e) = res {
            self.emit(
                &project_id,
                StudioEventKind::AgentError,
                json!({ "turn_id": turn_id, "code": e.code(), "message": e.to_string() }),
            );
        }
        res
    }

    fn emit(&self, project_id: &str, kind: StudioEventKind, payload: Value) {
        self.events.publish(project_id, kind, payload);
    }

    async fn run_loop(
        &self,
        project_id: &str,
        turn_id: &str,
        prompt: String,
        cfg: &AgentConfig,
        secret: Option<&SecretString>,
        cancel: &CancellationToken,
    ) -> Result<AgentTurnReply, AgentError> {
        let caps = self
            .capabilities
            .read()
            .map(|g| g.clone())
            .map_err(|_| AgentError::Internal("capabilities lock poisoned".into()))?;
        let all_cmds = self.registry.list_commands(&caps);
        let tools: Vec<_> = all_cmds
            .iter()
            .filter(|m| matches!(m.risk, RiskLevel::ReadOnly | RiskLevel::StageProposal))
            .cloned()
            .collect();
        let allowed_tools: BTreeSet<&str> = tools.iter().map(|m| m.name.as_str()).collect();
        let commit_tools: BTreeSet<&str> = all_cmds
            .iter()
            .filter(|m| m.risk == RiskLevel::CommitMutation)
            .map(|m| m.name.as_str())
            .collect();
        let ctx = CommandContext {
            caller: CallerKind::EmbeddedAgent {
                provider: cfg.provider.as_str().into(),
            },
            active_capabilities: caps,
            writer: self.writer.clone(),
            events: self.events.clone(),
        };
        let mut messages = vec![ChatMessage::User(format!(
            "Active Cartridge project_id: {project_id}\n\n{prompt}"
        ))];
        let mut tool_calls = 0usize;

        for _ in 0..MAX_TOOL_ROUNDS {
            let (text, calls) =
                providers::stream_turn(&self.client, cfg, secret, &messages, &tools, cancel, |d| {
                    self.emit(
                        project_id,
                        StudioEventKind::AgentMessage,
                        json!({ "turn_id": turn_id, "delta": d, "done": false }),
                    )
                })
                .await?;

            if calls.is_empty() {
                self.emit(
                    project_id,
                    StudioEventKind::AgentMessage,
                    json!({ "turn_id": turn_id, "content": text, "done": true }),
                );
                return Ok(AgentTurnReply {
                    turn_id: turn_id.into(),
                    content: text,
                    tool_calls,
                });
            }

            messages.push(ChatMessage::Assistant {
                text,
                tool_calls: calls.clone(),
            });
            for call in calls {
                if cancel.is_cancelled() {
                    return Err(AgentError::Cancelled);
                }
                tool_calls += 1;
                self.emit(project_id, StudioEventKind::AgentToolCall, json!({ "turn_id": turn_id, "call_id": call.id, "tool": call.name, "status": "started" }));
                let res = if !allowed_tools.contains(call.name.as_str()) {
                    if commit_tools.contains(call.name.as_str()) {
                        Err(RuntimeError::LocalApprovalRequired {
                            command: call.name.clone(),
                        })
                    } else {
                        Err(RuntimeError::CapabilityDenied {
                            command: call.name.clone(),
                            missing: "embedded_agent_allowlist".into(),
                        })
                    }
                } else {
                    tokio::select! {
                        _ = cancel.cancelled() => return Err(AgentError::Cancelled),
                        r = self.registry.dispatch(&call.name, call.arguments, &ctx) => r,
                    }
                };
                let (ev, content, is_error) = match res {
                    Ok(v) => (
                        json!({ "turn_id": turn_id, "call_id": call.id, "tool": call.name, "status": "completed", "result": v }),
                        v.to_string(),
                        false,
                    ),
                    Err(e) => {
                        let p = e.to_payload();
                        (
                            json!({ "turn_id": turn_id, "call_id": call.id, "tool": call.name, "status": "error", "code": p.code, "message": p.message }),
                            json!({ "error": p }).to_string(),
                            true,
                        )
                    }
                };
                self.emit(project_id, StudioEventKind::AgentToolCall, ev);
                messages.push(ChatMessage::ToolResult {
                    call_id: call.id,
                    name: call.name,
                    content,
                    is_error,
                });
            }
        }
        Err(AgentError::Provider(
            "exceeded maximum tool call rounds".into(),
        ))
    }
}

struct ActiveTurnGuard<'a> {
    slot: &'a Mutex<Option<(u64, CancellationToken)>>,
    turn_num: u64,
}

impl Drop for ActiveTurnGuard<'_> {
    fn drop(&mut self) {
        let mut g = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_ref().is_some_and(|(id, _)| *id == self.turn_num) {
            *g = None;
        }
    }
}
