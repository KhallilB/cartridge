//! Names the typed fields behind a page of `rom_diff` byte hunks.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::runtime::edit_reasons::find_field;
use crate::runtime::entities::{AdapterCatalog, CatalogMatch};
use crate::runtime::names::RecordNames;
use crate::sdk::{
    AdapterError, BaseProvenance, ByteDiffHunk, EntityId, FieldDescriptor, FieldValue, GameAdapter,
    PlatformAdapter,
};

/// Maximum JSON bytes of named changes in one `rom_diff` call.
pub const MAX_FIELD_CHANGE_BYTES: usize = 32 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldChange {
    pub schema_id: String,
    pub entity_id: String,
    pub entity_label: String,
    pub field: String,
    pub field_label: String,
    pub offset: usize,
    /// `None` when the record has no such field in that version.
    pub before: Option<FieldValue>,
    pub after: Option<FieldValue>,
    /// What this version calls the value, when it has a name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByteRun {
    pub offset: usize,
    pub len: usize,
}

/// Covers only the hunks returned beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum FieldDiff {
    Available {
        changes: Vec<FieldChange>,
        /// Named changes left out to keep the response small.
        omitted: usize,
        /// Changed bytes that no named or omitted change explains.
        unnamed: Vec<ByteRun>,
    },
    Unavailable {
        reason: String,
    },
}

impl FieldDiff {
    pub fn unavailable(why: impl std::fmt::Display) -> Self {
        Self::Unavailable {
            reason: format!("field names are unavailable: {why}"),
        }
    }
}

/// Verifies each version once, then reads only the records the hunks touch.
pub fn name_changes(
    platform: &dyn PlatformAdapter,
    catalog: &AdapterCatalog,
    base: BaseProvenance<'_>,
    from: &[u8],
    to: &[u8],
    hunks: &[ByteDiffHunk],
) -> FieldDiff {
    if hunks.is_empty() {
        return FieldDiff::Available {
            changes: Vec::new(),
            omitted: 0,
            unnamed: Vec::new(),
        };
    }
    let verify = |rom| verified_adapter(platform, catalog, rom, base);
    let adapter = match (verify(from), verify(to)) {
        (Ok((adapter, before)), Ok((_, after))) if before == after => adapter,
        (Ok(_), Ok(_)) => return FieldDiff::unavailable("the versions match different games"),
        (Err(why), _) | (_, Err(why)) => return FieldDiff::unavailable(why),
    };
    changed_fields(adapter.as_ref(), from, to, hunks).unwrap_or_else(FieldDiff::unavailable)
}

fn verified_adapter(
    platform: &dyn PlatformAdapter,
    catalog: &AdapterCatalog,
    rom: &[u8],
    base: BaseProvenance<'_>,
) -> Result<(Arc<dyn GameAdapter>, String), String> {
    let header = platform.probe_header(rom).map_err(|e| e.to_string())?;
    match catalog.match_rom(&header, rom, Some(base)) {
        CatalogMatch::Matched {
            adapter,
            profile_id,
            ..
        } => Ok((adapter, profile_id)),
        CatalogMatch::Downgraded { reason } => Err(reason),
    }
}

#[derive(Default)]
struct TouchedRecord {
    label: String,
    /// Where each field was found, and whether those bytes hold its value.
    fields: BTreeMap<String, Vec<(Range<usize>, bool)>>,
}

fn changed_fields(
    adapter: &dyn GameAdapter,
    from: &[u8],
    to: &[u8],
    hunks: &[ByteDiffHunk],
) -> Result<FieldDiff, AdapterError> {
    let ranges: Vec<Range<usize>> = hunks
        .iter()
        .map(|h| {
            let len = h.base_bytes.len().max(h.new_bytes.len());
            h.offset..h.offset.saturating_add(len)
        })
        .collect();

    // Either version may hold a field the other lacks; the later version's label wins.
    let mut touched: BTreeMap<String, BTreeMap<EntityId, TouchedRecord>> = BTreeMap::new();
    for rom in [from, to] {
        for at in adapter.locate_fields(rom, &ranges)? {
            let records = touched.entry(at.schema_id).or_default();
            let record = records.entry(at.id).or_default();
            record.label = at.entity_label;
            let spans = record.fields.entry(at.field).or_default();
            spans.push((at.bytes, at.stored));
        }
    }

    let mut changes = BudgetedChanges::default();
    let mut explained: Vec<Range<usize>> = Vec::new();
    let mut names_before = RecordNames::new(adapter, from);
    let mut names_after = RecordNames::new(adapter, to);
    for (schema_id, records) in touched {
        let ids: Vec<EntityId> = records.keys().cloned().collect();
        let before = read_named_values(adapter, from, &schema_id, &ids, &mut names_before);
        let after = read_named_values(adapter, to, &schema_id, &ids, &mut names_after);
        for ((id, record), read) in records.into_iter().zip(before.zip(after)) {
            // One unreadable record leaves its own bytes unnamed, not the whole page.
            let (Some(mut before), Some(mut after)) = read else {
                continue;
            };
            let changed: Vec<Changed> = record
                .fields
                .into_iter()
                .map(|(field, spans)| Changed {
                    before: before.take(&field),
                    after: after.take(&field),
                    known: find_field(adapter.schemas(), &schema_id, &field),
                    field,
                    spans,
                })
                .filter(|c| c.before.0 != c.after.0)
                .collect();
            let mut told: Vec<Range<usize>> = changed
                .iter()
                .filter(|c| !c.is_internal())
                .flat_map(Changed::stored)
                .collect();
            told.sort_unstable_by_key(|s| s.start);
            for change in changed {
                let own: Vec<Range<usize>> = change.stored().collect();
                if change.is_internal() && !own.is_empty() && subtract(&own, &told).is_empty() {
                    continue;
                }
                let Changed {
                    field,
                    known,
                    spans,
                    before: (before, before_name),
                    after: (after, after_name),
                } = change;
                changes.add(FieldChange {
                    schema_id: schema_id.clone(),
                    entity_id: id.0.clone(),
                    entity_label: record.label.clone(),
                    field_label: known.map_or_else(|| field.clone(), |f| f.label.clone()),
                    field,
                    offset: spans.iter().map(|(s, _)| s.start).min().unwrap_or_default(),
                    before,
                    after,
                    before_name,
                    after_name,
                })?;
                explained.extend(own);
            }
        }
    }
    explained.sort_unstable_by_key(|s| s.start);
    let (changes, omitted) = changes.finish();
    Ok(FieldDiff::Available {
        changes,
        omitted,
        unnamed: subtract(&ranges, &explained),
    })
}

