//! `changes_propose`: new bytes, for what no record covers, with words for what they change.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::json;

use crate::persistence::store::PersistenceError as Pe;
use crate::runtime::edit_reasons::{record_names, Listed};
use crate::runtime::entities::{read_matched_revision, why_not_editable, AdapterCatalog};
use crate::runtime::registry::{add, parse, to_json, CommandRegistry, RiskLevel, RuntimeError};
use crate::runtime::writer::{
    apply_patches, PatchPart, ProjectWriter, ProposalDraft, ProposalPayload,
};
use crate::sdk::{
    BytePatch, EntityRecord, EntitySchema, EntitySummary, GameAdapter, PlatformAdapter,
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

/// The trimmed text, or `None` when it is too long or has a line break or another control character.
fn one_line(text: &str, most: usize) -> Option<String> {
    let text = text.trim();
    let breaks = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    let fits = text.chars().count() <= most && !text.contains(breaks);
    fits.then(|| text.to_owned())
}

fn is_blank(text: Option<&str>) -> bool {
    text.is_none_or(|text| text.trim().is_empty())
}

fn read_what_changes(given: Option<&str>) -> Result<String, RuntimeError> {
    if is_blank(given) {
        return Err(RuntimeError::InvalidParams(
            "what_changes can't be empty. Say in one plain sentence what the person will notice in the game."
                .into(),
        ));
    }
    given
        .and_then(|text| one_line(text, MAX_WORDS))
        .ok_or_else(|| {
            RuntimeError::InvalidParams(format!(
                "what_changes must be one line of at most {MAX_WORDS} characters"
            ))
        })
}

/// `nth` counts from 1.
fn read_part(nth: usize, patch: &NamedPatch) -> Result<PatchPart, RuntimeError> {
    let refuse = |why: String| Err(RuntimeError::InvalidParams(format!("Patch {nth}{why}")));
    let given = patch.name.as_deref();
    if is_blank(given) {
        return refuse(
            " needs a name for what it is in the game, such as 'Lives at the start'".into(),
        );
    }
    let Some(name) = given.and_then(|text| one_line(text, MAX_NAME)) else {
        return refuse(format!(
            ": name must be one line of at most {MAX_NAME} characters"
        ));
    };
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
    let game = read_matched_revision(writer, &**platform, catalog, project_id, Some(rev)).await;
    let mut game = match game {
        Ok(game) => game,
        // No records to protect. A version that isn't there is for storing to refuse.
        Err(
            RuntimeError::GameLacks(_)
            | RuntimeError::InvalidParams(_)
            | RuntimeError::Persistence(Pe::NotFound),
        ) => return Ok(()),
        Err(error) => return Err(error),
    };
    if why_not_editable(&game.capabilities).is_some() {
        return Ok(());
    }
    let why = why_use_records(&*game.adapter, &mut game.rom, patches)?;
    why.map_or(Ok(()), |why| Err(RuntimeError::EditRefused(why)))
}

/// Says which record values the patches change, or `None` when they change none. Patches `rom`.
fn why_use_records(
    adapter: &dyn GameAdapter,
    rom: &mut [u8],
    patches: &[BytePatch],
) -> Result<Option<String>, RuntimeError> {
    let before = read_editable(adapter, rom);
    // Patched in place, as copying the game would cost time.
    apply_patches(rom, patches)?;
    let kinds = before.iter();
    let changed: Vec<Changed> = kinds.flat_map(|kind| kind.changed(adapter, rom)).collect();
    Ok(point_to_records(adapter.schemas(), &before, &changed))
}

/// Every record of a kind that has values to edit.
struct Kind<'a> {
    schema: &'a EntitySchema,
    listed: Vec<EntitySummary>,
    records: Vec<EntityRecord>,
}

/// A record the patches change. No labels means it can't be read any more.
struct Changed<'a> {
    record: &'a EntityRecord,
    labels: Vec<&'a str>,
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
                let labels = Vec::new();
                return Some(Changed { record, labels });
            };
            let editable = self
                .schema
                .fields
                .iter()
                .filter(|f| !f.constraints.readonly);
            let changes =
                editable.filter(|f| record.fields.get(&f.name) != after.fields.get(&f.name));
            let labels: Vec<&str> = changes.map(|f| &*f.label).collect();
            (!labels.is_empty()).then_some(Changed { record, labels })
        })
    }
}

/// Names the first value and counts the rest, or `None` when nothing in a record changes.
fn point_to_records(
    schemas: &[EntitySchema],
    kinds: &[Kind],
    changed: &[Changed],
) -> Option<String> {
    let first = changed.first()?;
    let name = name_of(schemas, kinds, first.record);
    let Some(label) = first.labels.first() else {
        return Some(format!(
            "After this, Cartridge couldn't read {name}. Suggest changes to it with entity_propose, so the person sees them before and after."
        ));
    };
    let more = changed.iter().map(|c| c.labels.len()).sum::<usize>() - 1;
    if more == 0 {
        return Some(format!(
            "This changes {label} on {name}. Suggest it with entity_propose, so the person sees it before and after."
        ));
    }
    let tool = match changed.len() {
        1 => "entity_propose",
        _ => "entity_batch_propose",
    };
    let values = if more == 1 { "value" } else { "values" };
    Some(format!(
        "This changes {label} on {name} and {more} more {values}. Suggest them with {tool}, so the person sees them before and after."
    ))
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
