use std::collections::BTreeMap;

use serde::Deserialize;

use crate::adapters::gba_platform::{AllocationSession, FreeSpaceRange, DEFAULT_FREE_SPACE_ALIGN};
use crate::adapters::gen3::derived::LearnsetsReader;
use crate::adapters::gen3::members::{resolve_members, MembersConfig};
use crate::adapters::gen3::names::{NameListConfig, NameReader};
use crate::adapters::gen3::pictures::{PictureReader, PictureSetConfig};
use crate::adapters::gen3_engine::{
    find_field, read_profile_field, record_span, ProfileLoadError, TableDescriptor,
};
use crate::sdk::{
    EntityId, EntityRecord, FieldDescriptor, FieldLimit, FieldOffer, FieldValue, Outcome,
    OutcomeNote, OutcomePart, OutcomePicture, OutcomePiece,
};

pub(super) const NAME_SLOT: &str = "{name}";

/// What a record adds up to. Each entry is one of the table's own fields.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutcomeConfig {
    pub picture: Option<String>,
    pub title: Vec<String>,
    /// The field that selecting the title opens.
    pub title_field: Option<String>,
}

/// Said when `when_changed` changed and `unchanged` didn't.
/// `{name}` is the unchanged value's name in `text`, and the offered value's in `offer`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoteConfig {
    pub when_changed: String,
    pub unchanged: String,
    pub text: String,
    pub offer: Option<String>,
}

/// Rejects an outcome or note that names an unknown field, or that could never be shown.
pub(crate) fn validate_outcome(
    table_id: &str,
    table: &TableDescriptor,
) -> Result<(), ProfileLoadError> {
    let find = |name: &str| {
        find_field(table, name).map_err(|_| {
            ProfileLoadError(format!(
                "table '{table_id}' outcome or note uses unknown field '{name}'"
            ))
        })
    };
    if let Some(outcome) = &table.outcome {
        let title = outcome.title.iter().chain(&outcome.title_field);
        for name in title.chain(&outcome.picture) {
            find(name)?;
        }
    }
    for note in &table.notes {
        find(&note.when_changed)?;
        let needs_name = note.text.contains(NAME_SLOT)
            || note.offer.as_ref().is_some_and(|o| o.contains(NAME_SLOT));
        if find(&note.unchanged)?.names.is_none() && needs_name {
            return Err(ProfileLoadError(format!(
                "table '{table_id}' note uses {NAME_SLOT}, but '{}' has no name list",
                note.unchanged
            )));
        }
    }
    Ok(())
}

/// What each field links to. Fields that share a list or set open it once.
fn open_links<'a, T: Copy>(
    fields: &'a [FieldDescriptor],
    link: impl Fn(&'a FieldDescriptor) -> Option<&'a str>,
    open: impl Fn(&'a str) -> Option<T>,
) -> Vec<(&'a str, T)> {
    let mut opened: BTreeMap<&str, Option<T>> = BTreeMap::new();
    let linked = fields.iter().filter_map(|field| {
        let id = link(field)?;
        let target = *opened.entry(id).or_insert_with(|| open(id));
        Some((field.name.as_str(), target?))
    });
    linked.collect()
}

/// The open name list behind each named field of one schema.
pub(crate) struct FieldNames<'a>(Vec<(&'a str, NameReader<'a>)>);

impl<'a> FieldNames<'a> {
    /// A list that fails its check is left out, so its fields keep only their numbers.
    pub(crate) fn open(
        rom: &'a [u8],
        lists: &'a BTreeMap<String, NameListConfig>,
        fields: &'a [FieldDescriptor],
    ) -> Self {
        Self(open_links(
            fields,
            |field| field.display.names.as_deref(),
            |list| NameReader::open_in(rom, lists.get(list)?, lists).ok(),
        ))
    }

    pub(crate) fn of(&self, record: &EntityRecord) -> BTreeMap<String, String> {
        self.0
            .iter()
            .filter_map(|(field, names)| {
                let shown = match record.fields.get(*field)? {
                    FieldValue::List(items) => {
                        let resolved: Vec<String> = items
                            .iter()
                            .filter_map(|item| names.shown(number(item)?))
                            .collect();
                        (!resolved.is_empty()).then(|| resolved.join(", "))?
                    }
                    value => names.shown(number(value)?)?,
                };
                Some(((*field).to_owned(), shown))
            })
            .collect()
    }

    fn list(&self, field: &str) -> Option<&NameReader<'a>> {
        self.0.iter().find_map(|(f, l)| (*f == field).then_some(l))
    }

    /// The value's name in the game's own capitals, or the text itself.
    fn raw(&self, field: &str, record: &EntityRecord) -> Option<String> {
        match record.fields.get(field)? {
            FieldValue::Text(text) => Some(text.trim().to_owned()).filter(|t| !t.is_empty()),
            value => self.list(field)?.raw(number(value)?),
        }
    }

    fn shown_or_number(&self, field: &str, value: u32) -> String {
        shown_or_number(self.list(field), value)
    }
}

/// The Records panel says "Unknown" in the same way.
pub(super) fn shown_or_number(names: Option<&NameReader<'_>>, value: u32) -> String {
    match names {
        Some(names) => names
            .shown(value)
            .unwrap_or_else(|| format!("{value}, Unknown")),
        None => value.to_string(),
    }
}

/// The open picture set behind each pictured field of one schema.
pub(crate) struct FieldPictures<'a>(Vec<(&'a str, PictureReader<'a>)>);

