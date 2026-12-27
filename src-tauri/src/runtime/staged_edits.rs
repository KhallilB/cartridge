//! Checks edits to records the same way for a preview and for a suggestion.

use crate::runtime::edit_reasons::{
    check_limits_after, edited_names, overlap_reason, plain_reason, read_values,
};
use crate::runtime::entities::{
    map_adapter_error, match_adapter, read_matched_revision, reject_overlapping_patches,
    why_not_editable, AdapterCatalog, EntityEditItem, MatchedRevision, OVERLAPS,
};
use crate::runtime::registry::RuntimeError;
use crate::runtime::writer::{apply_patches, check_patches, ProjectWriter};
use crate::sdk::{
    AdapterError, BaseProvenance, BytePatch, EntityId, EntitySchema, GameAdapter, PlatformAdapter,
    RecordView, StagedEdit,
};

pub(super) const CHANGES_NOTHING: &str = "This changes nothing";

/// One record's patches, or why its edit can't be made.
pub(super) type Staged = Result<Vec<BytePatch>, String>;

/// Adapters also write a value that is already there, so the bytes decide.
pub(super) fn changes_nothing(rom: &[u8], patches: &[BytePatch]) -> bool {
    patches.iter().all(|patch| {
        let end = patch.offset.checked_add(patch.bytes.len());
        end.and_then(|end| rom.get(patch.offset..end)) == Some(&patch.bytes)
    })
}

