//! `change_preview`: records before and after some edits, worked out by the code that saves them.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::runtime::entities::{
    collect_records, map_adapter_error, merge_edits, read_matched_revision,
    reject_overlapping_patches, require_non_empty, validate_rev, why_not_editable, AdapterCatalog,
    EntityEditItem, MatchedRevision, MAX_ENTITY_BATCH_EDITS,
};
use crate::runtime::registry::{add, parse, to_json, CommandRegistry, RiskLevel, RuntimeError};
use crate::runtime::writer::{apply_patches, check_patches};
use crate::sdk::{
    AdapterError, BytePatch, EntityId, EntitySchema, GameAdapter, OutcomeNote, PlatformAdapter,
    RecordView, StagedEdit,
};

const COMMAND: &str = "change_preview";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangePreviewResponse {
    pub project_id: String,
    pub rev: i64,
    /// One per record, in the order first asked for.
    pub records: Vec<RecordPreview>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordPreview {
    pub schema_id: String,
    pub entity_id: EntityId,
    pub before: RecordView,
    /// Missing exactly when `error` says why.
    pub after: Option<RecordView>,
    pub notes: Vec<OutcomeNote>,
    pub error: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangePreviewParams {
    project_id: String,
    rev: Option<i64>,
    edits: Vec<EntityEditItem>,
}

pub(super) fn register_preview_command(
    reg: &mut CommandRegistry,
    platform: Arc<dyn PlatformAdapter>,
    catalog: AdapterCatalog,
) -> Result<(), RuntimeError> {
    add(
        reg,
        COMMAND,
        "Show records before and after some edits, with notes and the reason for any edit that can't be made. Saves nothing. Leave fields empty to see a record as it is",
        RiskLevel::ReadOnly,
        json!({
            "type": "object", "additionalProperties": false,
            "required": ["project_id", "edits"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "rev": {"type": "integer", "minimum": 0},
                "edits": {"type": "array", "minItems": 1, "maxItems": MAX_ENTITY_BATCH_EDITS, "items": {"type": "object", "additionalProperties": false, "required": ["schema_id", "entity_id", "fields"], "properties": {"schema_id": {"type": "string", "minLength": 1}, "entity_id": {"type": "string", "minLength": 1}, "fields": {"type": "object"}}}}
            }
        }),
        move |p, c| {
            let (platform, catalog) = (Arc::clone(&platform), catalog.clone());
            async move {
                let r: ChangePreviewParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                validate_rev(r.rev)?;
                if !(1..=MAX_ENTITY_BATCH_EDITS).contains(&r.edits.len()) {
                    return Err(RuntimeError::InvalidParams(format!(
                        "edits must hold 1..={MAX_ENTITY_BATCH_EDITS} items"
                    )));
                }
                let edits = merge_edits(r.edits, true)?;
                let game =
                    read_matched_revision(COMMAND, &c, &*platform, &catalog, &r.project_id, r.rev)
                        .await?;
                to_json(&ChangePreviewResponse {
                    project_id: r.project_id,
                    rev: game.rev,
                    records: preview_records(game, &edits)?,
                })
            }
        },
    )
}

/// One record's patches, or why its edit can't be made.
type Staged = Result<Vec<BytePatch>, String>;

fn preview_records(
    mut game: MatchedRevision,
    edits: &[StagedEdit],
) -> Result<Vec<RecordPreview>, RuntimeError> {
    let adapter = Arc::clone(&game.adapter);
    let ids: Vec<EntityId> = edits.iter().map(|e| e.id.clone()).collect();
    let views = read_views(&*adapter, &game.rom, edits, &ids);
    let before = collect_records(
        views
            .zip(edits)
            .map(|(view, edit)| view.map_err(|e| map_adapter_error(COMMAND, e.in_record(edit)))),
    )?;

    let mut staged = stage(&game, edits)?;
    refuse_overlaps(&mut staged, edits, adapter.schemas());
    let patches: Vec<BytePatch> = staged.iter().flatten().flatten().cloned().collect();
    if !patches.is_empty() {
        // Patched in place: copying the game would cost time on every keystroke.
        apply_patches(&mut game.rom, &patches)?;
    }

    // Read only now, so each record shows what every edit did to it.
    let after: Vec<Result<RecordView, String>> = read_views(&*adapter, &game.rom, edits, &ids)
        .zip(staged)
        .map(|(view, staged)| {
            staged?;
            view.map_err(|e| {
                let why = plain_reason(&e, None);
                format!("Can't read this record after the change: {why}")
            })
        })
        .collect();

    let changes: Vec<_> = before
        .iter()
        .zip(&after)
        .filter_map(|(before, after)| Some((&before.record, &after.as_ref().ok()?.record)))
        .collect();
    let mut notes = adapter.notes_for_each(&game.rom, &changes).into_iter();

    let previews = edits.iter().zip(before).zip(after);
    collect_records(previews.map(|((edit, before), after)| {
        let (after, error) = match after {
            Ok(view) => (Some(view), None),
            Err(why) => (None, Some(why)),
        };
        Ok(RecordPreview {
            schema_id: edit.schema_id.clone(),
            entity_id: edit.id.clone(),
            before,
            notes: after
                .as_ref()
                .and_then(|_| notes.next())
                .unwrap_or_default(),
            after,
            error,
        })
    }))
}

/// Views in the order of `edits`, whose ids are `ids`. Neighbours of one kind share their setup.
fn read_views<'a>(
    adapter: &'a dyn GameAdapter,
    rom: &'a [u8],
    edits: &'a [StagedEdit],
    ids: &'a [EntityId],
) -> impl Iterator<Item = Result<RecordView, AdapterError>> + 'a {
    let mut rest = ids;
    edits
        .chunk_by(|a, b| a.schema_id == b.schema_id)
        .filter_map(move |group| {
            let (ids, others) = rest.split_at_checked(group.len())?;
            rest = others;
            Some(adapter.view_entities(rom, &group.first()?.schema_id, ids))
        })
        .flatten()
}