impl<'a> FieldPictures<'a> {
    /// A set that fails its check is left out, so its fields have no pictures.
    pub(crate) fn open(
        rom: &'a [u8],
        sets: &'a BTreeMap<String, PictureSetConfig>,
        fields: &'a [FieldDescriptor],
    ) -> Self {
        Self(open_links(
            fields,
            |field| field.display.picture.as_deref(),
            |set| {
                let (id, config) = sets.get_key_value(set)?;
                PictureReader::open(rom, id, config).ok()
            },
        ))
    }

    fn of(
        &self,
        field: &str,
        names: &FieldNames<'_>,
        record: &EntityRecord,
    ) -> Option<OutcomePicture> {
        let (_, set) = self.0.iter().find(|(f, _)| *f == field)?;
        let id = number(record.fields.get(field)?).filter(|&id| set.has(id))?;
        Some(OutcomePicture {
            set: set.id().to_owned(),
            id,
            label: names.shown_or_number(field, id),
            field: Some(field.to_owned()),
        })
    }
}

fn number(value: &FieldValue) -> Option<u32> {
    match *value {
        FieldValue::U8(v) => Some(v.into()),
        FieldValue::U16(v) => Some(v.into()),
        FieldValue::U32(v) => Some(v),
        FieldValue::I8(v) => v.try_into().ok(),
        FieldValue::I16(v) => v.try_into().ok(),
        FieldValue::I32(v) => v.try_into().ok(),
        _ => None,
    }
}

pub(crate) fn outcome(
    table: &TableDescriptor,
    names: &FieldNames<'_>,
    pictures: &FieldPictures<'_>,
    record: &EntityRecord,
) -> Option<Outcome> {
    let cfg = table.outcome.as_ref()?;
    let known: Vec<String> = cfg
        .title
        .iter()
        .filter_map(|field| names.raw(field, record))
        .collect();
    let title = if known.is_empty() {
        // The record list's stand-in, so there is still a title to select.
        format!("#{}", record.id.as_str())
    } else {
        known.join(" ")
    };
    Some(Outcome {
        main: OutcomePiece {
            picture: cfg
                .picture
                .as_ref()
                .and_then(|field| pictures.of(field, names, record)),
            title: OutcomePart {
                text: title,
                field: cfg.title_field.clone(),
                label: None,
            },
            details: Vec::new(),
            summary: None,
        },
        members: table
            .members
            .as_ref()
            .map_or_else(Vec::new, |cfg| members(cfg, names, pictures, record)),
        place: None,
        linked: None,
        link_problem: None,
    })
}

fn member_text(field: &str, value: &FieldValue, names: &FieldNames<'_>) -> Option<String> {
    match value {
        FieldValue::Text(text) => Some(text.clone()),
        other => Some(names.shown_or_number(field, number(other)?)),
    }
}

fn members(
    cfg: &MembersConfig,
    names: &FieldNames<'_>,
    pictures: &FieldPictures<'_>,
    record: &EntityRecord,
) -> Vec<OutcomePiece> {
    let Some(title_field) = cfg.outcome_title.as_deref() else {
        return Vec::new();
    };
    let member = |slot: u8| {
        let title_key = cfg.field_name(slot, title_field);
        let title_text = member_text(&title_key, record.fields.get(&title_key)?, names)?;
        let picture = cfg
            .outcome_picture
            .as_deref()
            .and_then(|pf| pictures.of(&cfg.field_name(slot, pf), names, record));
        let mut details = Vec::new();
        if let Some(primary) = &cfg.outcome_primary {
            let key = cfg.field_name(slot, &primary.field);
            if let Some(val) = record.fields.get(&key) {
                if let Some(shown) = member_text(&key, val, names) {
                    details.push(OutcomePart {
                        text: primary.format.replace("{value}", &shown),
                        field: Some(key),
                        label: None,
                    });
                }
            }
        }
        Some(OutcomePiece {
            picture,
            title: OutcomePart {
                text: title_text,
                field: Some(title_key),
                label: None,
            },
            details,
            summary: None,
        })
    };
    (0..cfg.max_count).map_while(member).collect()
}

/// `in_use` and `learnsets` are computed lazily only when a note needs them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn notes<'r>(
    rom: &[u8],
    schema_id: &str,
    table: &TableDescriptor,
    lists: &BTreeMap<String, NameListConfig>,
    before: &EntityRecord,
    after: &EntityRecord,
    changes: &[(&EntityRecord, &EntityRecord)],
    in_use: impl Fn() -> &'r [EntityRecord],
    learnsets: impl Fn() -> Option<&'r LearnsetsReader<'r>>,
) -> Vec<OutcomeNote> {
    let note = |cfg: &NoteConfig| {
        let same = |field: &str| before.fields.get(field) == after.fields.get(field);
        if same(&cfg.when_changed) || !same(&cfg.unchanged) {
            return None;
        }
        let names = find_field(table, &cfg.unchanged)
            .ok()?
            .names
            .as_ref()
            .and_then(|list| NameReader::open(rom, lists.get(list)?).ok());
        let fill = |template: &str, value: &FieldValue| {
            if !template.contains(NAME_SLOT) {
                return Some(template.to_owned());
            }
            Some(template.replace(NAME_SLOT, &names?.shown(number(value)?)?))
        };
        let current = after.fields.get(&cfg.unchanged)?;
        let offer = cfg.offer.as_ref().and_then(|label| {
            let value = most_used(in_use(), &cfg.when_changed, &cfg.unchanged, after)
                .filter(|v| v != current)?;
            Some(FieldOffer {
                label: fill(label, &value)?,
                value,
            })
        });
        Some(OutcomeNote {
            field: cfg.unchanged.clone(),
            text: fill(&cfg.text, current)?,
            offer,
        })
    };
    let mut out: Vec<OutcomeNote> = table.notes.iter().filter_map(note).collect();
    unusual_move_notes(rom, table, lists, before, after, learnsets, &mut out);
    shared_pointer_repoint_notes(rom, schema_id, table, before, after, changes, &mut out);
    out
}

