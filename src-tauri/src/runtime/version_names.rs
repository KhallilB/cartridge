//! What to call each saved version, read from the suggestion that made it. Nothing is stored.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::persistence::store::{Checkpoint, Revision, BY_PROPOSAL, BY_REWIND, BY_UNDO};
use crate::runtime::byte_suggestions::{changes_direction, seen, Games, MAX_WORDS};
use crate::runtime::edit_reasons::{find_field, listed_names, record_names};
use crate::runtime::entities::match_adapter;
use crate::runtime::field_diff::{read_named_values, NamedValue, Values};
use crate::runtime::names::RecordNames;
use crate::runtime::registry::{is_persons_request, request_in};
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
        readers: BTreeMap::new(),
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
    sha256: String,
    rom: Vec<u8>,
}

struct Reader<'a> {
    history: &'a History,
    games: &'a Games,
    base: Option<Vec<u8>>,
    open: Option<Open>,
    /// What reads the records of each version tried so far, `None` when nothing can.
    readers: BTreeMap<String, Option<Arc<dyn GameAdapter>>>,
}

impl Reader<'_> {
    fn name(&mut self, version: &Revision) -> NamedRevision {
        let payload = self.history.made_by.get(&version.rev);
        let payload = payload.and_then(|json| serde_json::from_str(json).ok());
        let words = payload.as_ref().and_then(agent_words);
        let (name, name_by_agent) = match words {
            Some((words, patches)) => {
                let open = self.open.take();
                let open = open.filter(|open| Some(&open.sha256) == self.sha_before(version));
                self.move_on(open, version, patches);
                (words, !self.is_persons(version))
            }
            None => (self.own_name(version, payload), false),
        };
        NamedRevision {
            revision: version.clone(),
            name,
            name_by_agent,
        }
    }

    /// Whether the person made the suggestion behind it, which only its request id tells.
    fn is_persons(&self, version: &Revision) -> bool {
        let id = version.summary.strip_prefix(BY_PROPOSAL);
        id.and_then(|id| request_in(id, &version.project_id))
            .is_some_and(is_persons_request)
    }

    fn own_name(&mut self, version: &Revision, payload: Option<ProposalPayload>) -> String {
        if version.rev == 0 {
            return "The original game".into();
        }
        if let Some(target) = version.summary.strip_prefix(BY_UNDO) {
            return target.parse().map_or_else(|_| unknown(), back_to);
        }
        if let Some(label) = version.summary.strip_prefix(BY_REWIND) {
            return self.back_to_checkpoint(version, |pinned| pinned.label == label);
        }
        match payload {
            Some(ProposalPayload::RevertToRevision { target_revision }) => back_to(target_revision),
            Some(ProposalPayload::CheckpointRewind { checkpoint_id }) => {
                self.back_to_checkpoint(version, |pinned| pinned.id == checkpoint_id)
            }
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

    /// The version `is_it` was pinned to, or else the newest one with the same bytes.
    fn back_to_checkpoint(
        &self,
        version: &Revision,
        is_it: impl Fn(&Checkpoint) -> bool,
    ) -> String {
        let same = |sha256: &str, rev| sha256 == version.blob_sha256 && rev < version.rev;
        let pinned = self.history.checkpoints.iter();
        let mut pinned = pinned.filter(|c| {
            same(&c.blob_sha256, c.rev) && c.created_at <= version.created_at && is_it(c)
        });
        if let Some(first) = pinned.next() {
            // Two that share a label can't be told apart afterwards.
            return match pinned.any(|c| c.rev != first.rev) {
                true => seen(Some(&first.label)).map_or_else(unknown, |label| {
                    format!("Back to checkpoint \"{}\"", tidy(label, MAX_RECORD_NAME))
                }),
                false => back_to(first.rev),
            };
        }
        let mut newest = self.history.versions.iter().rev();
        let newest = newest.find(|v| same(&v.blob_sha256, v.rev));
        newest.map_or_else(unknown, |v| back_to(v.rev))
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
                .and_then(|open| {
                    let adapter = self.reader_of(open)?;
                    // An edit through a record leaves the records as easy to read as they were.
                    let after = version.blob_sha256.clone();
                    self.readers.insert(after, Some(Arc::clone(&adapter)));
                    records(&*adapter, &mut open.rom, patches, edits)
                })
                .or_else(|| count(edits.len(), "record")),
        };
        // Edits already wrote their patches, and writing them twice changes nothing.
        self.move_on(open, version, patches);
        name.unwrap_or_else(unknown)
    }

    /// Keeps the game open as `version`, given as it was just before.
    fn move_on(&mut self, open: Option<Open>, version: &Revision, patches: &[BytePatch]) {
        self.open = open.and_then(|mut open| {
            apply_patches(&mut open.rom, patches).ok()?;
            open.sha256.clone_from(&version.blob_sha256);
            Some(open)
        });
    }

    fn sha_before(&self, version: &Revision) -> Option<&String> {
        let mut versions = self.history.versions.iter();
        let before = versions.find(|v| Some(v.rev) == version.parent_rev)?;
        Some(&before.blob_sha256)
    }

    /// The game as it was just before `version`.
    fn open_before(&mut self, version: &Revision) -> Option<Open> {
        let sha256 = self.sha_before(version)?.clone();
        if let Some(open) = self.open.take().filter(|open| open.sha256 == sha256) {
            return Some(open);
        }
        let rom = self.history.blobs.read_verified(&sha256).ok()?;
        Some(Open { sha256, rom })
    }

    fn reader_of(&mut self, open: &Open) -> Option<Arc<dyn GameAdapter>> {
        if let Some(known) = self.readers.get(&open.sha256) {
            return known.clone();
        }
        let base_sha256 = &self.history.base_sha256;
        if self.base.is_none() {
            self.base = self.history.blobs.read_verified(base_sha256).ok();
        }
        let (platform, catalog) = self.games;
        let base = BaseProvenance {
            sha256: base_sha256,
            rom: self.base.as_deref()?,
        };
        let matched = match_adapter(&**platform, catalog, &open.rom, base);
        let adapter = matched.ok().map(|(adapter, ..)| adapter);
        self.readers.insert(open.sha256.clone(), adapter.clone());
        adapter
    }
}

