//! Combines what the resources of one bundle write, and follows records whose ids are positions.

use std::collections::BTreeMap;
use std::ops::Range;

use crate::runtime::entities::reject_overlapping_patches;
use crate::sdk::{AdapterError, AuthoringMutation, BytePatch, EntityId, FieldValue, GameAdapter};

/// Values a resource asked for, to check that no later one undoes them.
pub(super) struct AskedRecord {
    schema_id: String,
    id: EntityId,
    fields: BTreeMap<String, FieldValue>,
    /// Values asked for that the record doesn't show, so only a second request can tell.
    unseen: BTreeMap<String, FieldValue>,
}

impl AskedRecord {
    fn is_set_again(&self, mutation: Option<&AuthoringMutation>) -> bool {
        let Some(AuthoringMutation::Update {
            schema_id,
            id,
            changes,
        }) = mutation
        else {
            return false;
        };
        let mut unseen = self.unseen.iter();
        (schema_id, id) == (&self.schema_id, &self.id)
            && unseen.any(|(name, value)| changes.get(name).is_some_and(|now| now != value))
    }
}

/// Which later writes may touch the same bytes.
pub(super) enum Overwritable {
    /// None: only the resource itself knows what these bytes mean.
    No,
    /// Lists of records share counts, and give back room that anything later may take.
    ByRecords(Option<AskedRecord>),
}

pub(super) struct Written {
    resource_ref: String,
    patches: Vec<BytePatch>,
    overwritable: Overwritable,
}

/// Why a resource can't follow the ones before it.
pub(super) enum Clash {
    SameBytes,
    /// The earlier resource whose change would be lost.
    Undoes(String),
}

/// What a bundle has written so far, in order.
#[derive(Default)]
pub(super) struct Writes {
    all: Vec<Written>,
    deleted: Vec<(String, EntityId)>,
}

fn span(patch: &BytePatch) -> Range<usize> {
    patch.offset..patch.offset.saturating_add(patch.bytes.len())
}

fn overlap(a: &[BytePatch], b: &[BytePatch]) -> bool {
    let hits = |a: &Range<usize>, b: Range<usize>| a.start < b.end && b.start < a.end;
    a.iter()
        .map(span)
        .any(|a| b.iter().any(|b| hits(&a, span(b))))
}

impl Writes {
    /// Where a record that had `id` before the bundle is now, or `None` once it is deleted.
    pub(super) fn current_id(
        &self,
        adapter: &dyn GameAdapter,
        schema_id: &str,
        id: &EntityId,
    ) -> Option<EntityId> {
        self.deleted
            .iter()
            .try_fold(id.clone(), |id, (schema, gone)| {
                adapter.id_after_delete((schema, gone), (schema_id, &id))
            })
    }

    /// Each deleted record, by the id it had when it went.
    pub(super) fn deleted(&self) -> &[(String, EntityId)] {
        &self.deleted
    }

    /// `after` is the game with this resource's `patches` in it.
    pub(super) fn check(
        &self,
        adapter: &dyn GameAdapter,
        after: &[u8],
        patches: &[BytePatch],
        mutation: Option<&AuthoringMutation>,
    ) -> Result<(), Clash> {
        if reject_overlapping_patches(patches).is_err() {
            return Err(Clash::SameBytes);
        }
        let deleted = match mutation {
            Some(AuthoringMutation::Delete { schema_id, id }) => Some((schema_id.as_str(), id)),
            _ => None,
        };
        // Patches leave out bytes that are already right, so they can't show every clash.
        let mut touches_records = mutation.is_some();
        for earlier in self.all.iter().filter(|w| overlap(&w.patches, patches)) {
            if matches!(earlier.overwritable, Overwritable::No) {
                return Err(Clash::SameBytes);
            }
            touches_records = true;
        }
        if !touches_records {
            return Ok(());
        }
        for earlier in &self.all {
            let Overwritable::ByRecords(Some(asked)) = &earlier.overwritable else {
                continue;
            };
            let id = match deleted {
                Some(gone) => adapter.id_after_delete(gone, (&asked.schema_id, &asked.id)),
                None => Some(asked.id.clone()),
            };
            let read = |id| adapter.read_entity(after, &asked.schema_id, &id).ok();
            let holds = id.and_then(read).is_some_and(|record| {
                let mut asked = asked.fields.iter();
                asked.all(|(name, value)| record.fields.get(name) == Some(value))
            });
            if !holds || asked.is_set_again(mutation) {
                return Err(Clash::Undoes(earlier.resource_ref.clone()));
            }
        }
        Ok(())
    }

