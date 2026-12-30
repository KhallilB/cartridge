//! `changes_propose`: new bytes, for what no record covers, with words for what they change.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::json;

use crate::runtime::edit_reasons::{check_limits_after, record_names, Listed};
use crate::runtime::entities::{match_adapter, why_not_editable, AdapterCatalog};
use crate::runtime::registry::{add, parse, to_json, CommandRegistry, RiskLevel, RuntimeError};
use crate::runtime::staged_edits::{changes_nothing, refuse_unrecognised, CHANGES_NOTHING};
use crate::runtime::writer::{
    apply_patches, PatchPart, ProjectWriter, ProposalDraft, ProposalPayload,
};
use crate::sdk::{
    AdapterError, BaseProvenance, BytePatch, EntityRecord, EntitySchema, EntitySummary,
    FieldDescriptor, GameAdapter, PlatformAdapter, SchemaOperation, StagedEdit,
};

pub(super) const MAX_WORDS: usize = 200;
const MAX_NAME: usize = 60;

/// What reads a game's records, to keep byte suggestions away from them.
pub(super) type Games = (Arc<dyn PlatformAdapter>, AdapterCatalog);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProposeParams {
    id: String,
    project_id: String,
    request_id: String,
    expected_revision: i64,
    what_changes: Option<String>,
    patches: Vec<NamedPatch>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NamedPatch {
    offset: usize,
    bytes: Vec<u8>,
    name: Option<String>,
    #[serde(default)]
    number: bool,
    #[serde(default)]
    can_be_negative: bool,
}

pub(super) fn register_byte_suggestions(
    reg: &mut CommandRegistry,
    games: Option<Games>,
) -> Result<(), RuntimeError> {
    add(
        reg,
        "changes_propose",
        "Suggest a change to a part of the game no record covers. Use entity_propose for the rest. Talk about what changes in the game, not bytes or addresses. Before suggesting a change, say what each part is. If you aren't sure, say so and don't suggest it. The suggestion waits for the person to approve it in Cartridge; proposal_get says what they decided.",
        RiskLevel::StageProposal,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["id", "project_id", "request_id", "expected_revision", "what_changes", "patches"],
            "properties": {
                "id": {"type": "string", "minLength": 1},
                "project_id": {"type": "string", "minLength": 1},
                "request_id": {"type": "string", "minLength": 1},
                "expected_revision": {"type": "integer", "minimum": 0},
                "what_changes": {
                    "type": "string", "minLength": 1, "maxLength": MAX_WORDS,
                    "description": "What the person will notice in the game, in one plain sentence. No addresses or bytes."
                },
                "patches": {
                    "type": "array",
                    "minItems": 1,
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "required": ["name", "offset", "bytes"],
                        "properties": {
                            "name": {
                                "type": "string", "minLength": 1, "maxLength": MAX_NAME,
                                "description": "What this part is in the game, such as 'Lives at the start'."
                            },
                            "number": {
                                "type": "boolean", "default": false,
                                "description": "True when these bytes are one whole number. Cartridge then shows it before and after. Only with 1, 2 or 4 bytes, and not for bytes that hold more than one thing."
                            },
                            "can_be_negative": {
                                "type": "boolean", "default": false,
                                "description": "True when the number can go below zero, such as a stat penalty."
                            },
                            "offset": {"type": "integer", "minimum": 0},
                            "bytes": {
                                "type": "array",
                                "minItems": 1,
                                "items": {"type": "integer", "minimum": 0, "maximum": 255}
                            }
                        }
                    }
                }
            }
        }),
        move |p, c| {
            let games = games.clone();
            async move {
                let r: ProposeParams = parse(p)?;
                if r.patches.is_empty() || r.patches.iter().any(|b| b.bytes.is_empty()) {
                    return Err(RuntimeError::InvalidParams(
                        "patches can't be empty, and neither can any patch's bytes".into(),
                    ));
                }
                let what_changes = read_what_changes(r.what_changes.as_deref())?;
                let parts = (1..).zip(&r.patches).map(|(nth, patch)| read_part(nth, patch));
                let parts = parts.collect::<Result<Vec<_>, _>>()?;
                let patches: Vec<BytePatch> = r
                    .patches
                    .into_iter()
                    .map(|NamedPatch { offset, bytes, .. }| BytePatch { offset, bytes })
                    .collect();
                let version = (&*r.project_id, &*r.request_id, r.expected_revision);
                check_bytes(&c.writer, games.as_ref(), version, &patches).await?;
                let patch_json = serde_json::to_string(&ProposalPayload::BytePatches {
                    patches: patches.clone(),
                    schema_id: None,
                    entity_id: None,
                    fields: None,
                    edits: None,
                    what_changes: Some(what_changes),
                    parts: Some(parts),
                })
                .map_err(|e| RuntimeError::Internal(e.to_string()))?;
                let draft = ProposalDraft {
                    id: r.id,
                    project_id: r.project_id,
                    request_id: r.request_id,
                    expected_revision: r.expected_revision,
                    patch_json,
                    replaces: None,
                };
                to_json(&c.writer.propose_patches(draft, patches).await?)
            }
        },
    )
}