/// Warns before saving when repointing copies a shared member buffer for only the edited record.
fn shared_pointer_repoint_notes(
    rom: &[u8],
    schema_id: &str,
    table: &TableDescriptor,
    before: &EntityRecord,
    after: &EntityRecord,
    changes: &[(&EntityRecord, &EntityRecord)],
    out: &mut Vec<OutcomeNote>,
) {
    let Some(members) = table.members.as_ref() else {
        return;
    };
    let (Some(&FieldValue::Pointer(orig_ptr)), Some(&FieldValue::Pointer(new_ptr))) = (
        before.fields.get(&members.ptr_field),
        after.fields.get(&members.ptr_field),
    ) else {
        return;
    };
    if orig_ptr == 0 || new_ptr == orig_ptr {
        return;
    }
    let Ok(ptr_f) = find_field(table, &members.ptr_field) else {
        return;
    };
    let size_f = members
        .size_field
        .as_deref()
        .and_then(|name| find_field(table, name).ok());
    if members.size_field.is_some() && size_f.is_none() {
        return;
    }
    let mut untouched_peers = 0usize;
    for idx in 0..table.count {
        if idx.to_string() == after.id.as_str() {
            continue;
        }
        let Ok((start, end)) = record_span(rom.len(), table, schema_id, idx) else {
            continue;
        };
        let Some(rec) = rom.get(start..end) else {
            continue;
        };
        if let Some(size_f) = size_f {
            let Ok(FieldValue::U8(size)) = read_profile_field(rec, size_f, rom.len(), start) else {
                continue;
            };
            if size == 0 {
                continue;
            }
        }
        if matches!(
            read_profile_field(rec, ptr_f, rom.len(), start),
            Ok(FieldValue::Pointer(ptr)) if ptr == orig_ptr
        ) {
            untouched_peers += 1;
        }
    }
    let label = members.label.to_lowercase();
    let order_field = members.order_field_name();
    let note_field = if after.fields.contains_key(&order_field) {
        order_field
    } else {
        members
            .size_field
            .clone()
            .unwrap_or_else(|| members.ptr_field.clone())
    };
    if untouched_peers == 1 {
        out.push(OutcomeNote {
            field: note_field,
            text: format!(
                "Another record shares this {label}. Saving copies only this record into free space and leaves the other record unchanged."
            ),
            offer: None,
        });
    } else if untouched_peers > 1 {
        out.push(OutcomeNote {
            field: note_field,
            text: format!(
                "{untouched_peers} other records share this {label}. Saving copies only this record into free space and leaves them unchanged."
            ),
            offer: None,
        });
    } else {
        let shared_in_batch = changes.iter().any(|(other_before, _)| {
            other_before.schema_id == before.schema_id
                && other_before.id != before.id
                && other_before.fields.get(&members.ptr_field)
                    == Some(&FieldValue::Pointer(orig_ptr))
        });
        if shared_in_batch {
            out.push(OutcomeNote {
                field: note_field,
                text: format!(
                    "Another record shared this {label}. Each upgraded record gets its own copy in free space."
                ),
                offer: None,
            });
        }
    }
}

/// Non-blocking notes when a custom move falls outside the member's normal level-up learnset.
fn unusual_move_notes<'r>(
    rom: &[u8],
    table: &TableDescriptor,
    lists: &BTreeMap<String, NameListConfig>,
    before: &EntityRecord,
    after: &EntityRecord,
    learnsets: impl Fn() -> Option<&'r LearnsetsReader<'r>>,
    out: &mut Vec<OutcomeNote>,
) {
    let (Some(members), Some(derived)) = (table.members.as_ref(), table.derived.as_ref()) else {
        return;
    };
    let Some(moves_field) = derived.custom_moves_field.as_deref() else {
        return;
    };
    let mut move_names: Option<Option<NameReader<'_>>> = None;
    let mut species_names: Option<Option<NameReader<'_>>> = None;
    for slot in 0..members.max_count {
        let moves_key = members.field_name(slot, moves_field);
        let species_key = members.field_name(slot, &derived.species_field);
        let Some(FieldValue::List(after_moves)) = after.fields.get(&moves_key) else {
            continue;
        };
        if before.fields.get(&moves_key) == after.fields.get(&moves_key)
            && before.fields.get(&species_key) == after.fields.get(&species_key)
        {
            continue;
        }
        let Some(species) = after
            .fields
            .get(&species_key)
            .and_then(number)
            .and_then(|v| u16::try_from(v).ok())
        else {
            continue;
        };
        let Some(reader) = learnsets() else {
            return;
        };
        let Some(entries) = reader.entries(species) else {
            continue;
        };
        let mut unusual = Vec::new();
        for item in after_moves {
            let Some(move_id) = number(item).and_then(|v| u16::try_from(v).ok()) else {
                continue;
            };
            if move_id == 0 || unusual.contains(&move_id) {
                continue;
            }
            if !entries.iter().any(|&(_, id)| id == move_id) {
                unusual.push(move_id);
            }
        }
        if unusual.is_empty() {
            continue;
        }
        let m_names = move_names
            .get_or_insert_with(|| {
                lists
                    .get(&derived.move_names)
                    .and_then(|cfg| NameReader::open(rom, cfg).ok())
            })
            .as_ref();
        let s_names = species_names
            .get_or_insert_with(|| {
                lists
                    .get(&derived.species_names)
                    .and_then(|cfg| NameReader::open(rom, cfg).ok())
            })
            .as_ref();
        let labels: Vec<String> = unusual
            .into_iter()
            .map(|id| shown_or_number(m_names, u32::from(id)))
            .collect();
        let verb = if labels.len() == 1 { "is" } else { "are" };
        let owner = s_names
            .and_then(|n| n.shown(u32::from(species)))
            .map_or_else(|| "this species's".into(), |name| format!("{name}'s"));
        out.push(OutcomeNote {
            field: moves_key,
            text: format!(
                "{} {verb} outside {owner} normal level-up learnset.",
                labels.join(", ")
            ),
            offer: None,
        });
    }
}