/// One view for each edit, whose ids are `ids`. Neighbours of one kind share their setup.
/// The outer error means the adapter gave too few or too many views.
pub(super) fn read_views<'a>(
    adapter: &'a dyn GameAdapter,
    rom: &'a [u8],
    edits: &'a [EntityEditItem],
    ids: &'a [EntityId],
    base: Option<BaseProvenance<'a>>,
) -> impl Iterator<Item = Result<Result<RecordView, AdapterError>, RuntimeError>> + 'a {
    let mut rest = ids;
    edits
        .chunk_by(|a, b| a.schema_id == b.schema_id)
        .filter_map(move |group| {
            let (ids, others) = rest.split_at_checked(group.len())?;
            rest = others;
            let mut views =
                adapter.view_entities_with_base(rom, &group.first()?.schema_id, ids, base);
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

/// Each edit's patches, made on their own. Every edit needs at least one value.
pub(super) fn stage_each(
    game: &MatchedRevision,
    edits: &[StagedEdit],
) -> Result<Vec<Staged>, RuntimeError> {
    let results = game
        .adapter
        .stage_each_with_base(&game.rom, edits, Some(game.base()))
        .map_err(map_adapter_error)?;
    if results.len() != edits.len() {
        return Err(miscounted());
    }
    let schemas = game.adapter.schemas();
    let results = results.into_iter().zip(edits).map(|(patches, edit)| {
        let patches = patches.map_err(|e| plain_reason(&e, schemas, &edit.schema_id))?;
        check_patches(game.rom.len(), &patches)
            .map_err(|_| "This change doesn't fit in the game file".to_owned())?;
        if changes_nothing(&game.rom, &patches) {
            return Err(CHANGES_NOTHING.into());
        }
        Ok(patches)
    });
    Ok(results.collect())
}

/// `read` is the record once `edit` is in the game.
pub(super) fn read_after(
    read: Result<RecordView, AdapterError>,
    edit: &StagedEdit,
    before: Option<&RecordView>,
    schemas: &[EntitySchema],
) -> Result<RecordView, String> {
    let after = read.map_err(|error| {
        let why = plain_reason(&error, schemas, &edit.schema_id);
        format!("Can't read this record after the change: {why}")
    })?;
    check_limits_after(edit, before, &after, schemas)?;
    Ok(after)
}

/// Every saved version is matched again, so a change could take all the records away.
pub(super) fn refuse_unrecognised(
    platform: &dyn PlatformAdapter,
    catalog: &AdapterCatalog,
    patched: &[u8],
    base: BaseProvenance<'_>,
) -> Result<(), RuntimeError> {
    let after = match_adapter(platform, catalog, patched, base);
    if after.is_ok_and(|(_, _, can)| why_not_editable(&can).is_none()) {
        return Ok(());
    }
    Err(RuntimeError::EditRefused(
        "After this, Cartridge couldn't read or change any of this game's records. Leave out the part that does it."
            .into(),
    ))
}

/// The version a suggestion is for, which has to be the latest unless `request_id` repeats one.
pub(super) async fn read_for_suggesting(
    writer: &ProjectWriter,
    platform: &dyn PlatformAdapter,
    catalog: &AdapterCatalog,
    (project_id, request_id, rev): (&str, &str, i64),
) -> Result<MatchedRevision, RuntimeError> {
    writer.check_version(project_id, request_id, rev).await?;
    let game = read_matched_revision(writer, platform, catalog, project_id, Some(rev)).await?;
    if let Some(why) = why_not_editable(&game.capabilities) {
        return Err(RuntimeError::ReadOnlyRecords(format!(
            "These records can't be changed: {why}"
        )));
    }
    Ok(game)
}

/// The edits to store and their patches, or the first reason a preview would show.
/// `say` gets which edit is refused and why.
pub(super) fn check_for_suggesting(
    game: &MatchedRevision,
    platform: &dyn PlatformAdapter,
    catalog: &AdapterCatalog,
    asked: &[EntityEditItem],
    say: impl Fn(usize, String) -> String,
) -> Result<(Vec<StagedEdit>, Vec<BytePatch>), RuntimeError> {
    let refuse = |nth: usize, why: String| RuntimeError::EditRefused(say(nth, why));
    let adapter = &*game.adapter;
    let schemas = adapter.schemas();
    let ids: Vec<EntityId> = asked.iter().map(|e| e.entity_id.as_str().into()).collect();

    let mut before = Vec::with_capacity(asked.len());
    for (view, edit) in read_views(adapter, &game.rom, asked, &ids, Some(game.base())).zip(asked) {
        before.push(match view? {
            Err(e @ (AdapterError::UnknownEntity { .. } | AdapterError::UnknownSchema(_))) => {
                let why = plain_reason(&e, schemas, &edit.schema_id);
                return Err(RuntimeError::EditRefused(why));
            }
            view => view.ok(),
        });
    }
    let read = asked.iter().zip(&before).enumerate();
    let read = read.map(|(nth, (edit, before))| {
        read_values(edit, schemas, before.as_ref()).map_err(|why| refuse(nth, why))
    });
    let edits = read.collect::<Result<Vec<_>, _>>()?;

    let staged = stage_each(game, &edits)?.into_iter().enumerate();
    let staged = staged.map(|(nth, patches)| patches.map_err(|why| refuse(nth, why)));
    let staged = staged.collect::<Result<Vec<_>, _>>()?;
    let overlap = |patches: &[BytePatch]| reject_overlapping_patches(patches).is_err();
    if let Some(nth) = staged.iter().position(|patches| overlap(patches)) {
        return Err(refuse(nth, OVERLAPS.into()));
    }
    let patches = staged.concat();
    if overlap(&patches) {
        let names = edited_names(adapter, &game.rom, asked);
        let why = overlap_reason(&staged, &names).unwrap_or_else(|| OVERLAPS.into());
        return Err(RuntimeError::EditRefused(why));
    }

    let mut patched = game.rom.clone();
    apply_patches(&mut patched, &patches)?;
    let after = read_views(adapter, &patched, asked, &ids, Some(game.base()));
    for (nth, ((view, edit), before)) in after.zip(&edits).zip(&before).enumerate() {
        read_after(view?, edit, before.as_ref(), schemas).map_err(|why| refuse(nth, why))?;
    }
    refuse_unrecognised(platform, catalog, &patched, game.base())?;
    Ok((edits, patches))
}

#[cfg(test)]
#[path = "staged_edits_tests.rs"]
mod staged_edits_tests;