/// False for spaces and for what draws nothing. `canBeSeen` in the app's `words.ts` is the same.
fn can_be_seen(c: char) -> bool {
    !(c.is_whitespace()
        || c.is_control()
        || matches!(c,
            '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{115F}'..='\u{1160}' | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}' | '\u{2800}' | '\u{3164}' | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF0}'..='\u{FFFB}' | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}' | '\u{E0000}'..='\u{E0FFF}'))
}

/// Could turn Cartridge's own words around as well.
pub(super) fn changes_direction(c: char) -> bool {
    matches!(c, '\u{61C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// The trimmed text, or what is wrong with it.
pub(super) fn one_line(text: &str, most: usize) -> Result<String, String> {
    let text = text.trim();
    let breaks = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    if text.chars().count() > most || text.contains(breaks) {
        return Err(format!("must be one line of at most {most} characters"));
    }
    if text.contains(changes_direction) {
        return Err(
            "has a hidden character that changes the direction of text. Leave it out.".into(),
        );
    }
    Ok(text.to_owned())
}

/// "10 \u{2192} 99" in a name would look like numbers Cartridge read.
fn has_arrow(name: &str) -> bool {
    let is_shaft = |c: char| matches!(c, '-' | '=' | '~' | '\u{2010}'..='\u{2015}' | '\u{2212}');
    // What can't be seen could split an arrow in two.
    let mut shown = name
        .chars()
        .filter(|c| c.is_whitespace() || can_be_seen(*c));
    let mut before = ' ';
    shown.any(|c| {
        let points = match c {
            '>' | '\u{FF1E}' => {
                is_shaft(before) || before.is_whitespace() || before.is_numeric() || before == '>'
            }
            c if is_shaft(c) => matches!(before, '<' | '\u{FF1C}'),
            c => matches!(c,
                '\u{2190}'..='\u{21FF}' | '\u{25B6}'..='\u{25BB}' | '\u{25C0}'..='\u{25C5}'
                | '\u{276E}'..='\u{276F}' | '\u{2794}' | '\u{2798}'..='\u{27AF}'
                | '\u{27B1}'..='\u{27BE}' | '\u{27F0}'..='\u{27FF}' | '\u{2900}'..='\u{297F}'
                | '\u{2B00}'..='\u{2B11}' | '\u{2B30}'..='\u{2B4F}' | '\u{2B5A}'..='\u{2BB8}'
                | '\u{FFE9}'..='\u{FFEC}' | '\u{1F800}'..='\u{1F8FF}'),
        };
        before = c;
        points
    })
}

/// The text, unless nothing in it can be seen.
pub(super) fn seen(text: Option<&str>) -> Option<&str> {
    text.filter(|text| text.contains(can_be_seen))
}

fn read_what_changes(given: Option<&str>) -> Result<String, RuntimeError> {
    let text = seen(given).ok_or_else(|| {
        "what_changes can't be empty. Say in one plain sentence what the person will notice in the game."
            .to_owned()
    });
    let read = text
        .and_then(|text| one_line(text, MAX_WORDS).map_err(|why| format!("what_changes {why}")));
    read.map_err(RuntimeError::InvalidParams)
}

/// `nth` counts from 1.
fn read_part(nth: usize, patch: &NamedPatch) -> Result<PatchPart, RuntimeError> {
    let refuse = |why: String| Err(RuntimeError::InvalidParams(format!("Patch {nth}{why}")));
    let Some(name) = seen(patch.name.as_deref()) else {
        return refuse(
            " needs a name for what it is in the game, such as 'Lives at the start'".into(),
        );
    };
    let name = match one_line(name, MAX_NAME) {
        Ok(name) => name,
        Err(why) => return refuse(format!(": name {why}")),
    };
    if has_arrow(&name) {
        return refuse(
            ": name can't have an arrow in it. Name only what the part is, and set number to true so Cartridge shows it before and after."
                .into(),
        );
    }
    let size = patch.bytes.len();
    if patch.number && !matches!(size, 1 | 2 | 4) {
        return refuse(format!(
            ": a number has 1, 2 or 4 bytes, and this has {size}. Send the whole number, or leave number out."
        ));
    }
    if patch.can_be_negative && !patch.number {
        return refuse(
            ": can_be_negative is only for a number. Set number to true as well, or leave it out."
                .into(),
        );
    }
    Ok(PatchPart {
        name,
        number: patch.number,
        can_be_negative: patch.can_be_negative,
    })
}

/// Records show a person more, and check limits, so their values are suggested through them.
/// Without a game that has records, only a change that does nothing is refused.
async fn check_bytes(
    writer: &ProjectWriter,
    games: Option<&Games>,
    (project_id, request_id, rev): (&str, &str, i64),
    patches: &[BytePatch],
) -> Result<(), RuntimeError> {
    writer.check_version(project_id, request_id, rev).await?;
    let version = writer.read_project_revision(project_id, Some(rev)).await?;
    let (project, _, rom, base_rom) = version;
    if changes_nothing(&rom, patches) {
        return Err(RuntimeError::EditRefused(CHANGES_NOTHING.into()));
    }
    let Some((platform, catalog)) = games else {
        return Ok(());
    };
    let base = BaseProvenance {
        sha256: &project.base_blob_sha256,
        rom: base_rom.as_deref().unwrap_or(&rom),
    };
    let Ok((adapter, _, can)) = match_adapter(&**platform, catalog, &rom, base) else {
        return Ok(());
    };
    if why_not_editable(&can).is_some() {
        return Ok(());
    }
    let mut patched = rom.clone();
    apply_patches(&mut patched, patches)?;
    let why = why_use_records(&*adapter, &rom, &patched, base);
    if let Some(why) = why.or_else(|| adapter.why_not_as_bytes(&rom, &patched)) {
        return Err(RuntimeError::EditRefused(why));
    }
    refuse_unrecognised(&**platform, catalog, &patched, base)
}

/// Says which record is new or which record values differ in `patched`, or `None` when none do.
fn why_use_records(
    adapter: &dyn GameAdapter,
    rom: &[u8],
    patched: &[u8],
    base: BaseProvenance<'_>,
) -> Option<String> {
    let game = Game { adapter, rom, base };
    let before = read_editable(adapter, rom);
    let mut kinds = before.iter();
    let added = kinds.find_map(|kind| Some((kind.schema, kind.added(adapter, patched)?)));
    if let Some((schema, new)) = added {
        let label = if new.label.trim().is_empty() {
            new.id.as_str()
        } else {
            &new.label
        };
        let instead = if schema.operations.contains(&SchemaOperation::Create) {
            "Suggest it with authoring_reconcile, so its values are checked and the person sees it before approving."
        } else {
            "Raw bytes can't do that."
        };
        return Some(format!("This adds {label}. {instead}"));
    }
    let name = |c: &Changed| name_of(adapter.schemas(), &before, c.record);
    let kinds = before.iter();
    let read = kinds.flat_map(|kind| kind.changed(adapter, patched));
    let mut changed: Vec<Changed> = read.collect();
    game.refuse_gains(&mut changed);
    let only_gains = |c: &Changed| c.fields.is_empty() && !c.refused.is_empty();
    let (gaining, mut changed): (Vec<_>, Vec<_>) = changed.into_iter().partition(only_gains);
    let shared = game.covers_all(&changed);
    if let Some(nth) = shared {
        changed.swap(0, nth);
    }
    let Some((first, others)) = changed.split_first() else {
        return why_past_limits(adapter, patched, &gaining, name);
    };
    Some(point_to_records(
        &name(first),
        first,
        others,
        shared.is_some(),
    ))
}

/// Says which value that only bytes can add is past its limits, or `None` when none is.
fn why_past_limits(
    adapter: &dyn GameAdapter,
    patched: &[u8],
    gaining: &[Changed],
    name: impl Fn(&Changed) -> String,
) -> Option<String> {
    let mut kinds = gaining.chunk_by(|a, b| a.record.schema_id == b.record.schema_id);
    kinds.find_map(|kind| {
        let schema_id = &kind.first()?.record.schema_id;
        let ids: Vec<_> = kind.iter().map(|c| c.record.id.clone()).collect();
        let mut views = adapter.view_entities(patched, schema_id, &ids);
        kind.iter().find_map(|c| {
            let Some(Ok(view)) = views.next() else {
                return Some(point_to_records(&name(c), c, &[], false));
            };
            let edit = edit_to(c.after.as_ref()?, &c.refused);
            let why = check_limits_after(&edit, None, &view, adapter.schemas()).err()?;
            Some(format!("{}: {why}", name(c)))
        })
    })
}

/// The version a suggestion is for.
struct Game<'a> {
    adapter: &'a dyn GameAdapter,
    rom: &'a [u8],
    base: BaseProvenance<'a>,
}

impl Game<'_> {
    /// Checks the whole game once, so give it every edit together.
    fn stage(&self, edits: &[StagedEdit]) -> Vec<Result<Vec<BytePatch>, AdapterError>> {
        if edits.is_empty() {
            return Vec::new();
        }
        let base = Some(self.base);
        let staged = self.adapter.stage_each_with_base(self.rom, edits, base);
        staged.unwrap_or_default()
    }

    /// Moves each value its record can't be given from `fields` to `refused`.
    fn refuse_gains(&self, changed: &mut [Changed]) {
        let (mut gains, mut edits) = (Vec::new(), Vec::new());
        for (nth, c) in changed.iter().enumerate() {
            let Some(after) = &c.after else { continue };
            let is_gain = |f: &&&FieldDescriptor| !c.record.fields.contains_key(&f.name);
            for field in c.fields.iter().filter(is_gain) {
                edits.push(edit_to(after, &[field]));
                gains.push((nth, *field));
            }
        }
        for ((nth, field), staged) in gains.into_iter().zip(self.stage(&edits)) {
            if staged.is_err() {
                changed[nth].fields.retain(|f| f.name != field.name);
                changed[nth].refused.push(field);
            }
        }
    }

    /// The first record whose values alone change all the others too, as they share them.
    fn covers_all(&self, changed: &[Changed]) -> Option<usize> {
        if changed.len() < 2 {
            return None;
        }
        let edits = changed
            .iter()
            .map(|c| Some(edit_to(c.after.as_ref()?, &c.fields)));
        let edits: Vec<_> = edits.collect::<Option<_>>()?;
        let mut alone = self.rom.to_vec();
        self.stage(&edits).iter().position(|staged| {
            let Ok(patches) = staged else { return false };
            if apply_patches(&mut alone, patches).is_err() {
                return false;
            }
            let covers = edits.iter().all(|edit| {
                let read = self.adapter.read_entity(&alone, &edit.schema_id, &edit.id);
                let has = |(f, value)| read.as_ref().is_ok_and(|r| r.fields.get(f) == Some(value));
                edit.changes.iter().all(has)
            });
            for BytePatch { offset, bytes } in patches {
                let place = *offset..offset + bytes.len();
                alone[place.clone()].copy_from_slice(&self.rom[place]);
            }
            covers
        })
    }
}