    /// Call it once `check` passes. `id` is what the adapter resolved the record to.
    pub(super) fn add(
        &mut self,
        adapter: &dyn GameAdapter,
        after: &[u8],
        resource_ref: &str,
        patches: Vec<BytePatch>,
        mutation: Option<&AuthoringMutation>,
        id: &str,
    ) {
        let asked = |schema_id: &String, fields: &BTreeMap<String, FieldValue>| {
            let id = EntityId::from(id);
            let Ok(record) = adapter.read_entity(after, schema_id, &id) else {
                return Overwritable::No;
            };
            let shown = |name: &String| record.fields.contains_key(name);
            let unseen = fields.iter().filter(|(name, _)| !shown(name));
            let unseen = unseen.map(|(name, value)| (name.clone(), value.clone()));
            let unseen = unseen.collect();
            let held = record.fields.into_iter();
            Overwritable::ByRecords(Some(AskedRecord {
                schema_id: schema_id.clone(),
                id,
                fields: held.filter(|(name, _)| fields.contains_key(name)).collect(),
                unseen,
            }))
        };
        let overwritable = match mutation {
            Some(AuthoringMutation::Create {
                schema_id, fields, ..
            }) => asked(schema_id, fields),
            Some(AuthoringMutation::Update {
                schema_id, changes, ..
            }) => asked(schema_id, changes),
            Some(AuthoringMutation::Delete { schema_id, id }) => {
                self.follow_delete(adapter, schema_id, id);
                Overwritable::ByRecords(None)
            }
            _ => Overwritable::No,
        };
        self.all.push(Written {
            resource_ref: resource_ref.to_owned(),
            patches,
            overwritable,
        });
    }

    fn follow_delete(&mut self, adapter: &dyn GameAdapter, schema_id: &str, id: &EntityId) {
        for written in &mut self.all {
            if let Overwritable::ByRecords(Some(asked)) = &mut written.overwritable {
                let gone = (schema_id, id);
                let moved = adapter.id_after_delete(gone, (&asked.schema_id, &asked.id));
                asked.id = moved.unwrap_or_else(|| asked.id.clone());
            }
        }
        self.deleted.push((schema_id.to_owned(), id.clone()));
    }

    /// One patch for each stretch the bundle leaves different, so nothing it took back is kept.
    pub(super) fn merged(&self, before: &[u8], after: &[u8]) -> Vec<BytePatch> {
        let patches = self.all.iter().flat_map(|written| &written.patches);
        let mut spans: Vec<Range<usize>> = patches.map(span).collect();
        spans.sort_by_key(|span| (span.start, span.end));
        let mut merged: Vec<Range<usize>> = Vec::with_capacity(spans.len());
        for span in spans {
            match merged.last_mut() {
                Some(last) if span.start < last.end => last.end = last.end.max(span.end),
                _ => merged.push(span),
            }
        }
        let changed = merged.into_iter().filter_map(|span| {
            let bytes = after.get(span.clone())?;
            (before.get(span.clone()) != Some(bytes)).then(|| BytePatch {
                offset: span.start,
                bytes: bytes.to_vec(),
            })
        });
        changed.collect()
    }
}

/// Whether a record with this id was in the game before the bundle. Only "no such record" is a no.
pub(super) fn was_there(
    adapter: &dyn GameAdapter,
    rom: &[u8],
    schema_id: &str,
    id: &EntityId,
) -> Result<(), AdapterError> {
    match adapter.read_entity(rom, schema_id, id) {
        Err(error @ AdapterError::UnknownEntity { .. }) => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
#[path = "authoring_merge_tests.rs"]
mod tests;
