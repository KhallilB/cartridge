//! `changes_propose`: new bytes, for what no record covers, with words for what they change.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::json;

use crate::runtime::edit_reasons::{record_names, Listed};
use crate::runtime::entities::{
    match_adapter, read_matched_revision, why_not_editable, AdapterCatalog,
};
use crate::runtime::registry::{add, parse, to_json, CommandRegistry, RiskLevel, RuntimeError};
use crate::runtime::writer::{
    apply_patches, PatchPart, ProjectWriter, ProposalDraft, ProposalPayload,
};
use crate::sdk::{
    BaseProvenance, BytePatch, EntityRecord, EntitySchema, EntitySummary, FieldDescriptor,
    GameAdapter, PlatformAdapter, StagedEdit,
};

const MAX_WORDS: usize = 200;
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
                if let Some(games) = &games {
                    let version = (&*r.project_id, r.expected_revision);
                    refuse_record_values(&c.writer, games, version, &patches).await?;
                }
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
fn changes_direction(c: char) -> bool {
    matches!(c, '\u{61C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// The trimmed text, or what is wrong with it.
fn one_line(text: &str, most: usize) -> Result<String, String> {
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
fn seen(text: Option<&str>) -> Option<&str> {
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
async fn refuse_record_values(
    writer: &ProjectWriter,
    (platform, catalog): &Games,
    (project_id, rev): (&str, i64),
    patches: &[BytePatch],
) -> Result<(), RuntimeError> {
    writer.check_version(project_id, rev).await?;
    let game = read_matched_revision(writer, &**platform, catalog, project_id, Some(rev)).await;
    let game = match game {
        Ok(game) => game,
        // No records to protect.
        Err(RuntimeError::GameLacks(_) | RuntimeError::InvalidParams(_)) => return Ok(()),
        Err(error) => return Err(error),
    };
    if why_not_editable(&game.capabilities).is_some() {
        return Ok(());
    }
    let base = BaseProvenance {
        sha256: &game.base_sha256,
        rom: game.base_rom.as_deref().unwrap_or(&game.rom),
    };
    let mut patched = game.rom.clone();
    apply_patches(&mut patched, patches)?;
    if let Some(why) = why_use_records(&*game.adapter, &game.rom, &patched, base) {
        return Err(RuntimeError::EditRefused(why));
    }
    let after = match_adapter(&**platform, catalog, &patched, base);
    if after.is_ok_and(|(_, _, can)| why_not_editable(&can).is_none()) {
        return Ok(());
    }
    Err(RuntimeError::EditRefused(
        "After this, Cartridge couldn't read or change any of this game's records. Leave out the part that does it."
            .into(),
    ))
}

/// Says which record values differ in `patched`, or `None` when none do.
fn why_use_records(
    adapter: &dyn GameAdapter,
    rom: &[u8],
    patched: &[u8],
    base: BaseProvenance<'_>,
) -> Option<String> {
    let before = read_editable(adapter, rom);
    let kinds = before.iter();
    let changed: Vec<Changed> = kinds
        .flat_map(|kind| kind.changed(adapter, patched))
        .collect();
    let (first, others) = changed.split_first()?;
    let shared = !others.is_empty() && first.changes_all(others, adapter, rom, base);
    let name = name_of(adapter.schemas(), &before, first.record);
    Some(point_to_records(&name, first, others, shared))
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
}

impl Changed<'_> {
    /// Whether suggesting this record's values alone changes all the others too, as they share them.
    fn changes_all(
        &self,
        others: &[Changed],
        adapter: &dyn GameAdapter,
        rom: &[u8],
        base: BaseProvenance<'_>,
    ) -> bool {
        let Some(after) = &self.after else {
            return false;
        };
        let value =
            |f: &&FieldDescriptor| Some((f.name.clone(), after.fields.get(&f.name)?.clone()));
        let edit = StagedEdit {
            schema_id: self.record.schema_id.clone(),
            id: self.record.id.clone(),
            changes: self.fields.iter().filter_map(value).collect(),
        };
        let mut alone = rom.to_vec();
        let staged = adapter.stage_edit_with_base(rom, &edit, Some(base)).ok();
        let applied = staged.is_some_and(|patches| apply_patches(&mut alone, &patches).is_ok());
        applied
            && others.iter().all(|c| {
                let read = adapter.read_entity(&alone, &c.record.schema_id, &c.record.id);
                let value = |record: &EntityRecord, f: &FieldDescriptor| {
                    record.fields.get(&f.name).cloned()
                };
                c.after
                    .as_ref()
                    .zip(read.ok())
                    .is_some_and(|(after, read)| {
                        c.fields.iter().all(|f| value(after, f) == value(&read, f))
                    })
            })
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
                });
            };
            let fields = self.schema.fields.iter();
            let editable = fields.filter(|f| !f.constraints.readonly);
            let changes =
                |f: &&FieldDescriptor| record.fields.get(&f.name) != after.fields.get(&f.name);
            let fields: Vec<_> = editable.filter(changes).collect();
            (!fields.is_empty()).then_some(Changed {
                record,
                after: Some(after),
                fields,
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
