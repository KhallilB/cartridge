//! `change_preview`: records before and after some edits, worked out by the code that saves them.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::runtime::edit_reasons::{listed_names, read_values, record_names, refuse, Listed};
use crate::runtime::entities::{
    collect_records, fields_schema, merge_edits, read_matched_revision, reject_overlapping_patches,
    settle_kinds, validate_rev, why_not_editable, AdapterCatalog, EntityEditItem, MatchedRevision,
    MAX_ENTITY_BATCH_EDITS, OVERLAPS,
};
use crate::runtime::names::RecordNames;
use crate::runtime::registry::{
    add, parse, require_non_empty, to_json, CommandRegistry, RiskLevel, RuntimeError,
};
use crate::runtime::staged_edits::{read_after, read_views, stage_each, Staged};
use crate::runtime::writer::apply_patches;
use crate::sdk::{
    BytePatch, EntityId, EntitySchema, OutcomeNote, PlatformAdapter, RecordView, StagedEdit,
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
    /// What the record list calls it, before the change.
    pub label: Option<String>,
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
        "Show records before and after some edits, with notes and the reason for any edit that can't be made. Give a record no edits to see it as it is. This changes nothing, so use it before suggesting with entity_propose or entity_batch_propose.",
        RiskLevel::ReadOnly,
        json!({
            "type": "object", "additionalProperties": false,
            "required": ["project_id", "edits"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "rev": {"type": "integer", "minimum": 0},
                "edits": {"type": "array", "minItems": 1, "maxItems": MAX_ENTITY_BATCH_EDITS, "items": {"type": "object", "additionalProperties": false, "required": ["schema_id", "entity_id", "fields"], "properties": {"schema_id": {"type": "string", "minLength": 1}, "entity_id": {"type": "string", "minLength": 1}, "fields": fields_schema(0)}}}
            }
        }),
        move |p, c| {
            let (platform, catalog) = (Arc::clone(&platform), catalog.clone());
            async move {
                let r: ChangePreviewParams = parse(p)?;
                require_non_empty(&r.project_id, "project_id")?;
                validate_rev(r.rev)?;
                let edits = merge_edits(r.edits, true)?;
                let game =
                    read_matched_revision(&c.writer, &*platform, &catalog, &r.project_id, r.rev)
                        .await?;
                let edits = settle_kinds(&*game.adapter, edits)?;
                to_json(&ChangePreviewResponse {
                    project_id: r.project_id,
                    rev: game.rev,
                    records: preview_records(game, &edits)?,
                })
            }
        },
    )
}