/// Stages every edit from the previewed version. A record with no edits has no patches.
fn stage(game: &MatchedRevision, edits: &[StagedEdit]) -> Result<Vec<Staged>, RuntimeError> {
    let has_edits = |edit: &StagedEdit| !edit.changes.is_empty();
    let changed: Vec<StagedEdit> = edits.iter().filter(|e| has_edits(e)).cloned().collect();
    let results = stage_changed(game, &changed)?;
    if results.len() != changed.len() {
        return Err(RuntimeError::Internal(
            "the game adapter did not answer for every edit".into(),
        ));
    }
    let mut results = results.into_iter();
    let for_record = |edit| has_edits(edit).then(|| results.next()).flatten();
    Ok(edits
        .iter()
        .map(for_record)
        .map(|result| result.unwrap_or_else(|| Ok(Vec::new())))
        .collect())
}

fn stage_changed(
    game: &MatchedRevision,
    changed: &[StagedEdit],
) -> Result<Vec<Staged>, RuntimeError> {
    if changed.is_empty() {
        return Ok(Vec::new());
    }
    if let Some(why) = why_not_editable(&game.capabilities) {
        let refused = Err(format!("These records can't be changed: {why}"));
        return Ok(vec![refused; changed.len()]);
    }
    let results = game
        .adapter
        .stage_each_with_base(&game.rom, changed, Some(game.base()))
        .map_err(|e| map_adapter_error(COMMAND, e))?;
    let results = results.into_iter().zip(changed).map(|(patches, edit)| {
        let patches = patches.map_err(|e| {
            let mut schemas = game.adapter.schemas().iter();
            plain_reason(&e, schemas.find(|s| s.id == edit.schema_id))
        })?;
        check_patches(game.rom.len(), &patches)
            .map_err(|_| "This change doesn't fit in the game file".to_owned())?;
        Ok(patches)
    });
    let mut results: Vec<Staged> = results.collect();
    // Saving refuses edits that add up to nothing.
    if results.iter().flatten().flatten().next().is_none() {
        for unchanged in results.iter_mut().filter(|r| r.is_ok()) {
            *unchanged = Err("This changes nothing".into());
        }
    }
    Ok(results)
}

/// Saving refuses the whole set if any patches overlap, so every record involved gets the reason.
fn refuse_overlaps(staged: &mut [Staged], edits: &[StagedEdit], schemas: &[EntitySchema]) {
    for own in staged.iter_mut() {
        if matches!(own, Ok(patches) if reject_overlapping_patches(patches).is_err()) {
            *own = Err(
                "Two of these values change the same part of the game. Keep only one of them."
                    .into(),
            );
        }
    }
    let all: Vec<BytePatch> = staged.iter().flatten().flatten().cloned().collect();
    if reject_overlapping_patches(&all).is_ok() {
        return;
    }
    let clash = |a: &Staged, b: &Staged| match (a, b) {
        (Ok(a), Ok(b)) => reject_overlapping_patches(&[&a[..], b].concat()).is_err(),
        _ => false,
    };
    let clashes: Vec<Option<&StagedEdit>> = (0..)
        .zip(staged.iter())
        .map(|(i, one)| {
            let mut others = (0..).zip(staged.iter().zip(edits));
            let (_, (_, other)) = others.find(|(j, (other, _))| i != *j && clash(one, other))?;
            Some(other)
        })
        .collect();
    for (own, clash) in staged.iter_mut().zip(clashes) {
        if let Some(other) = clash {
            let schema = schemas.iter().find(|s| s.id == other.schema_id);
            *own = Err(format!(
                "This changes the same part of the game as {} {}. Keep only one of them.",
                schema.map_or(other.schema_id.as_str(), |s| &s.label),
                other.id
            ));
        }
    }
}

/// An adapter's error for the person making the edit, with the field's label instead of its name.
fn plain_reason(error: &AdapterError, schema: Option<&EntitySchema>) -> String {
    let label = |field: &str| {
        let mut fields = schema.iter().flat_map(|s| &s.fields);
        let known = fields.find(|f| f.name == field);
        known.map_or_else(|| field.to_owned(), |f| f.label.clone())
    };
    match error {
        AdapterError::InRecord { source, .. } => plain_reason(source, schema),
        AdapterError::ConstraintViolation { field, message } if field == "*" => message.clone(),
        AdapterError::ConstraintViolation { field, message } => {
            format!("{}: {message}", label(field))
        }
        AdapterError::TypeMismatch { field, expected } => {
            format!("{}: needs a {expected} value", label(field))
        }
        AdapterError::UnknownField { field, .. } => {
            format!("This record has no field called '{field}'")
        }
        AdapterError::OutOfBounds { .. } => "This goes past the end of the game file".into(),
        AdapterError::CodecError(message) => message.clone(),
        AdapterError::UnsupportedCapability { diagnostic, .. } => diagnostic.message.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
#[path = "preview_tests.rs"]
pub(crate) mod preview_tests;

#[cfg(test)]
#[path = "preview_retail_tests.rs"]
mod preview_retail_tests;