/// An agent's sentence, and the patches it is about.
fn agent_words(payload: &ProposalPayload) -> Option<(String, &[BytePatch])> {
    match payload {
        ProposalPayload::BytePatches {
            what_changes,
            patches,
            ..
        } => {
            let words = seen(what_changes.as_deref())?;
            Some((tidy(words, MAX_WORDS), patches))
        }
        _ => None,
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

/// Names the records as they are once `patches` are in, which it leaves in `rom`.
fn records(
    adapter: &dyn GameAdapter,
    rom: &mut [u8],
    patches: &[BytePatch],
    edits: &[StagedEdit],
) -> Option<String> {
    let (first, others) = edits.split_first()?;
    let before = others.is_empty().then(|| read(adapter, rom, first));
    apply_patches(rom, patches).ok()?;
    let schemas = adapter.schemas();
    let schema_id = &*first.schema_id;
    let record = capitalized(&record_name(adapter, rom, first)?);
    let Some(before) = before else {
        return Some(format!("{record} and {} more", others.len()));
    };
    let (mut before, mut after) = (before?, read(adapter, rom, first)?);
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

/// Its name in the record list, with its number when another record of the kind has the same name.
fn record_name(adapter: &dyn GameAdapter, rom: &[u8], edit: &StagedEdit) -> Option<String> {
    let schema_id = &*edit.schema_id;
    let mut listed = listed_names(adapter, rom, [schema_id]);
    for names in listed.values_mut() {
        names.retain(|_, name| seen(Some(name)).is_some());
        for name in names.values_mut() {
            *name = tidy(name, MAX_RECORD_NAME);
        }
    }
    let names = listed.get(schema_id);
    let own = names.and_then(|names| names.get(&edit.id));
    let others = names.into_iter().flatten();
    let others = others.filter(|(id, name)| **id != edit.id && Some(*name) == own);
    let all = std::iter::once(&edit.id).chain(others.map(|(id, _)| id));
    let all = all.map(|id| (schema_id, id.as_str(), None));
    record_names(adapter.schemas(), &listed, all)
        .into_iter()
        .next()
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
            FieldValue::I32(v) => v.to_string(),
            FieldValue::Bool(v) => if v { "On" } else { "Off" }.into(),
            FieldValue::Text(v) | FieldValue::Enum(v) => v,
            FieldValue::ScaledInt(v) => v.display.or(v.raw)?.to_string(),
            FieldValue::Pointer(_)
            | FieldValue::Bytes(_)
            | FieldValue::EntityRef(_)
            | FieldValue::Bitset(_)
            | FieldValue::List(_) => return None,
        })
    })?;
    let short = tidy(seen(Some(&text))?, usize::MAX);
    (short.chars().count() <= MAX_VALUE).then_some(short)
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
