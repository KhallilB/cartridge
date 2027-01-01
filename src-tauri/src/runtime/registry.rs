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
    NotReplaceable, PersistenceError as Pe, DEFAULT_CHECKPOINT_LIST_LIMIT,
    MAX_CHECKPOINT_LABEL_LEN, MAX_CHECKPOINT_LIST_LIMIT,
};
use crate::runtime::byte_suggestions::{register_byte_suggestions, Games};
use crate::runtime::entities::{settle_kind, AdapterCatalog};
use crate::runtime::events::{EventBus, StudioEvent, StudioEventKind};
use crate::runtime::writer::{
    proposal_id as made_from, ProjectWriter, ProposalDraft, ProposalPayload,
};
use crate::sdk::{AuthoringDiagnostic, PlatformAdapter};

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

impl CommandContext {
    /// `None` if the caller was stopped, so nothing it shows can follow Stop.
    pub(crate) fn publish(
        &self,
        project_id: &str,
        kind: StudioEventKind,
        payload: Value,
    ) -> Option<StudioEvent> {
        let _open = self.writer.gate.enter()?;
        Some(self.events.publish(project_id, kind, payload))
    }
}

/// Describes `entity_type`, which other tools call `schema_id`.
pub(super) const KIND_OF_RECORD: &str =
    "The kind of record: a schema_id from entity_schemas, as entity_get takes";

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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<AuthoringDiagnostic>,
}

impl ErrorPayload {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            diagnostics: Vec::new(),
        }
    }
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
    /// A change saved earlier made this game's records unreadable. The text is for a person.
    RecordsLost(String),
    LocalApprovalRequired {
        command: String,
    },
    InvalidParams(String),
    AuthoringValidation {
        message: String,
        diagnostics: Vec<AuthoringDiagnostic>,
    },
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
            Self::CapabilityDenied { .. }
            | Self::GameLacks(_)
            | Self::ReadOnlyRecords(_)
            | Self::RecordsLost(_) => "CAPABILITY_DENIED",
            Self::LocalApprovalRequired { .. } => "LOCAL_APPROVAL_REQUIRED",
            Self::InvalidParams(_)
            | Self::AuthoringValidation { .. }
            | Self::EditRefused(_)
            | Self::Persistence(Pe::InvalidInput(_)) => "INVALID_PARAMS",
            Self::Persistence(Pe::RevisionConflict { .. }) => "REVISION_CONFLICT",
            Self::Persistence(Pe::ProposalExpired) => "PROPOSAL_EXPIRED",
            Self::Persistence(Pe::NotFound | Pe::CannotReplace(NotReplaceable::Unknown)) => {
                "NOT_FOUND"
            }
            Self::Persistence(Pe::ProposalAlreadyConsumed { .. } | Pe::CannotReplace(_)) => {
                "PROPOSAL_CONSUMED"
            }
            Self::Persistence(Pe::ArtifactMismatch(_)) => "ARTIFACT_MISMATCH",
            Self::Persistence(Pe::RomAlreadyImported { .. }) => "ROM_ALREADY_IMPORTED",
            Self::Emulator(e) => e.code(),
            Self::Persistence(_) | Self::WriterUnavailable | Self::Internal(_) => "INTERNAL",
        }
    }

    pub fn to_payload(&self) -> ErrorPayload {
        let diagnostics = match self {
            Self::AuthoringValidation { diagnostics, .. } => diagnostics.clone(),
            _ => Vec::new(),
        };
        ErrorPayload {
            code: self.code().into(),
            message: self.to_string(),
            diagnostics,
        }
    }

    /// `to_payload`, with the tools an agent can use instead.
    pub fn to_agent_payload(&self) -> ErrorPayload {
        let mut payload = self.to_payload();
        payload.message += match self {
            Self::GameLacks(_) => {
                ". Read its bytes with rom_read_region and suggest changes with changes_propose. Before suggesting a change, say what each part is. If you aren't sure, say so and don't suggest it."
            }
            Self::RecordsLost(_) => {
                ". The original game's records can be read, so a change saved since then broke this. Find a version that still works by reading a record with rev, suggest going back to it with changes_revert_propose, and don't suggest byte changes."
            }
            _ => "",
        };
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
            | Self::AuthoringValidation { message: m, .. }
            | Self::EditRefused(m)
            | Self::GameLacks(m)
            | Self::ReadOnlyRecords(m)
            | Self::RecordsLost(m) => f.write_str(m),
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

/// Whether a suggestion with this id was made by the person, as no agent can use such an id.
/// `stagedByPlayer` in `src/approvals/model.ts` reads a narrower form of the same rule.
pub(super) fn is_persons_request(request_id: &str) -> bool {
    let id = request_id.trim();
    let rest = id
        .strip_prefix("edit-")
        .or_else(|| id.strip_prefix("undo-"));
    rest.is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}

/// The request id in a suggestion's own id, where that was made from one.
pub(super) fn request_in<'a>(proposal_id: &'a str, project_id: &str) -> Option<&'a str> {
    proposal_id.strip_prefix(&*made_from(project_id, ""))
}

