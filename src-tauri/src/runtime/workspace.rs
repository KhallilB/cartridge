use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::persistence::store::{
    Proposal, DEFAULT_EVENTS_POLL_LIMIT, MAX_CHECKPOINT_LABEL_LEN, MAX_EVENTS_POLL_LIMIT,
};
use crate::runtime::events::StudioEventKind;
use crate::runtime::registry::{add, parse, to_json, CommandRegistry, RiskLevel, RuntimeError};
use crate::runtime::writer::{ProposalDraft, ProposalPayload};

const MAX_PATCH_PREVIEW_ITEMS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectedEntityRef {
    pub schema_id: String,
    pub entity_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceSnapshot {
    #[serde(default)]
    pub active_project_id: Option<String>,
    #[serde(default)]
    pub active_pane: Option<String>,
    #[serde(default)]
    pub selected_entity: Option<SelectedEntityRef>,
    #[serde(default)]
    pub emulator_status: Option<String>,
    #[serde(default)]
    pub human_takeover: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceView {
    #[serde(flatten)]
    pub snapshot: WorkspaceSnapshot,
    pub pending_proposal_count: usize,
}

#[derive(Clone, Default)]
pub struct WorkspaceState(Arc<RwLock<WorkspaceSnapshot>>);

impl WorkspaceState {
    pub fn get(&self) -> Result<WorkspaceSnapshot, RuntimeError> {
        self.0
            .read()
            .map(|g| g.clone())
            .map_err(|_| RuntimeError::Internal("workspace lock poisoned".into()))
    }

    pub fn replace(&self, next: WorkspaceSnapshot) -> Result<WorkspaceSnapshot, RuntimeError> {
        let mut guard = self
            .0
            .write()
            .map_err(|_| RuntimeError::Internal("workspace lock poisoned".into()))?;
        *guard = next.clone();
        Ok(next)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyParams {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventsPollParams {
    #[serde(default)]
    project_id: Option<String>,
    #[serde(default)]
    after_seq: i64,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProposalGetParams {
    project_id: String,
    proposal_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UiNavigateParams {
    project_id: String,
    pane: String,
    #[serde(default)]
    entity_type: Option<String>,
    #[serde(default)]
    entity_id: Option<String>,
    #[serde(default)]
    proposal_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckpointPinProposeParams {
    project_id: String,
    request_id: String,
    expected_revision: i64,
    rev: i64,
    label: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckpointRewindProposeParams {
    project_id: String,
    request_id: String,
    expected_revision: i64,
    checkpoint_id: String,
}

fn obj(required: &[&str], properties: Value) -> Value {
    json!({"type": "object", "additionalProperties": false, "required": required, "properties": properties})
}

pub(crate) fn register_workspace_commands(reg: &mut CommandRegistry) -> Result<(), RuntimeError> {
    let s = json!({"type": "string", "minLength": 1});
    let opt_s = json!({"type": ["string", "null"], "minLength": 1});
    let state = WorkspaceState::default();
    let get_state = state.clone();
    add(
        reg,
        "workspace_get",
        "Return active workspace state and live pending proposal count",
        RiskLevel::ReadOnly,
        obj(&[], json!({})),
        move |p, c| {
            let state = get_state.clone();
            async move {
                let _: EmptyParams = parse(p)?;
                let snapshot = state.get()?;
                let pending_proposal_count = c
                    .writer
                    .count_pending_proposals(snapshot.active_project_id.as_deref())
                    .await?;
                to_json(&WorkspaceView {
                    snapshot,
                    pending_proposal_count,
                })
            }
        },
    )?;
    let sel_schema = json!({"type": ["object", "null"], "additionalProperties": false, "required": ["schema_id", "entity_id"], "properties": {"schema_id": s, "entity_id": s}});
    add(
        reg,
        "workspace_state_sync",
        "Update the in-memory UI workspace snapshot (UI only)",
        // CommitMutation hides this from MCP tools/list and blocks agent callers.
        RiskLevel::CommitMutation,
        obj(
            &[],
            json!({"active_project_id": opt_s, "active_pane": opt_s, "selected_entity": sel_schema, "emulator_status": opt_s, "human_takeover": {"type": "boolean"}}),
        ),
        move |p, c| {
            let state = state.clone();
            async move {
                let r: WorkspaceSnapshot = parse(p)?;
                let snapshot = state.replace(WorkspaceSnapshot {
                    active_project_id: clean_opt(r.active_project_id, "active_project_id")?,
                    active_pane: clean_opt(r.active_pane, "active_pane")?,
                    selected_entity: match r.selected_entity {
                        Some(sel) => Some(SelectedEntityRef {
                            schema_id: clean_req(sel.schema_id, "selected_entity.schema_id")?,
                            entity_id: clean_req(sel.entity_id, "selected_entity.entity_id")?,
                        }),
                        None => None,
                    },
                    emulator_status: clean_opt(r.emulator_status, "emulator_status")?,
                    human_takeover: r.human_takeover,
                })?;
                let pending_proposal_count = c
                    .writer
                    .count_pending_proposals(snapshot.active_project_id.as_deref())
                    .await?;
                to_json(&WorkspaceView {
                    snapshot,
                    pending_proposal_count,
                })
            }
        },
    )?;
    add(
        reg,
        "events_poll",
        "Poll persisted studio events after a sequence cursor with bounded limit",
        RiskLevel::ReadOnly,
        obj(
            &[],
            json!({"project_id": opt_s, "after_seq": {"type": "integer", "minimum": 0}, "limit": {"type": "integer", "minimum": 1, "maximum": MAX_EVENTS_POLL_LIMIT}}),
        ),
        |p, c| async move {
            let r: EventsPollParams = parse(p)?;
            let pid = clean_opt(r.project_id, "project_id")?;
            let limit = r.limit.unwrap_or(DEFAULT_EVENTS_POLL_LIMIT);
            if r.after_seq < 0 || limit == 0 || limit > MAX_EVENTS_POLL_LIMIT {
                return Err(RuntimeError::InvalidParams(format!(
                    "after_seq must be >= 0 and limit in 1..={MAX_EVENTS_POLL_LIMIT}"
                )));
            }
            let (events, truncated) = c
                .writer
                .poll_events(pid.as_deref(), r.after_seq, limit)
                .await?;
            let next_seq = events.last().map_or(r.after_seq, |e| e.seq);
            Ok(
                json!({"events": events, "after_seq": r.after_seq, "next_seq": next_seq, "truncated": truncated}),
            )
        },
    )?;
    add(
        reg,
        "proposal_get",
        "Inspect a single proposal status and bounded patch summary",
        RiskLevel::ReadOnly,
        obj(
            &["project_id", "proposal_id"],
            json!({"project_id": s, "proposal_id": s}),
        ),
        |p, c| async move {
            let r: ProposalGetParams = parse(p)?;
            let pid = clean_req(r.project_id, "project_id")?;
            let prop_id = clean_req(r.proposal_id, "proposal_id")?;
            let (prop, now) = c.writer.get_proposal_with_now(&pid, &prop_id).await?;
            Ok(build_proposal_detail(prop, now))
        },
    )?;
    add(
        reg,
        "ui_navigate",
        "Broadcast a navigation event so the UI follows agent focus",
        RiskLevel::Control,
        obj(
            &["project_id", "pane"],
            json!({"project_id": s, "pane": s, "entity_type": opt_s, "entity_id": opt_s, "proposal_id": opt_s}),
        ),
        |p, c| async move {
            let r: UiNavigateParams = parse(p)?;
            let pid = clean_req(r.project_id, "project_id")?;
            let pane = clean_req(r.pane, "pane")?;
            let payload = json!({
                "pane": pane,
                "entity_type": clean_opt(r.entity_type, "entity_type")?,
                "entity_id": clean_opt(r.entity_id, "entity_id")?,
                "proposal_id": clean_opt(r.proposal_id, "proposal_id")?,
            });
            let ev = c.events.publish(pid, StudioEventKind::UiNavigate, payload);
            to_json(&ev)
        },
    )?;
    add(
        reg,
        "checkpoint_pin_propose",
        "Stage a proposal to pin a committed revision as a manual checkpoint",
        RiskLevel::StageProposal,
        obj(
            &[
                "project_id",
                "request_id",
                "expected_revision",
                "rev",
                "label",
            ],
            json!({"project_id": s, "request_id": s, "expected_revision": {"type": "integer", "minimum": 0}, "rev": {"type": "integer", "minimum": 0}, "label": {"type": "string", "minLength": 1, "maxLength": MAX_CHECKPOINT_LABEL_LEN}}),
        ),
        |p, c| async move {
            let r: CheckpointPinProposeParams = parse(p)?;
            let pid = clean_req(r.project_id, "project_id")?;
            let req_id = clean_req(r.request_id, "request_id")?;
            let label = clean_req(r.label, "label")?;
            if r.expected_revision < 0
                || r.rev < 0
                || label.chars().count() > MAX_CHECKPOINT_LABEL_LEN
            {
                return Err(RuntimeError::InvalidParams(
                    "invalid checkpoint_pin_propose args".into(),
                ));
            }
            let patch_json =
                serde_json::to_string(&ProposalPayload::CheckpointPin { rev: r.rev, label })
                    .map_err(|e| RuntimeError::Internal(e.to_string()))?;
            let draft = ProposalDraft {
                id: format!("prop-{req_id}"),
                project_id: pid,
                request_id: req_id,
                expected_revision: r.expected_revision,
                patch_json,
            };
            to_json(&c.writer.propose_checkpoint_pin(draft, r.rev).await?)
        },
    )?;
    add(
        reg,
        "checkpoint_rewind_propose",
        "Stage a proposal to rewind the project to a checkpoint",
        RiskLevel::StageProposal,
        obj(
            &[
                "project_id",
                "request_id",
                "expected_revision",
                "checkpoint_id",
            ],
            json!({"project_id": s, "request_id": s, "expected_revision": {"type": "integer", "minimum": 0}, "checkpoint_id": s}),
        ),
        |p, c| async move {
            let r: CheckpointRewindProposeParams = parse(p)?;
            let pid = clean_req(r.project_id, "project_id")?;
            let req_id = clean_req(r.request_id, "request_id")?;
            let chk_id = clean_req(r.checkpoint_id, "checkpoint_id")?;
            if r.expected_revision < 0 {
                return Err(RuntimeError::InvalidParams(
                    "expected_revision must be >= 0".into(),
                ));
            }
            let patch_json = serde_json::to_string(&ProposalPayload::CheckpointRewind {
                checkpoint_id: chk_id.clone(),
            })
            .map_err(|e| RuntimeError::Internal(e.to_string()))?;
            let draft = ProposalDraft {
                id: format!("prop-{req_id}"),
                project_id: pid,
                request_id: req_id,
                expected_revision: r.expected_revision,
                patch_json,
            };
            to_json(&c.writer.propose_checkpoint_rewind(draft, chk_id).await?)
        },
    )
}

fn build_proposal_detail(prop: Proposal, now: i64) -> Value {
    let status = if prop.status == "pending" && prop.expires_at <= now {
        "expired"
    } else {
        prop.status.as_str()
    };
    let patch_summary = match serde_json::from_str::<ProposalPayload>(&prop.patch_json) {
        Ok(ProposalPayload::BytePatches {
            patches,
            schema_id,
            entity_id,
            fields,
        }) => {
            let total_bytes: usize = patches
                .iter()
                .fold(0usize, |acc, p| acc.saturating_add(p.bytes.len()));
            let preview: Vec<Value> = patches
                .iter()
                .take(MAX_PATCH_PREVIEW_ITEMS)
                .map(|p| json!({"offset": p.offset, "len": p.bytes.len()}))
                .collect();
            json!({
                "kind": "byte_patches", "patch_count": patches.len(), "total_bytes": total_bytes,
                "preview": preview, "truncated": patches.len() > MAX_PATCH_PREVIEW_ITEMS,
                "schema_id": schema_id, "entity_id": entity_id, "fields": fields,
            })
        }
        Ok(ProposalPayload::RevertToRevision { target_revision }) => {
            json!({"kind": "revert_to_revision", "target_revision": target_revision})
        }
        Ok(ProposalPayload::ReplaceRom {
            source_rev,
            changed_bytes,
            capabilities_lost,
            ..
        }) => {
            json!({"kind": "replace_rom", "source_rev": source_rev, "changed_bytes": changed_bytes, "capabilities_lost": capabilities_lost})
        }
        Ok(ProposalPayload::CheckpointPin { rev, label }) => {
            json!({"kind": "checkpoint_pin", "rev": rev, "label": label})
        }
        Ok(ProposalPayload::CheckpointRewind { checkpoint_id }) => {
            json!({"kind": "checkpoint_rewind", "checkpoint_id": checkpoint_id})
        }
        Err(_) => json!({"kind": "unknown"}),
    };
    json!({
        "id": prop.id, "project_id": prop.project_id, "request_id": prop.request_id,
        "expected_revision": prop.expected_revision, "status": status, "reject_reason": prop.reject_reason,
        "expires_at": prop.expires_at, "created_at": prop.created_at, "patch_summary": patch_summary,
    })
}

fn clean_req(val: String, field: &str) -> Result<String, RuntimeError> {
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return Err(RuntimeError::InvalidParams(format!(
            "{field} must be non-empty"
        )));
    }
    Ok(trimmed.to_owned())
}

fn clean_opt(val: Option<String>, field: &str) -> Result<Option<String>, RuntimeError> {
    val.map(|s| clean_req(s, field)).transpose()
}
