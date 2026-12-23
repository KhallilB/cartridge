use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::emulator::service::ServiceError;
use crate::persistence::store::{
    PersistenceError as Pe, DEFAULT_CHECKPOINT_LIST_LIMIT, MAX_CHECKPOINT_LABEL_LEN,
    MAX_CHECKPOINT_LIST_LIMIT,
};
use crate::runtime::events::{EventBus, StudioEventKind};
use crate::runtime::writer::{ProjectWriter, ProposalDraft, ProposalPayload};
use crate::sdk::BytePatch;

pub type CommandFuture = Pin<Box<dyn Future<Output = Result<Value, RuntimeError>> + Send>>;
pub type CommandHandler = Arc<dyn Fn(Value, CommandContext) -> CommandFuture + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    ReadOnly,
    StageProposal,
    CommitMutation,
    Control,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CallerKind {
    Ui,
    McpAgent { client_id: String },
    EmbeddedAgent { provider: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandMeta {
    pub name: String,
    pub description: String,
    pub risk: RiskLevel,
    pub required_capabilities: Vec<String>,
    pub input_schema: Value,
}

#[derive(Clone)]
pub struct CommandContext {
    pub caller: CallerKind,
    pub active_capabilities: BTreeSet<String>,
    pub writer: ProjectWriter,
    pub events: EventBus,
}

/// Tells a blocking job to stop once its caller is gone; dropping the call does not stop the job.
#[derive(Default)]
pub(crate) struct CancelOnDrop(pub(crate) Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorPayload {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeError {
    UnknownCommand(String),
    CapabilityDenied {
        command: String,
        missing: String,
    },
    /// Cartridge can't read this game's records. The text is for a person.
    GameLacks(String),
    /// This game's records can be read but not changed. The text is for a person.
    ReadOnlyRecords(String),
    LocalApprovalRequired {
        command: String,
    },
    InvalidParams(String),
    /// A value that can't be saved or a record that can't be read, in words for the person.
    EditRefused(String),
    Persistence(Pe),
    Emulator(ServiceError),
    WriterUnavailable,
    Internal(String),
}

impl RuntimeError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownCommand(_) => "UNKNOWN_COMMAND",
            Self::CapabilityDenied { .. } | Self::GameLacks(_) | Self::ReadOnlyRecords(_) => {
                "CAPABILITY_DENIED"
            }
            Self::LocalApprovalRequired { .. } => "LOCAL_APPROVAL_REQUIRED",
            Self::InvalidParams(_)
            | Self::EditRefused(_)
            | Self::Persistence(Pe::InvalidInput(_)) => "INVALID_PARAMS",
            Self::Persistence(Pe::RevisionConflict { .. }) => "REVISION_CONFLICT",
            Self::Persistence(Pe::ProposalExpired) => "PROPOSAL_EXPIRED",
            Self::Persistence(Pe::ProposalAlreadyConsumed { .. }) => "PROPOSAL_CONSUMED",
            Self::Persistence(Pe::NotFound) => "NOT_FOUND",
            Self::Persistence(Pe::ArtifactMismatch(_)) => "ARTIFACT_MISMATCH",
            Self::Persistence(Pe::RomAlreadyImported { .. }) => "ROM_ALREADY_IMPORTED",
            Self::Emulator(e) => e.code(),
            Self::Persistence(_) | Self::WriterUnavailable | Self::Internal(_) => "INTERNAL",
        }
    }

    pub fn to_payload(&self) -> ErrorPayload {
        ErrorPayload {
            code: self.code().into(),
            message: self.to_string(),
        }
    }

    /// `to_payload`, with the tools an agent can use instead.
    pub fn to_agent_payload(&self) -> ErrorPayload {
        let mut payload = self.to_payload();
        if matches!(self, Self::GameLacks(_)) {
            payload.message +=
                ". Read its bytes with rom_read_region and suggest changes with changes_propose.";
        }
        payload
    }
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownCommand(n) => write!(f, "There is no command called '{n}'"),
            Self::CapabilityDenied { command, missing } => {
                write!(
                    f,
                    "'{command}' needs '{missing}', which isn't available here"
                )
            }
            Self::LocalApprovalRequired { .. } => {
                f.write_str("Only the person can do this, in Cartridge")
            }
            Self::InvalidParams(m)
            | Self::EditRefused(m)
            | Self::GameLacks(m)
            | Self::ReadOnlyRecords(m) => f.write_str(m),
            Self::Persistence(e) => write!(f, "{e}"),
            Self::Emulator(e) => write!(f, "{e}"),
            Self::WriterUnavailable => {
                f.write_str("Cartridge can't save right now. Restart it, then try again.")
            }
            Self::Internal(m) => write!(f, "Something went wrong in Cartridge: {m}"),
        }
    }
}