/// The table's records that count towards an offer: readable, and with non-empty members.
pub(crate) fn records_in_use(
    table: &TableDescriptor,
    read: impl Fn(&EntityId) -> Option<EntityRecord>,
) -> Vec<EntityRecord> {
    (0..table.count)
        .filter_map(|index| read(&EntityId::from(index.to_string())))
        .filter(|record| has_members(table, record))
        .collect()
}

/// Among other records with this one's `same_field` value, the most common `count_field` value.
/// A tie has none.
fn most_used(
    records: &[EntityRecord],
    same_field: &str,
    count_field: &str,
    edited: &EntityRecord,
) -> Option<FieldValue> {
    let shared = edited.fields.get(same_field);
    let others = records
        .iter()
        .filter(|r| r.fields.get(same_field) == shared && r.id != edited.id);
    let mut uses: BTreeMap<u32, (usize, &FieldValue)> = BTreeMap::new();
    for value in others.filter_map(|r| r.fields.get(count_field)) {
        if let Some(key) = number(value) {
            uses.entry(key).or_insert((0, value)).0 += 1;
        }
    }
    let most = uses.values().map(|(count, _)| *count).max()?;
    let mut top = uses.into_values().filter(|(count, _)| *count == most);
    let (_, value) = top.next()?;
    top.next().is_none().then(|| value.clone())
}

/// True for a table whose records never have members.
fn has_members(table: &TableDescriptor, record: &EntityRecord) -> bool {
    table.members.as_ref().is_none_or(|members| {
        let Some(size_field) = members.size_field.as_deref() else {
            return true;
        };
        let size = record.fields.get(size_field).and_then(number);
        size.is_some_and(|size| size > 0)
    })
}

