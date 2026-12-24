//! What to call each saved version, read from the suggestion that made it. Nothing is stored.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::persistence::store::{Revision, BY_REWIND, BY_UNDO};
use crate::runtime::byte_suggestions::{changes_direction, seen, Games, MAX_WORDS};
use crate::runtime::edit_reasons::{find_field, listed_names, record_names};
use crate::runtime::entities::match_adapter;
use crate::runtime::field_diff::{read_named_values, NamedValue, Values};
use crate::runtime::names::RecordNames;
use crate::runtime::writer::{apply_patches, History, ProposalPayload};
use crate::sdk::{BaseProvenance, BytePatch, FieldValue, GameAdapter, StagedEdit};

pub const MAX_REVISION_LIST_LIMIT: usize = 200;
pub const MAX_REVISION_LIST_BYTES: usize = 64 * 1024;

const MAX_RECORD_NAME: usize = 60;
/// A longer value is left out, as its start may be the same before and after.
const MAX_VALUE: usize = 24;

/// A saved version and what to call it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedRevision {
    #[serde(flatten)]
    pub revision: Revision,
    /// What changed in it.
    pub name: String,
    /// The name is an agent's own sentence, which Cartridge can't check.
    pub name_by_agent: bool,
}

/// The newest wanted versions that fit, oldest first.
pub(super) fn name_versions(history: &History, games: &Games) -> Vec<NamedRevision> {
    let wanted = history.versions.iter();
    let wanted = wanted.filter(|v| history.wanted.contains(&v.rev));
    let mut reader = Reader {
        history,
        games,
        base: None,
        open: None,
    };
    let mut named: Vec<NamedRevision> = wanted.map(|v| reader.name(v)).collect();
    let mut used = 0usize;
    let fits = named.iter().rev().take_while(|version| {
        let size = serde_json::to_vec(version).map_or(0, |json| json.len());
        used = used.saturating_add(size).saturating_add(1);
        used <= MAX_REVISION_LIST_BYTES
    });
    let fits = fits.count().max(1);
    named.drain(..named.len().saturating_sub(fits));
    named
}

/// One version's game, moved on in place while the versions are read in order.
struct Open {
    rev: i64,
    rom: Vec<u8>,
    /// `None` when its records can't be read.
    adapter: Option<Arc<dyn GameAdapter>>,
}

struct Reader<'a> {
    history: &'a History,
    games: &'a Games,
    base: Option<Vec<u8>>,
    open: Option<Open>,
}

impl Reader<'_> {
    fn name(&mut self, version: &Revision) -> NamedRevision {
        let (name, name_by_agent) = match self.agent_words(version) {
            Some(words) => (words, true),
            None => (self.own_name(version), false),
        };
        NamedRevision {
            revision: version.clone(),
            name,
            name_by_agent,
        }
    }

    fn payload(&self, version: &Revision) -> Option<ProposalPayload> {
        serde_json::from_str(self.history.made_by.get(&version.rev)?).ok()
    }

    fn agent_words(&self, version: &Revision) -> Option<String> {
        match self.payload(version)? {
            ProposalPayload::BytePatches { what_changes, .. } => {
                seen(what_changes.as_deref()).map(|words| tidy(words, MAX_WORDS))
            }
            _ => None,
        }
    }

    fn own_name(&mut self, version: &Revision) -> String {
        if version.rev == 0 {
            return "The original game".into();
        }
        if let Some(target) = version.summary.strip_prefix(BY_UNDO) {
            return target.parse().map_or_else(|_| unknown(), back_to);
        }
        if version.summary.starts_with(BY_REWIND) {
            return self.back_to_same(version);
        }
        match self.payload(version) {
            Some(ProposalPayload::RevertToRevision { target_revision }) => back_to(target_revision),
            Some(ProposalPayload::CheckpointRewind { .. }) => self.back_to_same(version),
            Some(ProposalPayload::ReplaceRom { .. }) => "Patch applied".into(),
            Some(ProposalPayload::BytePatches {
                patches,
                schema_id,
                entity_id,
                fields,
                edits,
                ..
            }) => {
                let one = schema_id.zip(entity_id).zip(fields);
                let one = one.map(|((schema_id, id), changes)| StagedEdit {
                    schema_id,
                    id: id.as_str().into(),
                    changes,
                });
                let edits = edits.unwrap_or_else(|| one.into_iter().collect());
                self.changed(version, &patches, &edits)
            }
            Some(ProposalPayload::CheckpointPin { .. }) | None => unknown(),
        }
    }

    /// A checkpoint is saved again byte for byte, so the first version like it is the one.
    fn back_to_same(&self, version: &Revision) -> String {
        let mut versions = self.history.versions.iter();
        let same = versions.find(|v| v.blob_sha256 == version.blob_sha256 && v.rev < version.rev);
        same.map_or_else(unknown, |same| back_to(same.rev))
    }

    fn changed(
        &mut self,
        version: &Revision,
        patches: &[BytePatch],
        edits: &[StagedEdit],
    ) -> String {
        let mut open = self.open_before(version);
        let name = match (edits, open.as_mut()) {
            ([], Some(open)) => count(differing(&open.rom, patches), "byte"),
            ([], None) => None,
            (_, open) => open
                .and_then(|open| records(open, patches, edits))
                .or_else(|| count(edits.len(), "record")),
        };
        // Bytes no record covers can stop the records from being read, so those are matched again.
        self.open = open.filter(|open| !edits.is_empty() || open.adapter.is_none());
        if let Some(open) = &mut self.open {
            // Edits already wrote theirs, and writing them twice changes nothing.
            if apply_patches(&mut open.rom, patches).is_err() {
                self.open = None;
            } else {
                open.rev = version.rev;
            }
        }
        name.unwrap_or_else(unknown)
    }

    /// The game as it was just before `version`.
    fn open_before(&mut self, version: &Revision) -> Option<Open> {
        let parent = version.parent_rev?;
        if let Some(open) = self.open.take().filter(|open| open.rev == parent) {
            return Some(open);
        }
        let History {
            versions,
            blobs,
            base_sha256,
            ..
        } = self.history;
        let before = versions.iter().find(|v| v.rev == parent)?;
        let rom = blobs.read_verified(&before.blob_sha256).ok()?;
        if self.base.is_none() {
            self.base = blobs.read_verified(base_sha256).ok();
        }
        let (platform, catalog) = self.games;
        let matched = self.base.as_deref().and_then(|base| {
            let base = BaseProvenance {
                sha256: base_sha256,
                rom: base,
            };
            match_adapter(&**platform, catalog, &rom, base).ok()
        });
        Some(Open {
            rev: parent,
            rom,
            adapter: matched.map(|(adapter, ..)| adapter),
        })
    }
}