fn refuse_kept_ids(params: &Value) -> Result<(), RuntimeError> {
    let text = |name| params.get(name).and_then(Value::as_str);
    let request = text("request_id");
    let own = text("id")
        .zip(text("project_id"))
        .and_then(|(id, project_id)| request_in(id.trim(), project_id.trim()));
    for (name, id) in [("request_id", request), ("id", own)] {
        if id.is_some_and(is_persons_request) {
            return Err(RuntimeError::InvalidParams(format!(
                "A {name} with edit- or undo- and then a number is kept for the person's own changes. Choose another."
            )));
        }
    }
    Ok(())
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
        if ctx.caller != CallerKind::Ui {
            refuse_kept_ids(&params)?;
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
    x: Option<u16>,
    y: Option<u16>,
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

/// For games Cartridge has no adapter for, so byte suggestions aren't checked against records.
pub fn register_core_commands(reg: &mut CommandRegistry) -> Result<(), RuntimeError> {
    register_core(reg, None)
}

pub fn register_core_commands_with_adapters(
    reg: &mut CommandRegistry,
    platform: Arc<dyn PlatformAdapter>,
    catalog: AdapterCatalog,
) -> Result<(), RuntimeError> {
    register_core(reg, Some((platform, catalog)))
}

/// The kind of record a request to show one names, as the game saves it.
pub(super) async fn settle_kind_in(
    ctx: &CommandContext,
    games: Option<Games>,
    project_id: &str,
    kind: String,
) -> String {
    match games {
        Some((platform, catalog)) => {
            settle_kind(&ctx.writer, (&*platform, &catalog), project_id, kind).await
        }
        None => kind,
    }
}

fn register_core(reg: &mut CommandRegistry, games: Option<Games>) -> Result<(), RuntimeError> {
    register_byte_suggestions(reg, games.clone())?;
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
                "target_revision": {"type": "integer", "minimum": 0, "description": "The version to go back to. To undo only the latest change, use the version before it."},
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
                        replaces: None,
                    },
                    r.target_revision,
                )
                .await?;
            to_json(&prop)
        },
    )?;
    let square = |about: &str| json!({"type": "integer", "minimum": 0, "maximum": u16::MAX, "description": about});
    let shown_in = games.clone();
    add(
        reg,
        "agent_focus",
        "Show the person the record you are working on, with a short summary of why, not the record's name. A map, or someone on one, is shown on the map, and x and y name a square there. If the map has no such square, only the map is shown. Anything else opens in Records. The screen moves only if they have Follow agent on, and a wide window or the map already open. It doesn't while they have unsaved edits, have moved the open map themselves or are using the keyboard in that panel. With the pointer over the map panel, or over the chat while the map fills the window, it waits until the pointer leaves. A move of the open map waits only while the pointer is on the map itself. A text box they left the cursor in counts, even while they are in another window. It never changes who they picked on the map, so another map doesn't open while someone is picked. The open map then only points to what you mean.",
        RiskLevel::ReadOnly,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id", "entity_type", "entity_id", "summary"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "entity_type": {"type": "string", "minLength": 1, "description": KIND_OF_RECORD},
                "entity_id": {"type": "string", "minLength": 1},
                "summary": {"type": "string"},
                "x": square("Which square of the map you mean, counted from 0 at the left edge. Give x and y together, or neither."),
                "y": square("Which square of the map you mean, counted from 0 at the top edge. Give x and y together, or neither.")
            }
        }),
        move |p, c| {
            let games = shown_in.clone();
            async move {
            let r: FocusParams = parse(p)?;
            require_non_empty(&r.project_id, "project_id")?;
            require_non_empty(&r.entity_type, "entity_type")?;
            require_non_empty(&r.entity_id, "entity_id")?;
            let entity_type = settle_kind_in(&c, games, &r.project_id, r.entity_type).await;
            let mut body = json!({
                "entity_type": entity_type,
                "entity_id": r.entity_id,
                "summary": r.summary
            });
            match (r.x, r.y) {
                (Some(x), Some(y)) => (body["x"], body["y"]) = (json!(x), json!(y)),
                (None, None) => {}
                _ => {
                    return Err(RuntimeError::InvalidParams(
                        "x and y must be given together".into(),
                    ))
                }
            }
            let ev = c
                .publish(&r.project_id, StudioEventKind::AgentFocus, body)
                .ok_or(RuntimeError::WriterUnavailable)?;
            serde_json::to_value(&ev).map_err(|e| RuntimeError::Internal(e.to_string()))
            }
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
        "List the checkpoints, newest first. A checkpoint is a version saved under a label, either the person's or one Cartridge gave it, such as Initial import or BPS export. revision_list says what changed in each version.",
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
    crate::runtime::workspace::register_workspace_commands(reg, games)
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