/// Computes dynamic count limits for a member table using rev-0 free-space availability.
#[allow(clippy::too_many_arguments)]
pub(crate) fn member_limits(
    rom: &[u8],
    rec: &[u8],
    table: &TableDescriptor,
    members: &MembersConfig,
    rec_start: usize,
    record: &EntityRecord,
    free_space: &[FreeSpaceRange],
    session: Option<&AllocationSession<'_>>,
    ptr_counts: &BTreeMap<u32, usize>,
) -> BTreeMap<String, FieldLimit> {
    let Some(size_field) = members.size_field.as_deref() else {
        return BTreeMap::new();
    };
    let Some(&FieldValue::U8(size)) = record.fields.get(size_field) else {
        return BTreeMap::new();
    };
    if size == 0 {
        let limit = FieldLimit {
            min: Some(0),
            max: Some(0),
            reason: Some(format!("No {}", members.label.to_lowercase())),
        };
        return BTreeMap::from([(size_field.to_owned(), limit)]);
    }
    if free_space.is_empty() {
        if size >= members.max_count {
            return BTreeMap::new();
        }
        let limit = FieldLimit {
            min: Some(i64::from(size.min(members.min_count))),
            max: Some(i64::from(size)),
            reason: Some(match size {
                1 => "1 of 1, can't grow yet".into(),
                _ => format!("Can't grow past {size} yet"),
            }),
        };
        return BTreeMap::from([(size_field.to_owned(), limit)]);
    }
    let min = Some(i64::from(size.min(members.min_count)));
    let Some(session) = session else {
        let limit = FieldLimit {
            min,
            max: Some(i64::from(size)),
            reason: Some("Free space cannot be checked without the original game file".into()),
        };
        return BTreeMap::from([(size_field.to_owned(), limit)]);
    };
    let Ok(info) = resolve_members(rom, rec, table, members, rec_start) else {
        let limit = FieldLimit {
            min,
            max: Some(i64::from(size)),
            reason: Some("Not enough free space left in this game file".into()),
        };
        return BTreeMap::from([(size_field.to_owned(), limit)]);
    };
    let is_shared = ptr_counts.get(&info.ptr).copied().unwrap_or(0) > 1;
    let orig_bytes = info.total_bytes(members);
    if is_shared
        && !orig_bytes.is_some_and(|bytes| session.can_allocate(bytes, DEFAULT_FREE_SPACE_ALIGN))
    {
        let limit = FieldLimit {
            min: Some(i64::from(size)),
            max: Some(i64::from(size)),
            reason: Some(
                session
                    .blocked()
                    .unwrap_or(crate::adapters::gen3::members::SHARED_COPY_NO_FREE_SPACE)
                    .into(),
            ),
        };
        return BTreeMap::from([(size_field.to_owned(), limit)]);
    }
    let mut max_fit = size;
    for candidate in (size.saturating_add(1))..=members.max_count {
        let fits = usize::from(candidate)
            .checked_mul(info.layout.stride)
            .is_some_and(|bytes| session.can_allocate(bytes, DEFAULT_FREE_SPACE_ALIGN));
        if fits {
            max_fit = candidate;
        } else {
            break;
        }
    }
    let reason = (max_fit < members.max_count).then(|| {
        let blocked = session.blocked();
        blocked
            .unwrap_or("Not enough free space left in this game file")
            .into()
    });
    let limit = FieldLimit {
        min,
        max: Some(i64::from(max_fit)),
        reason,
    };
    BTreeMap::from([(size_field.to_owned(), limit)])
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use crate::adapters::gen3_engine::tests::{
        retail_emerald, synthetic_emerald_fixture, CLASS_NAMES_AT, SPECIES_NAMES_AT,
    };
    use crate::adapters::gen3_engine::{
        decode_gen3_text, encode_gen3_text, Gen3Adapter, EMERALD_EN_1_0_TOML,
    };
    use crate::sdk::{
        EntityId, EntityRecord, FieldLimit, FieldOffer, FieldValue, GameAdapter, Outcome,
        OutcomeNote, OutcomePart, PlatformAdapter, RecordView,
    };

    use super::number;

    fn view(adapter: &Gen3Adapter, rom: &[u8], id: &str) -> RecordView {
        adapter
            .view_entity(rom, "trainers", &EntityId::from(id))
            .expect("view")
    }

    fn limit(min: i64, max: i64, reason: &str) -> Option<FieldLimit> {
        Some(FieldLimit {
            min: Some(min),
            max: Some(max),
            reason: Some(reason.into()),
        })
    }

    #[test]
    fn a_party_cannot_exceed_its_own_size() {
        let (mut rom, adapter) = synthetic_emerald_fixture();
        let size = |rom: &[u8], id: &str| view(&adapter, rom, id).limits.get("party_size").cloned();
        assert_eq!(size(&rom, "2"), limit(1, 1, "1 of 1, can't grow yet"));
        assert_eq!(size(&rom, "1"), limit(1, 2, "Can't grow past 2 yet"));

        // Six is all the table allows, so this record adds nothing to the schema.
        rom[0x0400 + 40 + 32] = 6;
        assert!(view(&adapter, &rom, "1").limits.is_empty());
    }

    #[test]
    fn an_empty_party_has_no_size_limit_to_break() {
        let (rom, adapter) = synthetic_emerald_fixture();
        let limits = view(&adapter, &rom, "0").limits;
        assert_eq!(limits.get("party_size").cloned(), limit(0, 0, "No party"));
    }

    #[test]
    fn party_members_are_named_when_their_list_has_them() {
        let (mut rom, adapter) = synthetic_emerald_fixture();
        rom[0x0800 + 4..0x0800 + 6].copy_from_slice(&1u16.to_le_bytes());
        let names = view(&adapter, &rom, "1").names;
        assert_eq!(
            names.get("party_0_species").map(String::as_str),
            Some("Emberfox")
        );
        assert_eq!(names.get("party_1_species"), None);
    }

    fn outcome(adapter: &Gen3Adapter, rom: &[u8], id: &str) -> Outcome {
        view(adapter, rom, id).outcome.expect("outcome")
    }

    fn part(text: &str, field: &str) -> OutcomePart {
        OutcomePart {
            text: text.into(),
            field: Some(field.into()),
            label: None,
        }
    }

    #[test]
    fn an_outcome_names_what_each_part_is_driven_by() {
        let (mut rom, adapter) = synthetic_emerald_fixture();
        rom[0x0800 + 4..0x0800 + 6].copy_from_slice(&1u16.to_le_bytes());

        let may = outcome(&adapter, &rom, "1");
        assert_eq!(may.main.title, part("GUARD MAY", "trainer_class"));
        assert_eq!(may.main.picture, None);
        let [first, second] = &may.members[..] else {
            panic!("expected two members, got {:?}", may.members);
        };
        assert_eq!(first.title, part("Emberfox", "party_0_species"));
        assert_eq!(first.details, [part("Lv 15", "party_0_lvl")]);
        assert_eq!(first.picture, None);
        assert_eq!(second.title, part("280, Unknown", "party_1_species"));
        assert!(outcome(&adapter, &rom, "0").members.is_empty());

        // With no working list, the number is all there is to say.
        rom[SPECIES_NAMES_AT..SPECIES_NAMES_AT + 11].fill(0xBB);
        let may = outcome(&adapter, &rom, "1");
        assert_eq!(may.members[0].title, part("1", "party_0_species"));
    }

    #[test]
    fn an_unnamed_class_leaves_just_the_trainer_name() {
        let (mut rom, adapter) = synthetic_emerald_fixture();
        rom[CLASS_NAMES_AT..CLASS_NAMES_AT + 13].fill(0xBB);
        let title = |id: &str| outcome(&adapter, &rom, id).main.title;
        assert_eq!(title("1"), part("MAY", "trainer_class"));
        // Trainer 0 has no name either, so it reads as it does in the list.
        assert_eq!(title("0"), part("#0", "trainer_class"));
    }

    const CLASS: usize = 1;
    const PICTURE: usize = 3;

    /// Trainer 1 moves from class 1 to class 2, whose other trainers have these pictures.
    /// Trainers 5 (damaged) and 6 (no party) are in class 2 too, with picture 0.
    fn notes_for(classmates: [u8; 3], picture: (u8, u8)) -> Vec<OutcomeNote> {
        let (mut rom, adapter) = synthetic_emerald_fixture();
        let mut profile = adapter.profile().clone();
        let trainers = profile.tables.records.get_mut("trainers").expect("table");
        trainers.count = 7;
        let adapter = Gen3Adapter::from_profile(profile).expect("adapter");
        let at = |id: usize, byte: usize| 0x0400 + id * 40 + byte;
        for (id, pic) in (2..).zip(classmates) {
            rom[at(id, CLASS)] = if pic == NOT_A_CLASSMATE { 1 } else { 2 };
            rom[at(id, PICTURE)] = pic;
        }
        for id in [3, 4] {
            rom.copy_within(at(2, 32)..at(2, 40), at(id, 32));
        }
        rom[at(5, 0)] = 0xFF;
        rom[at(5, CLASS)] = 2;
        rom[at(6, CLASS)] = 2;
        assert!(adapter.read_entity(&rom, "trainers", &"5".into()).is_err());
        assert!(outcome(&adapter, &rom, "4").members.len() == 1);

        let read = |rom: &[u8]| adapter.read_entity(rom, "trainers", &"1".into());
        rom[at(1, PICTURE)] = picture.0;
        let before = read(&rom).expect("before");
        rom[at(1, CLASS)] = 2;
        rom[at(1, PICTURE)] = picture.1;
        let after = read(&rom).expect("after");
        assert!(adapter.notes(&rom, &before, &before).is_empty());
        adapter.notes(&rom, &before, &after)
    }

    const NOT_A_CLASSMATE: u8 = 99;
    const UNNAMED: u8 = 200;

    fn still_the_hiker(offer: Option<(&str, u8)>) -> Vec<OutcomeNote> {
        vec![OutcomeNote {
            field: "trainer_pic".into(),
            text: "Still the Hiker picture.".into(),
            offer: offer.map(|(label, value)| FieldOffer {
                label: label.into(),
                value: FieldValue::U8(value),
            }),
        }]
    }

    #[test]
    fn a_note_offers_the_picture_most_of_that_class_use() {
        // Counting the edited, the damaged or the empty trainer would make this a tie.
        assert_eq!(
            notes_for([11, 0, 11], (0, 0)),
            still_the_hiker(Some(("Use Black Belt", 11)))
        );
    }

    #[test]
    fn a_tie_or_an_unused_class_has_a_note_without_an_offer() {
        let none = NOT_A_CLASSMATE;
        assert_eq!(notes_for([11, 5, none], (0, 0)), still_the_hiker(None));
        assert_eq!(notes_for([none; 3], (0, 0)), still_the_hiker(None));
        // Most of the class already use this picture.
        assert_eq!(notes_for([0, 0, 11], (0, 0)), still_the_hiker(None));
    }

    #[test]
    fn a_note_or_offer_never_shows_a_number_for_a_missing_name() {
        assert_eq!(notes_for([UNNAMED; 3], (0, 0)), still_the_hiker(None));
        assert!(notes_for([11; 3], (UNNAMED, UNNAMED)).is_empty());
    }

    #[test]
    fn changing_the_picture_too_removes_the_note() {
        assert!(!notes_for([11; 3], (0, 0)).is_empty());
        assert!(notes_for([11; 3], (0, 5)).is_empty());
    }

    #[test]
    fn a_profile_whose_outcome_or_note_names_an_unknown_field_is_refused() {
        for (key, value) in [
            ("picture", "\"trainer_pic\""),
            ("title", "[\"trainer_class\", \"trainer_name\"]"),
            ("title_field", "\"trainer_class\""),
            ("when_changed", "\"trainer_class\""),
            ("unchanged", "\"trainer_pic\""),
        ] {
            let wrong = if key == "title" {
                "[\"nope\"]"
            } else {
                "\"nope\""
            };
            let profile = EMERALD_EN_1_0_TOML.replace(
                &format!("\n{key} = {value}\n"),
                &format!("\n{key} = {wrong}\n"),
            );
            let refused = Gen3Adapter::from_toml(&profile).err();
            let message = refused.map(|e| e.to_string()).unwrap_or_default();
            assert!(message.contains("unknown field 'nope'"), "{key}: {message}");
        }
    }

    #[test]
    fn a_note_that_needs_a_name_but_has_no_list_is_refused() {
        let load = |text: &str, offer: Option<&str>| {
            let (_, adapter) = synthetic_emerald_fixture();
            let mut profile = adapter.profile().clone();
            let trainers = profile.tables.records.get_mut("trainers").expect("table");
            let picture = trainers.fields.iter_mut().find(|f| f.name == "trainer_pic");
            picture.expect("picture field").names = None;
            trainers.notes[0].text = text.into();
            trainers.notes[0].offer = offer.map(Into::into);
            Gen3Adapter::from_profile(profile)
        };
        assert!(load("Still the {name} picture.", None).is_err());
        assert!(load("The picture stayed.", Some("Use {name}")).is_err());
        assert!(load("The picture stayed.", Some("Use theirs")).is_ok());
    }

    #[test]
    fn gen3_unusual_custom_move_emits_non_blocking_outcome_note_while_gap_or_zero_moves_refused() {
        let (mut rom, adapter) = crate::adapters::gen3::derived::tests::derived_practice_fixture();

        // Switch trainer 2 (flags=3, party 0x0900) to species 2 (CRAB, learns moves 3 and 5).
        rom[0x0900 + 4..0x0900 + 6].copy_from_slice(&2u16.to_le_bytes());
        rom[0x0900 + 8..0x0900 + 10].copy_from_slice(&3u16.to_le_bytes());
        rom[0x0900 + 10..0x0900 + 12].copy_from_slice(&0u16.to_le_bytes());
        let mut profile = adapter.profile().clone();
        rom[0xBD] = crate::homebrew_fixture::compute_header_checksum(&rom);
        profile.base_sha256 = crate::adapters::gba_platform::GbaPlatformAdapter::new()
            .probe_header(&rom)
            .expect("probe")
            .sha256;
        let adapter = Gen3Adapter::from_profile(profile).expect("adapter");

        let before = adapter
            .read_entity(&rom, "trainers", &"2".into())
            .expect("before");

        // Picking a move inside CRAB's learnset (5 = Shield): stages cleanly, zero unusual-move notes.
        let normal_edit = crate::sdk::StagedEdit {
            schema_id: "trainers".into(),
            id: "2".into(),
            changes: BTreeMap::from([(
                "party_0_moves".into(),
                FieldValue::List(vec![FieldValue::U16(3), FieldValue::U16(5)]),
            )]),
        };
        let normal_patches = adapter
            .stage_edit(&rom, &normal_edit)
            .expect("stage normal");
        let mut normal_rom = rom.clone();
        for p in &normal_patches {
            normal_rom[p.offset..p.offset + p.bytes.len()].copy_from_slice(&p.bytes);
        }
        let after_normal = adapter
            .read_entity(&normal_rom, "trainers", &"2".into())
            .expect("after normal");
        assert!(adapter
            .notes(&normal_rom, &before, &after_normal)
            .is_empty());

        // Picking a move outside CRAB's level-up learnset (6 = Bolt): stages cleanly (non-blocking!) and emits note.
        let unusual_edit = crate::sdk::StagedEdit {
            schema_id: "trainers".into(),
            id: "2".into(),
            changes: BTreeMap::from([(
                "party_0_moves".into(),
                FieldValue::List(vec![FieldValue::U16(3), FieldValue::U16(6)]),
            )]),
        };
        let unusual_patches = adapter
            .stage_edit(&rom, &unusual_edit)
            .expect("unusual move must not be blocked");
        let mut unusual_rom = rom.clone();
        for p in &unusual_patches {
            unusual_rom[p.offset..p.offset + p.bytes.len()].copy_from_slice(&p.bytes);
        }
        let after_unusual = adapter
            .read_entity(&unusual_rom, "trainers", &"2".into())
            .expect("after unusual");
        let notes = adapter.notes(&unusual_rom, &before, &after_unusual);
        assert_eq!(
            notes,
            vec![OutcomeNote {
                field: "party_0_moves".into(),
                text: "Bolt is outside Crab's normal level-up learnset.".into(),
                offer: None,
            }]
        );
        // Unchanged record emits no note.
        assert!(adapter
            .notes(&unusual_rom, &after_unusual, &after_unusual)
            .is_empty());

        // Corrupting the learnset table degrades cleanly without panicking or blocking.
        let mut bad_learnsets = unusual_rom.clone();
        bad_learnsets[crate::adapters::gen3::derived::tests::LEARNSETS_PTR_AT
            ..crate::adapters::gen3::derived::tests::LEARNSETS_PTR_AT + 4]
            .fill(0);
        assert!(adapter
            .notes(&bad_learnsets, &before, &after_unusual)
            .is_empty());

        // Refusals: empty list, zero-only, gap before a move, unknown move/species/item IDs.
        for bad_change in [
            ("party_0_moves", FieldValue::List(vec![])),
            ("party_0_moves", FieldValue::List(vec![FieldValue::U16(0)])),
            (
                "party_0_moves",
                FieldValue::List(vec![FieldValue::U16(0), FieldValue::U16(3)]),
            ),
            (
                "party_0_moves",
                FieldValue::List(vec![
                    FieldValue::U16(3),
                    FieldValue::U16(0),
                    FieldValue::U16(5),
                ]),
            ),
            (
                "party_0_moves",
                FieldValue::List(vec![FieldValue::U16(355)]),
            ),
            ("party_0_species", FieldValue::U16(0)),
            ("party_0_species", FieldValue::U16(412)),
            ("party_0_held_item", FieldValue::U16(377)),
        ] {
            let err = adapter
                .stage_edit(
                    &rom,
                    &crate::sdk::StagedEdit {
                        schema_id: "trainers".into(),
                        id: "2".into(),
                        changes: BTreeMap::from([(bad_change.0.into(), bad_change.1)]),
                    },
                )
                .expect_err("illegal move/species/item must be refused");
            assert!(
                matches!(err, crate::sdk::AdapterError::ConstraintViolation { .. }),
                "{}: got {err:?}",
                bad_change.0
            );
        }
    }

    fn number_in(record: &EntityRecord, field: &str) -> u32 {
        number(&record.fields[field]).expect("number")
    }

    #[test]
    #[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
    fn every_retail_trainer_has_a_full_outcome() {
        let (rom, adapter) = retail_emerald();
        let ids: Vec<EntityId> = (0..855).map(|id: u32| id.to_string().into()).collect();
        let (mut with_party, mut member_count, mut paired) = (0, 0, 0);
        for view in adapter.view_entities(&rom, "trainers", &ids) {
            let view = view.expect("view");
            let id = view.record.id.as_str();
            let outcome = view.outcome.expect("outcome");
            let size = number_in(&view.record, "party_size") as usize;
            assert_eq!(outcome.members.len(), size, "trainer {id}");
            if size == 0 {
                continue;
            }
            with_party += 1;
            member_count += size;

            let title = &outcome.main.title.text;
            let Some(FieldValue::Text(name)) = view.record.fields.get("trainer_name") else {
                panic!("trainer {id} has no name field");
            };
            let class = title.strip_suffix(name.as_str()).unwrap_or_default();
            assert!(class.trim().len() > 1 && !name.is_empty(), "{id}: {title}");
            assert!(!title.contains("  "), "{id} lost a letter: {title}");
            paired += usize::from(name.contains('&'));

            for (slot, member) in outcome.members.iter().enumerate() {
                let species = format!("party_{slot}_species");
                assert_eq!(Some(&member.title.text), view.names.get(&species), "{id}");
                assert!(member.title.text.chars().any(char::is_alphabetic), "{id}");
                let level = number_in(&view.record, &format!("party_{slot}_lvl"));
                assert!((1..=100).contains(&level), "{id} level {level}");
                assert_eq!(member.details[0].text, format!("Lv {level}"));
            }
        }
        println!("{with_party} with a party, {member_count} members, {paired} paired names");
        assert_eq!((with_party, member_count, paired), (854, 1825, 49));
    }

    #[test]
    #[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
    fn every_retail_trainer_name_is_written_back_unchanged() {
        let (rom, adapter) = retail_emerald();
        let table = &adapter.profile().tables.records["trainers"];
        for id in 0..855 {
            let start = table.offset + id * table.record_size + 4;
            let stored = &rom[start..start + 12];
            let written = encode_gen3_text(&decode_gen3_text(stored), 12);
            assert_eq!(written.expect("encode"), stored, "trainer {id}");
        }
    }

    #[test]
    #[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
    fn every_retail_class_gets_the_right_offer() {
        let (mut rom, adapter) = retail_emerald();
        let table = &adapter.profile().tables.records["trainers"];
        let class_at = |id: usize| table.offset + id * table.record_size + CLASS;
        let trainers: Vec<EntityRecord> = (0..table.count)
            .map(|id| {
                let id = id.to_string().into();
                adapter.read_entity(&rom, "trainers", &id).expect("read")
            })
            .collect();
        let picture_names: BTreeMap<u32, String> = adapter
            .name_list(&rom, "trainer_pictures")
            .expect("pictures")
            .into_iter()
            .map(|entry| (entry.value, entry.name))
            .collect();

        let (mut offers, mut ties, mut unused) = (0, Vec::new(), Vec::new());
        for class in 0..66u8 {
            let mut uses: BTreeMap<u32, usize> = BTreeMap::new();
            let mut seen = BTreeSet::new();
            for trainer in &trainers {
                if number_in(trainer, "trainer_class") != u32::from(class) {
                    continue;
                }
                let picture = number_in(trainer, "trainer_pic");
                seen.insert(picture);
                if number_in(trainer, "party_size") > 0 {
                    *uses.entry(picture).or_default() += 1;
                }
            }
            let most = uses.values().max().copied();
            let common: BTreeSet<u32> = uses
                .iter()
                .filter(|(_, count)| Some(**count) == most)
                .map(|(picture, _)| *picture)
                .collect();

            // Someone from another class whose picture no record of this class has, blank ones included.
            let (id, before) = trainers
                .iter()
                .enumerate()
                .find(|(_, t)| {
                    number_in(t, "trainer_class") != u32::from(class)
                        && !seen.contains(&number_in(t, "trainer_pic"))
                })
                .expect("a trainer to change");
            let original = std::mem::replace(&mut rom[class_at(id)], class);
            let after = adapter.read_entity(&rom, "trainers", &before.id);
            let notes = adapter.notes(&rom, before, &after.expect("after"));
            rom[class_at(id)] = original;

            let [note] = &notes[..] else {
                panic!("class {class}: expected one note, got {notes:?}");
            };
            let kept = &picture_names[&number_in(before, "trainer_pic")];
            assert_eq!(note.text, format!("Still the {kept} picture."));
            let offered = note.offer.as_ref().map(|offer| {
                let picture = number(&offer.value).expect("picture number");
                assert_eq!(offer.label, format!("Use {}", picture_names[&picture]));
                picture
            });
            match common.len() {
                0 => unused.push(class),
                1 => offers += 1,
                _ => ties.push(class),
            }
            let expected = common.first().copied().filter(|_| common.len() == 1);
            assert_eq!(offered, expected, "class {class}");
        }
        println!("{offers} offers, ties {ties:?}, unused {unused:?}");
        assert_eq!(offers, 58);
        assert_eq!(ties, [31, 32, 35, 50, 52, 65]);
        assert_eq!(unused, [0, 1]);
    }
}