/// Every record of a kind that has values to edit.
struct Kind<'a> {
    schema: &'a EntitySchema,
    listed: Vec<EntitySummary>,
    records: Vec<EntityRecord>,
}

/// A record the patches change.
struct Changed<'a> {
    record: &'a EntityRecord,
    /// `None` when it can't be read any more.
    after: Option<EntityRecord>,
    fields: Vec<&'a FieldDescriptor>,
    /// Values it gains that the adapter won't add.
    refused: Vec<&'a FieldDescriptor>,
}

/// Gives a record these of its values in `after`.
fn edit_to(after: &EntityRecord, fields: &[&FieldDescriptor]) -> StagedEdit {
    let value = |f: &&FieldDescriptor| Some((f.name.clone(), after.fields.get(&f.name)?.clone()));
    StagedEdit {
        schema_id: after.schema_id.clone(),
        id: after.id.clone(),
        changes: fields.iter().filter_map(value).collect(),
    }
}

/// Leaves out what can't be read.
fn read_editable<'a>(adapter: &'a dyn GameAdapter, rom: &[u8]) -> Vec<Kind<'a>> {
    let schemas = adapter.schemas().iter();
    schemas
        .filter(|schema| schema.fields.iter().any(|f| !f.constraints.readonly))
        .filter_map(|schema| {
            let listed = adapter.list_entities(rom, &schema.id).ok()?;
            let read = |r: &EntitySummary| adapter.read_entity(rom, &schema.id, &r.id).ok();
            Some(Kind {
                schema,
                records: listed.iter().filter_map(read).collect(),
                listed,
            })
        })
        .collect()
}