fn preview_records(
    mut game: MatchedRevision,
    edits: &[EntityEditItem],
) -> Result<Vec<RecordPreview>, RuntimeError> {
    let adapter = Arc::clone(&game.adapter);
    let schemas = adapter.schemas();
    let ids: Vec<EntityId> = edits.iter().map(|e| e.entity_id.as_str().into()).collect();
    let views = read_views(&*adapter, &game.rom, edits, &ids, Some(game.base()));
    let mut names = RecordNames::new(&*adapter, &game.rom);
    let before = collect_records(views.zip(edits).map(|(view, edit)| {
        view?.map(|view| names.tell_apart(view)).map_err(|error| {
            let error = error.in_record(&StagedEdit {
                schema_id: edit.schema_id.clone(),
                id: edit.entity_id.as_str().into(),
                changes: BTreeMap::new(),
            });
            refuse(error, schemas, &edit.schema_id)
        })
    }))?;

    let read = edits.iter().zip(&before);
    let read: Vec<_> = read
        .map(|(edit, view)| read_values(edit, schemas, Some(view)))
        .collect();
    let mut staged = stage(&game, &read)?;
    let kinds = edits.iter().map(|edit| &*edit.schema_id);
    let listed = listed_names(&*adapter, &game.rom, kinds);
    refuse_overlaps(&mut staged, &before, schemas, &listed);
    let patches: Vec<BytePatch> = staged.iter().flatten().flatten().cloned().collect();
    if !patches.is_empty() {
        // Patched in place: copying the game would cost time on every keystroke.
        apply_patches(&mut game.rom, &patches)?;
    }

    // Read only now, so each record shows what every edit did to it.
    let mut names = RecordNames::new(&*adapter, &game.rom);
    let after = read_views(&*adapter, &game.rom, edits, &ids, Some(game.base()))
        .zip(staged)
        .zip(read.iter().zip(&before))
        .map(|((view, staged), (edit, before))| {
            let view = view?;
            let after = staged.and_then(|_| {
                let edit = edit.as_ref().map_err(Clone::clone)?;
                read_after(view, edit, Some(before), schemas)
            });
            Ok(after.map(|view| names.tell_apart(view)))
        })
        .collect::<Result<Vec<Result<RecordView, String>>, RuntimeError>>()?;

    let changes: Vec<_> = before
        .iter()
        .zip(&after)
        .filter_map(|(before, after)| Some((&before.record, &after.as_ref().ok()?.record)))
        .collect();
    let mut notes = adapter.notes_for_each(&game.rom, &changes).into_iter();

    let previews = edits.iter().zip(ids).zip(before).zip(after);
    collect_records(previews.map(|(((edit, entity_id), before), after)| {
        let (after, error) = match after {
            Ok(view) => (Some(view), None),
            Err(why) => (None, Some(why)),
        };
        Ok(RecordPreview {
            schema_id: edit.schema_id.clone(),
            label: listed
                .get(&edit.schema_id)
                .and_then(|names| names.get(&entity_id))
                .cloned(),
            entity_id,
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

/// Stages every edit from the previewed version. A record with no edits has no patches.
fn stage(
    game: &MatchedRevision,
    edits: &[Result<StagedEdit, String>],
) -> Result<Vec<Staged>, RuntimeError> {
    let has_edits = |edit: &StagedEdit| !edit.changes.is_empty();
    let changed = edits.iter().flatten().filter(|edit| has_edits(edit));
    let changed: Vec<StagedEdit> = changed.cloned().collect();
    let results = match why_not_editable(&game.capabilities) {
        _ if changed.is_empty() => Vec::new(),
        Some(why) => vec![Err(format!("These records can't be changed: {why}")); changed.len()],
        None => stage_each(game, &changed)?,
    };
    let mut results = results.into_iter();
    let for_record = |edit: &Result<StagedEdit, String>| {
        let result = has_edits(edit.as_ref().map_err(Clone::clone)?).then(|| results.next());
        result.flatten().unwrap_or_else(|| Ok(Vec::new()))
    };
    Ok(edits.iter().map(for_record).collect())
}

/// Saving refuses the whole set if any patches overlap, so every record involved gets the reason.
fn refuse_overlaps(
    staged: &mut [Staged],
    records: &[RecordView],
    schemas: &[EntitySchema],
    listed: &Listed,
) {
    for own in staged.iter_mut() {
        if matches!(own, Ok(patches) if reject_overlapping_patches(patches).is_err()) {
            *own = Err(OVERLAPS.into());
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
    let views = records.iter();
    let names = record_names(
        schemas,
        listed,
        views.map(|v| (&*v.record.schema_id, v.record.id.as_str(), Some(v))),
    );
    let clashes: Vec<Option<&String>> = (0..)
        .zip(staged.iter())
        .map(|(i, one)| {
            let mut others = (0..).zip(staged.iter().zip(&names));
            let (_, (_, other)) = others.find(|(j, (other, _))| i != *j && clash(one, other))?;
            Some(other)
        })
        .collect();
    for (own, clash) in staged.iter_mut().zip(clashes) {
        if let Some(name) = clash {
            *own = Err(format!(
                "This changes the same part of the game as {name}. Keep only one of them."
            ));
        }
    }
}

#[cfg(test)]
#[path = "preview_tests.rs"]
pub(crate) mod preview_tests;

#[cfg(test)]
#[path = "preview_retail_tests.rs"]
mod preview_retail_tests;