impl std::error::Error for RuntimeError {}

pub(super) fn require_non_empty(value: &str, name: &str) -> Result<(), RuntimeError> {
    if value.trim().is_empty() {
        return Err(RuntimeError::InvalidParams(format!(
            "{name} can't be empty"
        )));
    }
    Ok(())
}

pub(super) fn require_not_negative(value: i64, name: &str) -> Result<(), RuntimeError> {
    if value < 0 {
        return Err(RuntimeError::InvalidParams(format!(
            "{name} can't be below 0"
        )));
    }
    Ok(())
}

pub(super) fn require_between(
    value: usize,
    (min, max): (usize, usize),
    name: &str,
) -> Result<(), RuntimeError> {
    if value < min || value > max {
        return Err(RuntimeError::InvalidParams(format!(
            "{name} must be {min} to {max}"
        )));
    }
    Ok(())
}
impl From<Pe> for RuntimeError {
    fn from(err: Pe) -> Self {
        Self::Persistence(err)
    }
}

/// Deterministic, open-closed registry driving both Tauri IPC and MCP tools.
#[derive(Default)]
pub struct CommandRegistry {
    commands: BTreeMap<String, (CommandMeta, CommandHandler)>,
}

impl CommandRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(
        &mut self,
        meta: CommandMeta,
        handler: CommandHandler,
    ) -> Result<(), RuntimeError> {
        if meta.name.trim().is_empty() {
            return Err(RuntimeError::InvalidParams("command name empty".into()));
        }
        if self.commands.contains_key(&meta.name) {
            return Err(RuntimeError::InvalidParams(format!(
                "duplicate command: {}",
                meta.name
            )));
        }
        self.commands.insert(meta.name.clone(), (meta, handler));
        Ok(())
    }

    pub fn list_commands(&self, caps: &BTreeSet<String>) -> Vec<CommandMeta> {
        self.commands
            .values()
            .filter(|(m, _)| m.required_capabilities.iter().all(|c| caps.contains(c)))
            .map(|(m, _)| m.clone())
            .collect()
    }

    pub async fn dispatch(
        &self,
        name: &str,
        params: Value,
        ctx: &CommandContext,
    ) -> Result<Value, RuntimeError> {
        let (meta, handler) = self
            .commands
            .get(name)
            .ok_or_else(|| RuntimeError::UnknownCommand(name.into()))?;
        // ADR-0005 / ADR-0007: agents may stage proposals but never commit mutations directly.
        if matches!(
            ctx.caller,
            CallerKind::McpAgent { .. } | CallerKind::EmbeddedAgent { .. }
        ) && meta.risk == RiskLevel::CommitMutation
        {
            return Err(RuntimeError::LocalApprovalRequired {
                command: name.into(),
            });
        }
        for cap in &meta.required_capabilities {
            if !ctx.active_capabilities.contains(cap) {
                return Err(RuntimeError::CapabilityDenied {
                    command: name.into(),
                    missing: cap.clone(),
                });
            }
        }
        handler(params, ctx.clone()).await
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProposeParams {
    id: String,
    project_id: String,
    request_id: String,
    expected_revision: i64,
    patches: Vec<BytePatch>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommitParams {
    project_id: String,
    proposal_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RejectParams {
    project_id: String,
    proposal_id: String,
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevertParams {
    id: String,
    project_id: String,
    request_id: String,
    target_revision: i64,
    expected_revision: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FocusParams {
    project_id: String,
    entity_type: String,
    entity_id: String,
    summary: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckpointPinParams {
    project_id: String,
    rev: i64,
    label: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckpointListParams {
    project_id: String,
    offset: Option<usize>,
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckpointRewindParams {
    project_id: String,
    checkpoint_id: String,
}

pub fn register_core_commands(reg: &mut CommandRegistry) -> Result<(), RuntimeError> {
    add(
        reg,
        "changes_propose",
        "Suggest new bytes at places in the game file. Use it only for bytes no record covers, and entity_propose for the rest. The suggestion waits for the person to approve it in Cartridge; proposal_get says what they decided.",
        RiskLevel::StageProposal,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["id", "project_id", "request_id", "expected_revision", "patches"],
            "properties": {
                "id": {"type": "string", "minLength": 1},
                "project_id": {"type": "string", "minLength": 1},
                "request_id": {"type": "string", "minLength": 1},
                "expected_revision": {"type": "integer", "minimum": 0},
                "patches": {
                    "type": "array",
                    "minItems": 1,
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "required": ["offset", "bytes"],
                        "properties": {
                            "offset": {"type": "integer", "minimum": 0},
                            "bytes": {
                                "type": "array",
                                "minItems": 1,
                                "items": {"type": "integer", "minimum": 0, "maximum": 255}
                            }
                        }
                    }
                }
            }
        }),
        |p, c| async move {
            let r: ProposeParams = parse(p)?;
            if r.patches.is_empty() || r.patches.iter().any(|b| b.bytes.is_empty()) {
                return Err(RuntimeError::InvalidParams(
                    "patches can't be empty, and neither can any patch's bytes".into(),
                ));
            }
            let patch_json = serde_json::to_string(&ProposalPayload::BytePatches {
                patches: r.patches.clone(),
                schema_id: None,
                entity_id: None,
                fields: None,
                edits: None,
            })
            .map_err(|e| RuntimeError::Internal(e.to_string()))?;
            let prop = c
                .writer
                .propose_patches(
                    ProposalDraft {
                        id: r.id,
                        project_id: r.project_id,
                        request_id: r.request_id,
                        expected_revision: r.expected_revision,
                        patch_json,
                    },
                    r.patches,
                )
                .await?;
            to_json(&prop)
        },
    )?;
    add(
        reg,
        "changes_commit",
        "Approve a suggestion and save it as a new version. Only the person can do this, in Cartridge.",
        RiskLevel::CommitMutation,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id", "proposal_id"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "proposal_id": {"type": "string", "minLength": 1}
            }
        }),
        |p, c| async move {
            let r: CommitParams = parse(p)?;
            let rev = c
                .writer
                .commit_proposal(&r.project_id, &r.proposal_id)
                .await?;
            to_json(&rev)
        },
    )?;
    add(
        reg,
        "changes_reject",
        "Reject a suggestion. Only the person can do this, in Cartridge.",
        RiskLevel::CommitMutation,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id", "proposal_id", "reason"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "proposal_id": {"type": "string", "minLength": 1},
                "reason": {"type": "string"}
            }
        }),
        |p, c| async move {
            let r: RejectParams = parse(p)?;
            let prop = c
                .writer
                .reject_proposal(&r.project_id, &r.proposal_id, &r.reason)
                .await?;
            to_json(&prop)
        },
    )?;
    add(
        reg,
        "changes_revert_propose",
        "Suggest going back to an earlier version. If the person approves, that version is saved again as the newest one, so nothing is lost.",
        RiskLevel::StageProposal,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["id", "project_id", "request_id", "target_revision", "expected_revision"],
            "properties": {
                "id": {"type": "string", "minLength": 1},
                "project_id": {"type": "string", "minLength": 1},
                "request_id": {"type": "string", "minLength": 1},
                "target_revision": {"type": "integer", "minimum": 0},
                "expected_revision": {"type": "integer", "minimum": 0}
            }
        }),
        |p, c| async move {
            let r: RevertParams = parse(p)?;
            let patch_json = serde_json::to_string(&ProposalPayload::RevertToRevision {
                target_revision: r.target_revision,
            })
            .map_err(|e| RuntimeError::Internal(e.to_string()))?;
            let prop = c
                .writer
                .propose_revert(
                    ProposalDraft {
                        id: r.id,
                        project_id: r.project_id,
                        request_id: r.request_id,
                        expected_revision: r.expected_revision,
                        patch_json,
                    },
                    r.target_revision,
                )
                .await?;
            to_json(&prop)
        },
    )?;
    add(
        reg,
        "agent_focus",
        "Show the person the record you are working on, with a short summary of why, not the record's name. It opens in Records only if they have Follow agent on and a wide window, and not while they have unsaved edits or are using the keyboard in that panel. A text box they left the cursor in counts, even while they are in another window.",
        RiskLevel::ReadOnly,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id", "entity_type", "entity_id", "summary"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "entity_type": {"type": "string", "minLength": 1},
                "entity_id": {"type": "string", "minLength": 1},
                "summary": {"type": "string"}
            }
        }),
        |p, c| async move {
            let r: FocusParams = parse(p)?;
            require_non_empty(&r.project_id, "project_id")?;
            require_non_empty(&r.entity_type, "entity_type")?;
            require_non_empty(&r.entity_id, "entity_id")?;
            let body = json!({
                "entity_type": r.entity_type,
                "entity_id": r.entity_id,
                "summary": r.summary
            });
            let ev = c
                .events
                .publish(r.project_id, StudioEventKind::AgentFocus, body);
            serde_json::to_value(&ev).map_err(|e| RuntimeError::Internal(e.to_string()))
        },
    )?;
    let s = json!({"type": "string", "minLength": 1});
    let pin_p = json!({"project_id": s, "rev": {"type": "integer", "minimum": 0}, "label": {"type": "string", "minLength": 1, "maxLength": MAX_CHECKPOINT_LABEL_LEN}});
    let list_p = json!({"project_id": s, "offset": {"type": "integer", "minimum": 0}, "limit": {"type": "integer", "minimum": 1, "maximum": MAX_CHECKPOINT_LIST_LIMIT}});
    add(
        reg,
        "checkpoint_pin",
        "Save a version as a checkpoint, with a name. Only the person can do this, in Cartridge.",
        RiskLevel::CommitMutation,
        obj_schema(&["project_id", "rev", "label"], pin_p),
        |p, c| async move {
            let r: CheckpointPinParams = parse(p)?;
            require_not_negative(r.rev, "rev")?;
            let v = c
                .writer
                .pin_checkpoint(&r.project_id, r.rev, &r.label)
                .await?;
            to_json(&v)
        },
    )?;
    add(
        reg,
        "checkpoint_list",
        "List the checkpoints, newest first. A checkpoint is a version with a name.",
        RiskLevel::ReadOnly,
        obj_schema(&["project_id"], list_p),
        |p, c| async move {
            let r: CheckpointListParams = parse(p)?;
            let n = r.limit.unwrap_or(DEFAULT_CHECKPOINT_LIST_LIMIT);
            let v = c
                .writer
                .list_checkpoints(&r.project_id, r.offset.unwrap_or(0), n)
                .await?;
            to_json(&v)
        },
    )?;
    add(
        reg,
        "checkpoint_rewind",
        "Go back to a checkpoint by saving it again as the newest version. Only the person can do this, in Cartridge.",
        RiskLevel::CommitMutation,
        obj_schema(
            &["project_id", "checkpoint_id"],
            json!({"project_id": s, "checkpoint_id": s}),
        ),
        |p, c| async move {
            let r: CheckpointRewindParams = parse(p)?;
            let v = c
                .writer
                .rewind_to_checkpoint(&r.project_id, &r.checkpoint_id)
                .await?;
            to_json(&v)
        },
    )?;
    crate::runtime::workspace::register_workspace_commands(reg)
}

fn obj_schema(required: &[&str], properties: Value) -> Value {
    json!({"type": "object", "additionalProperties": false, "required": required, "properties": properties})
}

pub(crate) fn add<F, Fut>(
    reg: &mut CommandRegistry,
    name: &str,
    desc: &str,
    risk: RiskLevel,
    input_schema: Value,
    f: F,
) -> Result<(), RuntimeError>
where
    F: Fn(Value, CommandContext) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<Value, RuntimeError>> + Send + 'static,
{
    let meta = CommandMeta {
        name: name.into(),
        description: desc.into(),
        risk,
        required_capabilities: Vec::new(),
        input_schema,
    };
    reg.register(meta, Arc::new(move |p, c| Box::pin(f(p, c))))
}

pub(crate) fn parse<T: DeserializeOwned>(params: Value) -> Result<T, RuntimeError> {
    serde_json::from_value(params).map_err(|e| RuntimeError::InvalidParams(e.to_string()))
}

pub(crate) fn to_json<T: Serialize>(val: &T) -> Result<Value, RuntimeError> {
    serde_json::to_value(val).map_err(|e| RuntimeError::Internal(e.to_string()))
}
