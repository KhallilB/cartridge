use std::collections::BTreeSet;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::persistence::store::{
    Proposal, DEFAULT_EVENTS_POLL_LIMIT, MAX_CHECKPOINT_LABEL_LEN, MAX_EVENTS_POLL_LIMIT,
};
use crate::runtime::byte_suggestions::Games;
use crate::runtime::events::StudioEventKind;
use crate::runtime::registry::{
    add, parse, require_between, require_non_empty, require_not_negative, settle_kind_in, to_json,
    CommandRegistry, RiskLevel, RuntimeError, KIND_OF_RECORD,
};
use crate::runtime::writer::{proposal_id, ProposalDraft, ProposalPayload};

const MAX_PATCH_PREVIEW_ITEMS: usize = 32;
const MAX_WORKSPACE_POINTS: usize = 9;
const RECORDS_PANE: &str = "records";
const PANES: [&str; 5] = [RECORDS_PANE, "map", "bytes", "changes", "checkpoints"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectedEntityRef {
    pub schema_id: String,
    pub entity_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspacePoint {
    pub n: u8,
    pub map_id: String,
    pub x: u16,
    pub y: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<(u16, u16)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<SelectedEntityRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceMap {
    pub map_id: String,
    pub name: String,
    #[serde(default)]
    pub picked: Option<SelectedEntityRef>,
    #[serde(default)]
    pub points: Vec<WorkspacePoint>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<WorkspaceMap>,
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

pub(crate) fn register_workspace_commands(
    reg: &mut CommandRegistry,
    games: Option<Games>,
) -> Result<(), RuntimeError> {
    let s = json!({"type": "string", "minLength": 1});
    let opt_s = json!({"type": ["string", "null"], "minLength": 1});
    let kind = json!({"type": ["string", "null"], "minLength": 1, "description": KIND_OF_RECORD});
    let state = WorkspaceState::default();
    let get_state = state.clone();
    add(
        reg,
        "workspace_get",
        "Read what the person has open in Cartridge, and how many suggestions are waiting for them. selected_entity is the record open in Records; map.picked is who they picked on the map, and map.points lists the numbered places or people they pointed at.",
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
    let coord = json!({"type": "integer", "minimum": 0, "maximum": u16::MAX});
    let point_schema = json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["n", "map_id", "x", "y"],
        "properties": {
            "n": {"type": "integer", "minimum": 1, "maximum": MAX_WORKSPACE_POINTS},
            "map_id": s,
            "x": coord,
            "y": coord,
            "to": {"type": ["array", "null"], "prefixItems": [coord, coord], "minItems": 2, "maxItems": 2, "items": false},
            "entity": sel_schema,
        }
    });
    let map_schema = json!({
        "type": ["object", "null"],
        "additionalProperties": false,
        "required": ["map_id", "name"],
        "properties": {
            "map_id": s,
            "name": s,
            "picked": sel_schema,
            "points": {"type": "array", "maxItems": MAX_WORKSPACE_POINTS, "items": point_schema},
        }
    });
    add(
        reg,
        "workspace_state_sync",
        "Record what the app has open. Only the app can do this.",
        // CommitMutation hides this from MCP tools/list and blocks agent callers.
        RiskLevel::CommitMutation,
        obj(
            &[],
            json!({"active_project_id": opt_s, "active_pane": opt_s, "selected_entity": sel_schema, "map": map_schema, "emulator_status": opt_s, "human_takeover": {"type": "boolean"}}),
        ),
        move |p, c| {
            let state = state.clone();
            async move {
                let r: WorkspaceSnapshot = parse(p)?;
                let snapshot = state.replace(WorkspaceSnapshot {
                    active_project_id: clean_opt(r.active_project_id, "active_project_id")?,
                    active_pane: clean_opt(r.active_pane, "active_pane")?,
                    selected_entity: clean_entity_opt(r.selected_entity, "selected_entity")?,
                    map: r.map.map(clean_map).transpose()?,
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
        "List what has happened in Cartridge since an earlier event (after_seq).",
        RiskLevel::ReadOnly,
        obj(
            &[],
            json!({"project_id": opt_s, "after_seq": {"type": "integer", "minimum": 0}, "limit": {"type": "integer", "minimum": 1, "maximum": MAX_EVENTS_POLL_LIMIT}}),
        ),
        |p, c| async move {
            let r: EventsPollParams = parse(p)?;
            let pid = clean_opt(r.project_id, "project_id")?;
            let limit = r.limit.unwrap_or(DEFAULT_EVENTS_POLL_LIMIT);
            require_not_negative(r.after_seq, "after_seq")?;
            require_between(limit, (1, MAX_EVENTS_POLL_LIMIT), "limit")?;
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
        "Check whether the person has approved or rejected a suggestion, and what it changes. An approved one has the status \"committed\". If they edited it first, this one is rejected with the reason \"Approved with edits\" and the edited one is a separate, approved suggestion in proposal_list. A reason that starts with \"replaced_by:\" means a newer suggestion took its place, and ends with that one's id.",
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
        "Open a pane for the person. It opens only if they have Follow agent on and a wide window, and not while they have unsaved edits, have moved the open map themselves or are using the keyboard in the side panel. With the pointer over the map panel, or over the chat while the map fills the window, it waits until the pointer leaves. A text box they left the cursor in counts, even while they are in another window. It never changes who they picked on the map. With the records pane, entity_type and entity_id also open that record there. Use agent_focus instead to show it on the map, or to say why.",
        RiskLevel::Control,
        obj(
            &["project_id", "pane"],
            json!({"project_id": s, "pane": {"type": "string", "enum": PANES}, "entity_type": kind, "entity_id": opt_s}),
        ),
        move |p, c| {
            let games = games.clone();
            async move {
            let r: UiNavigateParams = parse(p)?;
            let pid = clean_req(r.project_id, "project_id")?;
            let pane = clean_req(r.pane, "pane")?;
            if !PANES.contains(&pane.as_str()) {
                return Err(RuntimeError::InvalidParams(format!(
                    "pane must be one of: {}",
                    PANES.join(", ")
                )));
            }
            let entity_type = clean_opt(r.entity_type, "entity_type")?;
            let entity_id = clean_opt(r.entity_id, "entity_id")?;
            let names_record = entity_type.is_some() || entity_id.is_some();
            let complete = entity_type.is_some() && entity_id.is_some();
            if names_record && !(complete && pane == RECORDS_PANE) {
                return Err(RuntimeError::InvalidParams(
                    "entity_type and entity_id must be given together, and only with the records pane"
                        .into(),
                ));
            }
            let entity_type = match entity_type {
                Some(kind) => Some(settle_kind_in(&c, games, &pid, kind).await),
                None => None,
            };
            let payload = json!({"pane": pane, "entity_type": entity_type, "entity_id": entity_id});
            let ev = c.events.publish(pid, StudioEventKind::UiNavigate, payload);
            to_json(&ev)
            }
        },
    )?;
    let r = ["project_id", "request_id", "expected_revision"];
    add(
        reg,
        "checkpoint_pin_propose",
        "Suggest saving a version as a checkpoint, with a name.",
        RiskLevel::StageProposal,
        obj(
            &[r[0], r[1], r[2], "rev", "label"],
            json!({"project_id": s, "request_id": s, "expected_revision": {"type": "integer", "minimum": 0}, "rev": {"type": "integer", "minimum": 0}, "label": {"type": "string", "minLength": 1, "maxLength": MAX_CHECKPOINT_LABEL_LEN}}),
        ),
        |p, c| async move {
            let r: CheckpointPinProposeParams = parse(p)?;
            let label = clean_req(r.label, "label")?;
            require_not_negative(r.rev, "rev")?;
            if label.chars().count() > MAX_CHECKPOINT_LABEL_LEN {
                return Err(RuntimeError::InvalidParams(format!(
                    "label can have at most {MAX_CHECKPOINT_LABEL_LEN} characters"
                )));
            }
            let payload = ProposalPayload::CheckpointPin { rev: r.rev, label };
            let draft = make_draft(r.project_id, r.request_id, r.expected_revision, &payload)?;
            to_json(&c.writer.propose_checkpoint_pin(draft, r.rev).await?)
        },
    )?;
    add(
        reg,
        "checkpoint_rewind_propose",
        "Suggest going back to a checkpoint. If the person approves, it is saved again as the newest version, so nothing is lost.",
        RiskLevel::StageProposal,
        obj(
            &[r[0], r[1], r[2], "checkpoint_id"],
            json!({"project_id": s, "request_id": s, "expected_revision": {"type": "integer", "minimum": 0}, "checkpoint_id": s}),
        ),
        |p, c| async move {
            let r: CheckpointRewindProposeParams = parse(p)?;
            let chk_id = clean_req(r.checkpoint_id, "checkpoint_id")?;
            let payload = ProposalPayload::CheckpointRewind {
                checkpoint_id: chk_id.clone(),
            };
            let draft = make_draft(r.project_id, r.request_id, r.expected_revision, &payload)?;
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
            edits,
            what_changes,
            parts,
            ..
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
                "edits": edits, "what_changes": what_changes,
                "parts": parts.map(|p| p.into_iter().take(MAX_PATCH_PREVIEW_ITEMS).collect::<Vec<_>>()),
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

fn make_draft(
    project_id: String,
    request_id: String,
    expected_revision: i64,
    payload: &ProposalPayload,
) -> Result<ProposalDraft, RuntimeError> {
    require_not_negative(expected_revision, "expected_revision")?;
    let req_id = clean_req(request_id, "request_id")?;
    let patch_json =
        serde_json::to_string(payload).map_err(|e| RuntimeError::Internal(e.to_string()))?;
    let project_id = clean_req(project_id, "project_id")?;
    Ok(ProposalDraft {
        id: proposal_id(&project_id, &req_id),
        project_id,
        request_id: req_id,
        expected_revision,
        patch_json,
        replaces: None,
    })
}

fn clean_req(val: String, field: &str) -> Result<String, RuntimeError> {
    require_non_empty(&val, field)?;
    Ok(val.trim().to_owned())
}

fn clean_opt(val: Option<String>, field: &str) -> Result<Option<String>, RuntimeError> {
    val.map(|s| clean_req(s, field)).transpose()
}

fn clean_entity_opt(
    val: Option<SelectedEntityRef>,
    field: &str,
) -> Result<Option<SelectedEntityRef>, RuntimeError> {
    val.map(|sel| {
        Ok(SelectedEntityRef {
            schema_id: clean_req(sel.schema_id, &format!("{field}.schema_id"))?,
            entity_id: clean_req(sel.entity_id, &format!("{field}.entity_id"))?,
        })
    })
    .transpose()
}

fn clean_map(map: WorkspaceMap) -> Result<WorkspaceMap, RuntimeError> {
    if map.points.len() > MAX_WORKSPACE_POINTS {
        return Err(RuntimeError::InvalidParams(format!(
            "map.points can have at most {MAX_WORKSPACE_POINTS} points"
        )));
    }
    let mut seen = BTreeSet::new();
    let mut points = Vec::with_capacity(map.points.len());
    for pt in map.points {
        require_between(usize::from(pt.n), (1, MAX_WORKSPACE_POINTS), "map.points.n")?;
        if !seen.insert(pt.n) {
            return Err(RuntimeError::InvalidParams(format!(
                "map.points number {} is used twice",
                pt.n
            )));
        }
        if let Some((tx, ty)) = pt.to {
            if tx < pt.x || ty < pt.y {
                return Err(RuntimeError::InvalidParams(
                    "map.points.to must not be before x or y".into(),
                ));
            }
        }
        points.push(WorkspacePoint {
            n: pt.n,
            map_id: clean_req(pt.map_id, "map.points.map_id")?,
            x: pt.x,
            y: pt.y,
            to: pt.to,
            entity: clean_entity_opt(pt.entity, "map.points.entity")?,
        });
    }
    Ok(WorkspaceMap {
        map_id: clean_req(map.map_id, "map.map_id")?,
        name: clean_req(map.name, "map.name")?,
        picked: clean_entity_opt(map.picked, "map.picked")?,
        points,
    })
}