pub(super) type NamedValue = (Option<FieldValue>, Option<String>);

/// One value that differs between the versions.
struct Changed<'a> {
    field: String,
    known: Option<&'a FieldDescriptor>,
    spans: Vec<(Range<usize>, bool)>,
    before: NamedValue,
    after: NamedValue,
}

impl Changed<'_> {
    /// A read-only number nobody edits, which can hold the bytes of other values.
    fn is_internal(&self) -> bool {
        self.known
            .is_some_and(|f| f.constraints.readonly && f.display.technical)
    }

    fn stored(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.spans.iter().filter(|s| s.1).map(|s| s.0.clone())
    }
}

/// A record's values, and the names of those that have one.
pub(super) struct Values {
    fields: BTreeMap<String, FieldValue>,
    names: BTreeMap<String, String>,
}

impl Values {
    pub(super) fn take(&mut self, field: &str) -> NamedValue {
        (self.fields.remove(field), self.names.remove(field))
    }
}

/// One answer for each of `ids`, `None` when the record can't be read.
pub(super) fn read_named_values<'a, 'n>(
    adapter: &'a dyn GameAdapter,
    rom: &'a [u8],
    schema_id: &'a str,
    ids: &'a [EntityId],
    names: &'a mut RecordNames<'n>,
) -> impl Iterator<Item = Option<Values>> + use<'a, 'n> {
    let mut views = adapter.view_entities(rom, schema_id, ids);
    ids.iter().map(move |id| {
        let view = views.next().and_then(Result::ok);
        // An adapter that skips a record would name the wrong one.
        if let Some(view) = view.filter(|view| view.record.id == *id) {
            let view = names.tell_apart(view);
            return Some(Values {
                fields: view.record.fields,
                names: view.names,
            });
        }
        // The change still counts when only its names can't be read.
        let record = adapter.read_entity(rom, schema_id, id).ok()?;
        Some(Values {
            fields: record.fields,
            names: BTreeMap::new(),
        })
    })
}

/// Keeps the changes at the lowest offsets that fit the budget, and only counts the rest.
#[derive(Default)]
struct BudgetedChanges {
    /// Keyed by offset, then arrival; holds each change with its JSON size.
    kept: BTreeMap<(usize, usize), (FieldChange, usize)>,
    used: usize,
    seen: usize,
    /// Lowest change left out for space; everything past it is left out too, whatever its size.
    cutoff: Option<(usize, usize)>,
}

impl BudgetedChanges {
    fn add(&mut self, change: FieldChange) -> Result<(), AdapterError> {
        let size = serde_json::to_vec(&change)
            .map_err(|e| AdapterError::CodecError(e.to_string()))?
            .len();
        let key = (change.offset, self.seen);
        self.seen = self.seen.saturating_add(1);
        if size > MAX_FIELD_CHANGE_BYTES || self.cutoff.is_some_and(|cutoff| key >= cutoff) {
            return Ok(());
        }
        self.used = self.used.saturating_add(size);
        self.kept.insert(key, (change, size));
        while self.used > MAX_FIELD_CHANGE_BYTES {
            let Some((last, (_, size))) = self.kept.pop_last() else {
                break;
            };
            self.used = self.used.saturating_sub(size);
            self.cutoff = Some(last);
        }
        Ok(())
    }

    fn finish(self) -> (Vec<FieldChange>, usize) {
        let omitted = self.seen.saturating_sub(self.kept.len());
        (self.kept.into_values().map(|(c, _)| c).collect(), omitted)
    }
}

/// Parts of `ranges` outside every span in `explained`; both are sorted by start.
fn subtract(ranges: &[Range<usize>], explained: &[Range<usize>]) -> Vec<ByteRun> {
    let mut left = Vec::new();
    let mut push = |start: usize, end: usize| {
        if start < end {
            left.push(ByteRun {
                offset: start,
                len: end - start,
            });
        }
    };
    for range in ranges {
        let mut at = range.start;
        for span in explained {
            if span.start >= range.end {
                break;
            }
            push(at, span.start);
            at = at.max(span.end);
        }
        push(at, range.end);
    }
    left
}

#[cfg(test)]
#[path = "field_diff_tests.rs"]
mod tests;