fn unknown() -> String {
    "Saved change".into()
}

fn back_to(rev: i64) -> String {
    match rev {
        0 => "Back to the original game".into(),
        rev => format!("Back to version {rev}"),
    }
}

fn count(n: usize, one: &str) -> Option<String> {
    match n {
        0 => None,
        1 => Some(format!("Changed 1 {one}")),
        n => Some(format!("Changed {n} {one}s")),
    }
}

fn differing(rom: &[u8], patches: &[BytePatch]) -> usize {
    let in_patch = |patch: &BytePatch| {
        let held = rom.get(patch.offset..).unwrap_or_default().iter();
        held.zip(&patch.bytes).filter(|(a, b)| a != b).count()
    };
    patches.iter().map(in_patch).sum()
}

/// Names the records as they are once `patches` are in, which it leaves in `open`.
fn records(open: &mut Open, patches: &[BytePatch], edits: &[StagedEdit]) -> Option<String> {
    let adapter = open.adapter.clone()?;
    let (first, others) = edits.split_first()?;
    let before = others.is_empty().then(|| read(&*adapter, &open.rom, first));
    apply_patches(&mut open.rom, patches).ok()?;
    let schemas = adapter.schemas();
    let schema_id = &*first.schema_id;
    let listed = listed_names(&*adapter, &open.rom, [schema_id]);
    let record = record_names(schemas, &listed, [(schema_id, first.id.as_str(), None)]).pop()?;
    let record = capitalized(&tidy(&record, MAX_RECORD_NAME));
    let Some(before) = before else {
        return Some(format!("{record} and {} more", others.len()));
    };
    let (mut before, mut after) = (before?, read(&*adapter, &open.rom, first)?);
    let mut changed: Vec<(usize, String)> = Vec::new();
    for field in first.changes.keys() {
        let (was, is) = (before.take(field), after.take(field));
        if was.0 == is.0 {
            continue;
        }
        let known = find_field(schemas, schema_id, field);
        let label = known.map_or(field, |f| &f.label);
        let schema = schemas.iter().find(|s| s.id == schema_id);
        let nth = schema.and_then(|s| s.fields.iter().position(|f| f.name == *field));
        let what = match (shown(was), shown(is)) {
            (Some(was), Some(is)) if was != is => format!("{label} {was} to {is}"),
            _ => format!("{label} changed"),
        };
        changed.push((nth.unwrap_or(usize::MAX), what));
    }
    changed.sort_by_key(|(nth, _)| *nth);
    let (_, first) = changed.first()?;
    let more = match changed.len() - 1 {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    Some(format!("{record}: {first}{more}"))
}

fn read(adapter: &dyn GameAdapter, rom: &[u8], edit: &StagedEdit) -> Option<Values> {
    let ids = [edit.id.clone()];
    let mut names = RecordNames::new(adapter, rom);
    let mut read = read_named_values(adapter, rom, &edit.schema_id, &ids, &mut names);
    read.next()?
}

/// `None` for a value too long to say in a name, or one that means little to a person.
fn shown((value, name): NamedValue) -> Option<String> {
    let text = name.or_else(|| {
        Some(match value? {
            FieldValue::U8(v) => v.to_string(),
            FieldValue::U16(v) => v.to_string(),
            FieldValue::U32(v) => v.to_string(),
            FieldValue::I8(v) => v.to_string(),
            FieldValue::I16(v) => v.to_string(),
            FieldValue::Bool(v) => if v { "On" } else { "Off" }.into(),
            FieldValue::Text(v) | FieldValue::Enum(v) => v,
            FieldValue::Pointer(_) | FieldValue::Bytes(_) | FieldValue::EntityRef(_) => {
                return None
            }
        })
    })?;
    let short = tidy(&text, usize::MAX);
    (!short.is_empty() && short.chars().count() <= MAX_VALUE).then_some(short)
}

/// One line without hidden characters that turn text around, cut to `most` characters.
fn tidy(text: &str, most: usize) -> String {
    let words = text.split(|c: char| c.is_whitespace() || c.is_control());
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    let line = words.join(" ").replace(changes_direction, "");
    if line.chars().count() <= most {
        return line;
    }
    let kept: String = line.chars().take(most.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end())
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next().into_iter().flat_map(char::to_uppercase);
    first.chain(chars).collect()
}
