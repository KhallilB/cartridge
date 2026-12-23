//! `change_preview`: records before and after some edits, worked out by the code that saves them.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::runtime::edit_reasons::{
    listed_names, plain_reason, read_values, record_names, refuse, Listed,
};
use crate::runtime::entities::{
    collect_records, map_adapter_error, merge_edits, read_matched_revision,
    reject_overlapping_patches, validate_rev, why_not_editable, AdapterCatalog, EntityEditItem,
    MatchedRevision, CHANGES_NOTHING, MAX_ENTITY_BATCH_EDITS, OVERLAPS, VALUE_SHAPE,
};
use crate::runtime::registry::{
    add, parse, require_non_empty, to_json, CommandRegistry, RiskLevel, RuntimeError,
};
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
                "edits": {"type": "array", "minItems": 1, "maxItems": MAX_ENTITY_BATCH_EDITS, "items": {"type": "object", "additionalProperties": false, "required": ["schema_id", "entity_id", "fields"], "properties": {"schema_id": {"type": "string", "minLength": 1}, "entity_id": {"type": "string", "minLength": 1}, "fields": {"type": "object", "description": VALUE_SHAPE}}}}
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
                    read_matched_revision(&c.writer, &*platform, &catalog, &r.project_id, r.rev)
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
    edits: &[EntityEditItem],
) -> Result<Vec<RecordPreview>, RuntimeError> {
    let adapter = Arc::clone(&game.adapter);
    let schemas = adapter.schemas();
    let ids: Vec<EntityId> = edits.iter().map(|e| e.entity_id.as_str().into()).collect();
    let views = read_views(&*adapter, &game.rom, edits, &ids);
    let before = collect_records(views.zip(edits).map(|(view, edit)| {
        view?.map_err(|error| {
            let error = error.in_record(&StagedEdit {
                schema_id: edit.schema_id.clone(),
                id: edit.entity_id.as_str().into(),
                changes: BTreeMap::new(),
            });
            refuse(error, schemas, &edit.schema_id)
        })
    }))?;

    let read = edits.iter().zip(&before);
    let read = read.map(|(edit, view)| read_values(edit, schemas, || Some(view.clone())));
    let mut staged = stage(&game, read.collect())?;
    let kinds = edits.iter().map(|edit| &*edit.schema_id);
    let listed = listed_names(&*adapter, &game.rom, kinds);
    refuse_overlaps(&mut staged, &before, schemas, &listed);
    let patches: Vec<BytePatch> = staged.iter().flatten().flatten().cloned().collect();
    if !patches.is_empty() {
        // Patched in place: copying the game would cost time on every keystroke.
        apply_patches(&mut game.rom, &patches)?;
    }

    // Read only now, so each record shows what every edit did to it.
    let after = read_views(&*adapter, &game.rom, edits, &ids)
        .zip(staged)
        .zip(edits)
        .map(|((view, staged), edit)| {
            let view = view?.map_err(|error| {
                let why = plain_reason(&error, schemas, &edit.schema_id);
                format!("Can't read this record after the change: {why}")
            });
            Ok(staged.and(view))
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

/// One view for each edit, whose ids are `ids`. Neighbours of one kind share their setup.
/// The outer error means the adapter gave too few or too many views.
fn read_views<'a>(
    adapter: &'a dyn GameAdapter,
    rom: &'a [u8],
    edits: &'a [EntityEditItem],
    ids: &'a [EntityId],
) -> impl Iterator<Item = Result<Result<RecordView, AdapterError>, RuntimeError>> + 'a {
    let mut rest = ids;
    edits
        .chunk_by(|a, b| a.schema_id == b.schema_id)
        .filter_map(move |group| {
            let (ids, others) = rest.split_at_checked(group.len())?;
            rest = others;
            let mut views = adapter.view_entities(rom, &group.first()?.schema_id, ids);
            Some((1..=ids.len()).map(move |nth| {
                let view = views.next();
                let too_many = nth == ids.len() && views.next().is_some();
                view.filter(|_| !too_many).ok_or_else(miscounted)
            }))
        })
        .flatten()
}

fn miscounted() -> RuntimeError {
    RuntimeError::Internal("the game adapter did not answer for every record".into())
}

/// Stages every edit from the previewed version. A record with no edits has no patches.
fn stage(
    game: &MatchedRevision,
    edits: Vec<Result<StagedEdit, String>>,
) -> Result<Vec<Staged>, RuntimeError> {
    let has_edits = |edit: &StagedEdit| !edit.changes.is_empty();
    let readable = edits.iter().flatten();
    let changed: Vec<StagedEdit> = readable.filter(|e| has_edits(e)).cloned().collect();
    let results = stage_changed(game, &changed)?;
    if results.len() != changed.len() {
        return Err(miscounted());
    }
    let mut results = results.into_iter();
    let for_record = |edit: Result<StagedEdit, String>| {
        let result = has_edits(&edit?).then(|| results.next()).flatten();
        result.unwrap_or_else(|| Ok(Vec::new()))
    };
    Ok(edits.into_iter().map(for_record).collect())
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
        .map_err(map_adapter_error)?;
    let results = results.into_iter().zip(changed).map(|(patches, edit)| {
        let schemas = game.adapter.schemas();
        let patches = patches.map_err(|e| plain_reason(&e, schemas, &edit.schema_id))?;
        check_patches(game.rom.len(), &patches)
            .map_err(|_| "This change doesn't fit in the game file".to_owned())?;
        Ok(patches)
    });
    let mut results: Vec<Staged> = results.collect();
    // Saving refuses edits that add up to nothing.
    if results.iter().flatten().flatten().next().is_none() {
        for unchanged in results.iter_mut().filter(|r| r.is_ok()) {
            *unchanged = Err(CHANGES_NOTHING.into());
        }
    }
    Ok(results)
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
