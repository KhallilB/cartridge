use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use tokio::sync::broadcast;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StudioEventKind {
    AgentFocus,
    AgentPrompt,
    AgentMessage,
    AgentToolCall,
    AgentError,
    AgentChatCleared,
    ProposalCreated,
    ProposalRejected,
    RevisionCommitted,
    ProjectOpened,
    ProjectRenamed,
    ProjectDeleted,
    CheckpointPinned,
    EmuInput,
    EmuTakeover,
    UiNavigate,
    Custom(String),
}

impl StudioEventKind {
    pub fn as_str(&self) -> &str {
        match self {
            Self::AgentFocus => "agent.focus",
            Self::AgentPrompt => "agent.prompt",
            Self::AgentMessage => "agent.message",
            Self::AgentToolCall => "agent.tool_call",
            Self::AgentError => "agent.error",
            Self::AgentChatCleared => "agent.chat_cleared",
            Self::ProposalCreated => "proposal.created",
            Self::ProposalRejected => "proposal.rejected",
            Self::RevisionCommitted => "revision.committed",
            Self::ProjectOpened => "project.opened",
            Self::ProjectRenamed => "project.renamed",
            Self::ProjectDeleted => "project.deleted",
            Self::CheckpointPinned => "checkpoint.pinned",
            Self::EmuInput => "emu.input",
            Self::EmuTakeover => "emu.takeover",
            Self::UiNavigate => "ui.navigate",
            Self::Custom(s) => s.as_str(),
        }
    }
}

impl Serialize for StudioEventKind {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for StudioEventKind {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Ok(match s.as_str() {
            "agent.focus" => Self::AgentFocus,
            "agent.prompt" => Self::AgentPrompt,
            "agent.message" => Self::AgentMessage,
            "agent.tool_call" => Self::AgentToolCall,
            "agent.error" => Self::AgentError,
            "agent.chat_cleared" => Self::AgentChatCleared,
            "proposal.created" => Self::ProposalCreated,
            "proposal.rejected" => Self::ProposalRejected,
            "revision.committed" => Self::RevisionCommitted,
            "project.opened" => Self::ProjectOpened,
            "project.renamed" => Self::ProjectRenamed,
            "project.deleted" => Self::ProjectDeleted,
            "checkpoint.pinned" => Self::CheckpointPinned,
            "emu.input" => Self::EmuInput,
            "emu.takeover" => Self::EmuTakeover,
            "ui.navigate" => Self::UiNavigate,
            _ => Self::Custom(s),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudioEvent {
    pub seq: u64,
    pub project_id: String,
    pub kind: StudioEventKind,
    pub payload: Value,
    pub timestamp_ms: u64,
}

struct BusState {
    next_seq: u64,
    tx: broadcast::Sender<StudioEvent>,
}

/// Ordered broadcast bus; sequence allocation and delivery share one lock.
#[derive(Clone)]
pub struct EventBus {
    state: Arc<Mutex<BusState>>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new(256)
    }
}

impl EventBus {
    pub fn new(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity.max(1));
        Self {
            state: Arc::new(Mutex::new(BusState { next_seq: 0, tx })),
        }
    }

    pub fn publish(
        &self,
        project_id: impl Into<String>,
        kind: StudioEventKind,
        payload: Value,
    ) -> StudioEvent {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.next_seq = guard.next_seq.saturating_add(1);
        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| u64::try_from(d.as_millis()).ok())
            .unwrap_or(0);
        let ev = StudioEvent {
            seq: guard.next_seq,
            project_id: project_id.into(),
            kind,
            payload,
            timestamp_ms,
        };
        let _ = guard.tx.send(ev.clone());
        ev
    }

    pub fn subscribe(&self) -> broadcast::Receiver<StudioEvent> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tx
            .subscribe()
    }
}
