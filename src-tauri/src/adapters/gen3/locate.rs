//! Finds which typed fields a set of ROM bytes belongs to.

use std::ops::Range;

use crate::adapters::gen3::event_lists::OBJECT_EVENT_SIZE;
use crate::adapters::gen3::event_records::{list_events, EventKind};
use crate::adapters::gen3::events::{
    parse_map_event_id, resolve_event_list, resolve_object_events, resolve_trainer_from_script,
    MapEventsConfig,
};
use crate::adapters::gen3::map::{resolve_map_header_offset, u32_at, MapTableConfig};
use crate::adapters::gen3::map_names::MapNames;
use crate::adapters::gen3::members::resolve_members;
use crate::adapters::gen3::names::{NameListConfig, NameReader};
use crate::adapters::gen3_engine::{find_field, record_label_in, record_span, TableDescriptor};
use crate::sdk::{AdapterError, EntityId, FieldLocation};

/// (field, offset, length) in a map header. Shared art and layouts are left unnamed.
const MAP_HEADER_FIELDS: &[(&str, usize, usize)] = &[
    ("music", 0x10, 2),
    ("layout_id", 0x12, 2),
    ("region_map_section_id", 0x14, 1),
];

/// (field, offset, length) in a character record.
pub(super) const OBJECT_EVENT_FIELDS: &[(&str, usize, usize)] = &[
    ("local_id", 0, 1),
    ("graphics_id", 1, 1),
    ("x", 4, 2),
    ("y", 6, 2),
    ("elevation", 8, 1),
    ("movement_type", 9, 1),
    ("trainer_type", TRAINER_TYPE_AT, TRAINER_TYPE_LEN),
    ("trainer_range", 0x0E, 2),
    ("script_ptr", 0x10, 4),
    // Pointing at another script can also change who the character battles.
    ("linked_trainer", 0x10, 4),
    ("flag_id", 0x14, 2),
];
const TRAINER_TYPE_AT: usize = 0x0C;
const TRAINER_TYPE_LEN: usize = 2;
/// Opcode and battle type, which decide if a trainer is linked; its id follows.
const BATTLE_PREFIX_LEN: usize = 2;
const TRAINER_ID_LEN: usize = 2;

fn touches(ranges: &[Range<usize>], start: usize, len: usize) -> bool {
    let next = ranges.partition_point(|r| r.end <= start);
    ranges
        .get(next)
        .is_some_and(|r| r.start < start.saturating_add(len))
}

/// Keeps the parts of one record that are in `ranges`.
struct Record<'a> {
    ranges: &'a [Range<usize>],
    hits: Vec<(String, Range<usize>, bool)>,
}

impl<'a> Record<'a> {
    fn new(ranges: &'a [Range<usize>]) -> Self {
        Self {
            ranges,
            hits: Vec::new(),
        }
    }

    fn field(&mut self, name: impl Into<String>, start: usize, len: usize) {
        self.hit(name, start, len, true);
    }

    fn hit(&mut self, name: impl Into<String>, start: usize, len: usize, stored: bool) {
        if touches(self.ranges, start, len) {
            self.hits
                .push((name.into(), start..start.saturating_add(len), stored));
        }
    }

    fn fields(&mut self, layout: &[(&str, usize, usize)], record_start: usize) {
        for &(name, offset, len) in layout {
            self.field(name, record_start.saturating_add(offset), len);
        }
    }

    fn finish(self, schema_id: &str, id: String, label: String, out: &mut Vec<FieldLocation>) {
        for (field, bytes, stored) in self.hits {
            out.push(FieldLocation {
                schema_id: schema_id.to_owned(),
                id: EntityId::from(id.as_str()),
                entity_label: label.clone(),
                field,
                bytes,
                stored,
            });
        }
    }
}