impl Kind<'_> {
    /// The first record that `patched` lists and the version before it doesn't.
    fn added(&self, adapter: &dyn GameAdapter, patched: &[u8]) -> Option<EntitySummary> {
        let had: BTreeSet<_> = self.listed.iter().map(|record| &record.id).collect();
        let now = adapter.list_entities(patched, &self.schema.id).ok()?;
        now.into_iter().find(|record| !had.contains(&record.id))
    }

    fn changed<'a>(
        &'a self,
        adapter: &'a dyn GameAdapter,
        patched: &'a [u8],
    ) -> impl Iterator<Item = Changed<'a>> {
        self.records.iter().filter_map(move |record| {
            let Ok(after) = adapter.read_entity(patched, &self.schema.id, &record.id) else {
                return Some(Changed {
                    record,
                    after: None,
                    fields: Vec::new(),
                    refused: Vec::new(),
                });
            };
            let fields = self.schema.fields.iter();
            let editable = fields.filter(|f| !f.constraints.readonly);
            // Bytes may take a value away.
            let changes = |f: &&FieldDescriptor| {
                let value = after.fields.get(&f.name);
                value.is_some() && value != record.fields.get(&f.name)
            };
            let fields: Vec<_> = editable.filter(changes).collect();
            (!fields.is_empty()).then_some(Changed {
                record,
                after: Some(after),
                fields,
                refused: Vec::new(),
            })
        })
    }
}