pub(crate) fn locate_record_fields(
    rom: &[u8],
    schema_id: &str,
    table: &TableDescriptor,
    name_lists: &std::collections::BTreeMap<String, NameListConfig>,
    ranges: &[Range<usize>],
    out: &mut Vec<FieldLocation>,
) -> Result<(), AdapterError> {
    let label_reader = table
        .label_name_list
        .as_deref()
        .and_then(|id| name_lists.get(id))
        .and_then(|cfg| NameReader::open_in(rom, cfg, name_lists).ok());
    for idx in 0..table.count {
        let (start, end) = record_span(rom.len(), table, schema_id, idx)?;
        let rec = rom.get(start..end).unwrap_or_default();
        let mut record = Record::new(ranges);
        for f in &table.fields {
            record.field(
                f.name.as_str(),
                start.saturating_add(f.offset),
                f.effective_length(),
            );
        }
        if let Some(members) = &table.members {
            if let Some(flags_name) = members.flags_field.as_deref() {
                if let Ok(flags_f) = find_field(table, flags_name) {
                    for up in &members.upgrades {
                        record.field(up.field.as_str(), start.saturating_add(flags_f.offset), 1);
                    }
                }
            }
            let resolved = resolve_members(rom, rec, table, members, start)?;
            for slot in 0..resolved.size {
                let member = resolved
                    .offset
                    .saturating_add(usize::from(slot).saturating_mul(resolved.layout.stride));
                for mf in &members.fields {
                    if let Some(&rel_off) = resolved.layout.fields.get(&mf.name) {
                        record.field(
                            members.field_name(slot, &mf.name),
                            member.saturating_add(rel_off),
                            mf.effective_length(),
                        );
                    }
                }
            }
            if members.terminator_u16.is_some() {
                let term_off = resolved.offset.saturating_add(
                    usize::from(resolved.size).saturating_mul(resolved.layout.stride),
                );
                record.field(members.ptr_field.as_str(), term_off, 2);
            }
        }
        if !record.hits.is_empty() {
            let label = record_label_in(rec, table, idx, rom.len(), start, label_reader.as_ref())?;
            record.finish(schema_id, idx.to_string(), label, out);
        }
    }
    Ok(())
}

/// Doors and triggers. People are in `locate_map_fields`.
pub(crate) fn locate_events(
    rom: &[u8],
    maps: &MapTableConfig,
    names: &MapNames,
    kind: EventKind,
    ranges: &[Range<usize>],
    out: &mut Vec<FieldLocation>,
) -> Result<(), AdapterError> {
    let size = kind.list().entry_size;
    for found in list_events(rom, maps, names, kind)? {
        let (bank, index, nth) = parse_map_event_id(&found.id, maps)?;
        let (first, _) = resolve_event_list(rom, maps, bank, index, kind.list())?;
        let mut record = Record::new(ranges);
        let start = first.saturating_add(nth.saturating_mul(size));
        record.fields(kind.stored(), start);
        record.finish(kind.schema_id(), found.id.0, found.label, out);
    }
    Ok(())
}

/// `events` is the character table's settings and the number of trainers it can link to.
pub(crate) fn locate_map_fields(
    rom: &[u8],
    maps: &MapTableConfig,
    events: Option<(&MapEventsConfig, usize)>,
    names: &MapNames,
    ranges: &[Range<usize>],
    out: &mut Vec<FieldLocation>,
) -> Result<(), AdapterError> {
    for (bank, &count) in maps.bank_sizes.iter().enumerate() {
        for map_idx in 0..count {
            let header = resolve_map_header_offset(rom, maps, bank, map_idx)?;
            let id = format!("{bank}:{map_idx}");
            let mut record = Record::new(ranges);
            record.fields(MAP_HEADER_FIELDS, header);
            record.finish("maps", id.clone(), names.map_name(bank, map_idx), out);

            let Some((cfg, trainer_count)) = events else {
                continue;
            };
            let (first, bytes) = resolve_object_events(rom, maps, bank, map_idx)?;
            let events = bytes.as_chunks::<OBJECT_EVENT_SIZE>().0;
            for (ev_idx, event) in events.iter().enumerate() {
                let start = first.saturating_add(ev_idx.saturating_mul(OBJECT_EVENT_SIZE));
                let (script, battle) =
                    resolve_trainer_from_script(rom, u32_at(event, 0x10)?, cfg, trainer_count);
                let mut record = Record::new(ranges);
                record.fields(OBJECT_EVENT_FIELDS, start);
                // The type decides whether they have a sight range at all.
                let type_at = start.saturating_add(TRAINER_TYPE_AT);
                record.hit("trainer_range", type_at, TRAINER_TYPE_LEN, false);
                if let Some(battle) = &battle {
                    // Any byte up to the id can stop the script from reaching this battle.
                    let script = script as usize;
                    let lead_in = battle.script_pos.saturating_add(BATTLE_PREFIX_LEN);
                    let id_at = script.saturating_add(lead_in);
                    record.hit("linked_trainer", script, lead_in, false);
                    record.field("linked_trainer", id_at, TRAINER_ID_LEN);
                }
                let label = names.person_on_map((bank, map_idx), event[0], battle.as_ref());
                record.finish("map_events", format!("{id}:{ev_idx}"), label, out);
            }
        }
    }
    Ok(())
}