/// Names the first value and counts the rest. `name` is the first record's.
fn point_to_records(name: &str, first: &Changed, others: &[Changed], shared: bool) -> String {
    let Some(field) = first.fields.first() else {
        return format!(
            "After this, Cartridge couldn't read {name}. Suggest changes to it with entity_propose, so the person sees them before and after."
        );
    };
    let on_others = if shared { &[] } else { others };
    let more = first.fields.len() - 1 + on_others.iter().map(|c| c.fields.len()).sum::<usize>();
    let values = match more {
        0 => String::new(),
        1 => " and 1 more value".into(),
        _ => format!(" and {more} more values"),
    };
    let (sharing, tool) = match others.len() {
        0 => (String::new(), "entity_propose".to_owned()),
        n if shared => {
            let records = if n == 1 {
                "record shares"
            } else {
                "records share"
            };
            let tool = format!("entity_propose on {name} alone");
            (format!(", which {n} more {records}"), tool)
        }
        _ => (String::new(), "entity_batch_propose".to_owned()),
    };
    let it = if more == 0 { "it" } else { "them" };
    let label = &field.label;
    format!(
        "This changes {label} on {name}{values}{sharing}. Suggest {it} with {tool}, so the person sees {it} before and after."
    )
}

/// What the record list calls it, with its number when another record has the same name.
fn name_of(schemas: &[EntitySchema], kinds: &[Kind], record: &EntityRecord) -> String {
    let same_kind = |kind: &&Kind| kind.schema.id == record.schema_id;
    let summaries = kinds.iter().find(same_kind).map_or(&[][..], |k| &k.listed);
    let named = summaries.iter().filter(|s| !s.label.trim().is_empty());
    let names = named.map(|s| (s.id.clone(), s.label.clone())).collect();
    let listed = Listed::from([(record.schema_id.clone(), names)]);
    let others = summaries
        .iter()
        .map(|s| &s.id)
        .filter(|id| **id != record.id);
    let all = std::iter::once(&record.id).chain(others);
    let all = all.map(|id| (&*record.schema_id, id.as_str(), None));
    record_names(schemas, &listed, all).swap_remove(0)
}

#[cfg(test)]
#[path = "byte_suggestions_tests.rs"]
mod byte_suggestions_tests;
