use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::adapters::gen3::field_codec::{read_le_word, FieldSpecRef};
use crate::adapters::gen3::members::{resolve_members, MemberField};
use crate::adapters::gen3::names::{NameListConfig, NameLookupTable};
use crate::adapters::gen3_engine::{
    record_span, ProfileField, ProfileFieldKind, ProfileLoadError, TableDescriptor,
};
use crate::sdk::{DerivedValue, EntityId, EntityRecord, RecordRef, Shared, ValueOrigin};

fn default_true() -> bool {
    true
}

/// Declares one referencing table whose records count toward this table's `RecordView.shared`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsedByConfig {
    pub table: String,
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default)]
    pub member_fields: Vec<String>,
    #[serde(default)]
    pub lookup_list: Option<String>,
    pub label_one: String,
    pub label_many: String,
    /// Ignore target id 0 (commonly "None") when true.
    #[serde(default = "default_true")]
    pub ignore_zero: bool,
}

/// Declares a same-ID link to another table rendered as a derived `ValueOrigin::Record`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelatedRecordConfig {
    pub id: String,
    pub label: String,
    pub target_schema: String,
    pub link_label: String,
    #[serde(default)]
    pub group: Option<String>,
    pub reason: String,
}

pub(crate) fn validate_used_by(
    tid: &str,
    table: &TableDescriptor,
    all_tables: &BTreeMap<String, TableDescriptor>,
    name_lists: &BTreeMap<String, NameListConfig>,
) -> Result<(), ProfileLoadError> {
    for cfg in &table.used_by {
        if cfg.table.trim().is_empty()
            || cfg.label_one.trim().is_empty()
            || cfg.label_many.trim().is_empty()
        {
            return Err(ProfileLoadError(format!(
                "table '{tid}' used_by entry has empty table, label_one, or label_many"
            )));
        }
        let Some(ref_table) = all_tables.get(&cfg.table) else {
            return Err(ProfileLoadError(format!(
                "table '{tid}' used_by references unknown table '{}'",
                cfg.table
            )));
        };
        if cfg.fields.is_empty() && cfg.member_fields.is_empty() {
            return Err(ProfileLoadError(format!(
                "table '{tid}' used_by '{}' must list at least one field or member_field",
                cfg.table
            )));
        }
        for name in &cfg.fields {
            if !ref_table.fields.iter().any(|f| f.name == *name) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' used_by '{}' uses unknown field '{name}'",
                    cfg.table
                )));
            }
        }
        if !cfg.member_fields.is_empty() {
            let Some(members) = ref_table.members.as_ref() else {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' used_by '{}' specifies member_fields on a table without members",
                    cfg.table
                )));
            };
            for name in &cfg.member_fields {
                if !members.fields.iter().any(|f| f.name == *name) {
                    return Err(ProfileLoadError(format!(
                        "table '{tid}' used_by '{}' uses unknown member field '{name}'",
                        cfg.table
                    )));
                }
            }
        }
        if let Some(ref list_id) = cfg.lookup_list {
            let valid = name_lists
                .get(list_id)
                .is_some_and(|list| list.lookup.is_some());
            if !valid {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' used_by '{}' lookup_list '{list_id}' must be a lookup name list",
                    cfg.table
                )));
            }
        }
    }
    Ok(())
}

pub(crate) fn validate_related_records(
    tid: &str,
    table: &TableDescriptor,
    all_tables: &BTreeMap<String, TableDescriptor>,
) -> Result<(), ProfileLoadError> {
    let mut seen = BTreeSet::new();
    for rel in &table.related_records {
        if rel.id.trim().is_empty()
            || rel.label.trim().is_empty()
            || rel.link_label.trim().is_empty()
            || rel.reason.trim().is_empty()
        {
            return Err(ProfileLoadError(format!(
                "table '{tid}' related_records entry has empty id, label, link_label, or reason"
            )));
        }
        if !seen.insert(rel.id.as_str()) {
            return Err(ProfileLoadError(format!(
                "table '{tid}' duplicate related_records id '{}'",
                rel.id
            )));
        }
        if !all_tables.contains_key(&rel.target_schema) {
            return Err(ProfileLoadError(format!(
                "table '{tid}' related_records '{}' targets unknown table '{}'",
                rel.id, rel.target_schema
            )));
        }
    }
    Ok(())
}

pub(crate) fn derive_related_records(
    table: &TableDescriptor,
    record: &EntityRecord,
    all_tables: &BTreeMap<String, TableDescriptor>,
    table_enabled: impl Fn(&str) -> bool,
) -> Vec<DerivedValue> {
    let Ok(idx) = record.id.as_str().parse::<usize>() else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(table.related_records.len());
    for rel in &table.related_records {
        let Some(target) = all_tables.get(&rel.target_schema) else {
            continue;
        };
        if idx >= target.count || !table_enabled(&rel.target_schema) {
            continue;
        }
        out.push(DerivedValue {
            id: rel.id.clone(),
            label: rel.label.clone(),
            value: rel.link_label.clone(),
            items: Vec::new(),
            member: None,
            group: rel.group.clone(),
            reason: rel.reason.clone(),
            decided_by: vec![ValueOrigin::Record {
                record: RecordRef {
                    schema_id: rel.target_schema.clone(),
                    id: record.id.clone(),
                },
                label: rel.link_label.clone(),
            }],
        });
    }
    out
}

struct PreparedUsedBy<'a> {
    table_id: &'a str,
    table: &'a TableDescriptor,
    cfg: &'a UsedByConfig,
    fields: Vec<&'a ProfileField>,
    member_fields: Vec<&'a MemberField>,
    lookup: Option<&'a NameLookupTable>,
}

/// Scans enabled referencing tables in raw ROM bytes to compute `RecordView.shared`.
pub(crate) struct ReverseUsageReader<'a> {
    rom: &'a [u8],
    sources: Vec<PreparedUsedBy<'a>>,
}

impl<'a> ReverseUsageReader<'a> {
    pub(crate) fn open(
        rom: &'a [u8],
        table: &'a TableDescriptor,
        all_tables: &'a BTreeMap<String, TableDescriptor>,
        name_lists: &'a BTreeMap<String, NameListConfig>,
        table_enabled: impl Fn(&str) -> bool,
    ) -> Option<Self> {
        if table.used_by.is_empty() {
            return None;
        }
        let mut sources = Vec::with_capacity(table.used_by.len());
        for cfg in &table.used_by {
            if !table_enabled(&cfg.table) {
                continue;
            }
            let Some((table_id, ref_table)) = all_tables.get_key_value(&cfg.table) else {
                continue;
            };
            let fields: Vec<&'a ProfileField> = cfg
                .fields
                .iter()
                .filter_map(|name| ref_table.fields.iter().find(|f| f.name == *name))
                .collect();
            let member_fields: Vec<&'a MemberField> = ref_table
                .members
                .as_ref()
                .map(|m| {
                    cfg.member_fields
                        .iter()
                        .filter_map(|name| m.fields.iter().find(|f| f.name == *name))
                        .collect()
                })
                .unwrap_or_default();
            let lookup = cfg
                .lookup_list
                .as_deref()
                .and_then(|id| name_lists.get(id))
                .and_then(|nl| nl.lookup.as_ref());
            sources.push(PreparedUsedBy {
                table_id: table_id.as_str(),
                table: ref_table,
                cfg,
                fields,
                member_fields,
                lookup,
            });
        }
        (!sources.is_empty()).then_some(Self { rom, sources })
    }

    pub(crate) fn shared(&self, record: &EntityRecord) -> Option<Shared> {
        let target_id: u32 = record.id.as_str().parse().ok()?;
        let mut parts = Vec::new();
        let mut records = Vec::new();
        for src in &self.sources {
            if target_id == 0 && src.cfg.ignore_zero {
                continue;
            }
            let mut count = 0usize;
            for idx in 0..src.table.count {
                if record_uses_target(self.rom, src, idx, target_id) {
                    count += 1;
                    records.push(RecordRef {
                        schema_id: src.table_id.to_owned(),
                        id: EntityId::from(idx.to_string()),
                    });
                }
            }
            if count > 0 {
                let label = if count == 1 {
                    &src.cfg.label_one
                } else {
                    &src.cfg.label_many
                };
                parts.push(format!("{count} {label}"));
            }
        }
        if parts.is_empty() {
            return None;
        }
        Some(Shared {
            text: format!("Used by {}", parts.join(", ")),
            records,
        })
    }
}

fn record_uses_target(rom: &[u8], src: &PreparedUsedBy<'_>, idx: usize, target_id: u32) -> bool {
    let Ok((start, end)) = record_span(rom.len(), src.table, src.table_id, idx) else {
        return false;
    };
    let Some(rec) = rom.get(start..end) else {
        return false;
    };
    for field in &src.fields {
        if field_matches_target(rom, rec, field.offset, field.spec(), src.lookup, target_id) {
            return true;
        }
    }
    if src.member_fields.is_empty() {
        return false;
    }
    let Some(members) = src.table.members.as_ref() else {
        return false;
    };
    let Ok(info) = resolve_members(rom, rec, src.table, members, start) else {
        return false;
    };
    if info.size == 0 {
        return false;
    }
    for slot in 0..info.size {
        let Some(entry_off) = info
            .offset
            .checked_add(usize::from(slot).saturating_mul(info.layout.stride))
        else {
            break;
        };
        let Some(entry_end) = entry_off.checked_add(info.layout.stride) else {
            break;
        };
        let Some(entry) = rom.get(entry_off..entry_end) else {
            break;
        };
        for mf in &src.member_fields {
            let Some(&rel_off) = info.layout.fields.get(&mf.name) else {
                continue;
            };
            if field_matches_target(rom, entry, rel_off, mf.spec(), src.lookup, target_id) {
                return true;
            }
        }
    }
    false
}

fn field_matches_target(
    rom: &[u8],
    buf: &[u8],
    rel_offset: usize,
    spec: FieldSpecRef<'_>,
    lookup: Option<&NameLookupTable>,
    target_id: u32,
) -> bool {
    let matches_raw = |raw: u32| -> bool {
        let resolved = match lookup {
            Some(tbl) => tbl.lookup_id(rom, raw),
            None => Some(raw),
        };
        resolved == Some(target_id)
    };
    if spec.kind == ProfileFieldKind::List {
        let (Some(item_len), Some(max_len)) = (spec.item_length, spec.max_len) else {
            return false;
        };
        let empty = spec.empty_value;
        for i in 0..max_len {
            let Some(at) = rel_offset.checked_add(i.saturating_mul(item_len)) else {
                break;
            };
            let Some(end) = at.checked_add(item_len) else {
                break;
            };
            let Some(slice) = buf.get(at..end) else {
                break;
            };
            let Ok(raw) = read_le_word(slice, spec.name) else {
                continue;
            };
            if empty.is_some_and(|e| i64::from(raw) == e) {
                continue;
            }
            if matches_raw(raw) {
                return true;
            }
        }
        return false;
    }
    let Some(end) = rel_offset.checked_add(spec.length) else {
        return false;
    };
    let Some(slice) = buf.get(rel_offset..end) else {
        return false;
    };
    let Ok(mut raw) = read_le_word(slice, spec.name) else {
        return false;
    };
    if let Some((first_bit, width)) = spec.bits {
        let mask = if width >= 32 {
            u32::MAX
        } else {
            (1u32 << width) - 1
        };
        raw = (raw >> first_bit) & mask;
    }
    matches_raw(raw)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Instant;

    use crate::adapters::gba_platform::GbaPlatformAdapter;
    use crate::adapters::gen3_engine::{encode_gen3_text, Gen3Adapter, GBA_ROM_BASE_ADDR};
    use crate::homebrew_fixture::compute_header_checksum;
    use crate::sdk::{EntityId, GameAdapter, PlatformAdapter, RecordRef, ValueOrigin};

    const ROM_SIZE: usize = 0x2000;
    const TRAINERS_AT: usize = 0x0200;
    const PARTY_0_AT: usize = 0x0300;
    const PARTY_1_AT: usize = 0x0320;
    const FACILITY_AT: usize = 0x0400;
    const FRONTIER_ITEMS_AT: usize = 0x0480;
    const SPECIES_AT: usize = 0x0500;
    const MOVES_AT: usize = 0x0600;
    const ITEMS_AT: usize = 0x0700;
    const LEARNSETS_PTR_AT: usize = 0x0800;
    const LEARNSET_DATA_AT: usize = 0x0840;
    const SPECIES_NAMES_AT: usize = 0x0900;
    const TYPE_NAMES_AT: usize = 0x0960;
    const MOVE_NAMES_AT: usize = 0x09A0;
    const ABILITY_NAMES_AT: usize = 0x0A40;

    fn write_names(rom: &mut [u8], at: usize, stride: usize, names: &[&str]) {
        for (i, name) in names.iter().enumerate() {
            let start = at + i * stride;
            let encoded = encode_gen3_text(name, stride).expect("encode name");
            rom[start..start + stride].copy_from_slice(&encoded);
        }
    }

    fn write_learnset(rom: &mut [u8], at: usize, entries: &[(u8, u16)]) {
        for (i, &(level, move_id)) in entries.iter().enumerate() {
            let packed = (u16::from(level) << 9) | (move_id & 0x01FF);
            rom[at + i * 2..at + i * 2 + 2].copy_from_slice(&packed.to_le_bytes());
        }
        let term = at + entries.len() * 2;
        rom[term..term + 2].copy_from_slice(&0xFFFFu16.to_le_bytes());
    }

    fn linked_profile_toml(sha256: &str) -> String {
        format!(
            r#"
id = "synthetic-linked"
title = "Synthetic Linked Game"
game_code = "BPEE"
base_sha256 = "{sha256}"

[signatures]
rom_size = {ROM_SIZE}
checks = [
  {{ name = "gba_game_code", offset = 0xAC, expected_hex = "42504545" }},
  {{ name = "gba_fixed_value", offset = 0xB2, expected_hex = "96" }},
]

[tables.trainers]
label = "Trainers"
offset = {TRAINERS_AT}
record_size = 40
count = 2
label_field = "trainer_name"
fields = [
  {{ name = "party_flags", label = "Party flags", kind = "u8", offset = 0, length = 1, readonly = true, technical = true }},
  {{ name = "gender", label = "Gender", kind = "u8", offset = 2, length = 1, bits = [7, 1], max = 1 }},
  {{ name = "trainer_name", label = "Name", kind = "gen3_text", offset = 4, length = 12 }},
  {{ name = "items", label = "Bag items", kind = "list", offset = 16, item_kind = "u16", item_length = 2, min_len = 0, max_len = 4, item_min = 1, item_max = 3, empty_value = 0, names = "items", link_schema = "items" }},
  {{ name = "double_battle", label = "Double battle", kind = "bool", offset = 24, length = 1 }},
  {{ name = "party_size", label = "Party size", kind = "u8", offset = 32, length = 1, min = 1, max = 6 }},
  {{ name = "party_ptr", label = "Party pointer", kind = "gba_ptr", offset = 36, length = 4, readonly = true, technical = true }},
]

[tables.trainers.members]
prefix = "party"
label = "Party"
item_label = "Member"
ptr_field = "party_ptr"
size_field = "party_size"
flags_field = "party_flags"
max_count = 6
valid_flags_mask = 3
layouts = [
  {{ flags_value = 0, stride = 8, fields = {{ lvl = 2, species = 4 }} }},
  {{ flags_value = 1, stride = 16, fields = {{ lvl = 2, species = 4, moves = 6 }} }},
  {{ flags_value = 2, stride = 8, fields = {{ lvl = 2, species = 4, held_item = 6 }} }},
  {{ flags_value = 3, stride = 16, fields = {{ lvl = 2, species = 4, held_item = 6, moves = 8 }} }},
]
fields = [
  {{ name = "species", label = "Party {{slot}} species", kind = "u16", length = 2, min = 1, max = 3, names = "species", link_schema = "species" }},
  {{ name = "lvl", label = "Party {{slot}} level", kind = "u8", length = 1, min = 1, max = 100 }},
  {{ name = "held_item", label = "Party {{slot}} item", kind = "u16", length = 2, min = 0, max = 3, names = "items", link_schema = "items" }},
  {{ name = "moves", label = "Party {{slot}} moves", kind = "list", item_kind = "u16", item_length = 2, min_len = 1, max_len = 4, item_min = 1, item_max = 4, empty_value = 0, gapless = true, names = "moves", link_schema = "moves" }},
]

[tables.trainers.derived]
trainer_name_field = "trainer_name"
gender_field = "gender"
double_battle_field = "double_battle"
species_field = "species"
level_field = "lvl"
custom_moves_bit = 0
custom_moves_field = "moves"
species_names = "species"
nature_names = "natures"
ability_names = "abilities"
move_names = "moves"
species_stats = {{ offset = {SPECIES_AT}, stride = 28, count = 4, gender_ratio_offset = 16, ability_1_offset = 22, ability_2_offset = 23 }}
learnsets = {{ offset = {LEARNSETS_PTR_AT}, count = 4 }}
species_schema = "species"
learnsets_schema = "learnsets"
moves_schema = "moves"

[tables.facility_sets]
label = "Facility sets"
offset = {FACILITY_AT}
record_size = 14
count = 2
fields = [
  {{ name = "species", label = "Species", kind = "u16", offset = 0, length = 2, min = 1, max = 3, names = "species", link_schema = "species" }},
  {{ name = "moves", label = "Moves", kind = "list", offset = 2, item_kind = "u16", item_length = 2, min_len = 1, max_len = 4, item_min = 1, item_max = 4, empty_value = 0, gapless = true, names = "moves", link_schema = "moves" }},
  {{ name = "held_item", label = "Held item", kind = "u8", offset = 10, length = 1, min = 0, max = 2, names = "frontier_items" }},
]

[tables.facility_sets.shape_check]
check_fields = true
required_name_lists = ["frontier_items"]

[tables.species]
label = "Species"
offset = {SPECIES_AT}
record_size = 28
count = 4
label_name_list = "species"
fields = [
  {{ name = "base_hp", label = "Base HP", kind = "u8", offset = 0, length = 1 }},
  {{ name = "item_common", label = "Common item", kind = "u16", offset = 12, length = 2, max = 3, names = "items", link_schema = "items" }},
  {{ name = "item_rare", label = "Rare item", kind = "u16", offset = 14, length = 2, max = 3, names = "items", link_schema = "items" }},
  {{ name = "gender_ratio", label = "Gender ratio", kind = "u8", offset = 16, length = 1 }},
  {{ name = "ability_1", label = "Ability 1", kind = "u8", offset = 22, length = 1, max = 2, names = "abilities" }},
  {{ name = "ability_2", label = "Ability 2", kind = "u8", offset = 23, length = 1, max = 2, names = "abilities" }},
]

[tables.species.shape_check]
check_fields = true
required_name_lists = ["species", "items", "abilities"]

[[tables.species.related_records]]
id = "learnset"
label = "Level-up learnset"
target_schema = "learnsets"
link_label = "Edit learnset"
group = "Traits"
reason = "Stored in a separate learnset table using the same species ID."

[[tables.species.used_by]]
table = "trainers"
member_fields = ["species"]
label_one = "trainer"
label_many = "trainers"

[[tables.species.used_by]]
table = "facility_sets"
fields = ["species"]
label_one = "facility set"
label_many = "facility sets"

[tables.moves]
label = "Moves"
offset = {MOVES_AT}
record_size = 12
count = 5
label_name_list = "moves"
fields = [
  {{ name = "power", label = "Power", kind = "u8", offset = 1, length = 1 }},
]

[tables.moves.shape_check]
check_fields = true
required_name_lists = ["moves"]

[[tables.moves.used_by]]
table = "trainers"
member_fields = ["moves"]
label_one = "trainer"
label_many = "trainers"

[[tables.moves.used_by]]
table = "facility_sets"
fields = ["moves"]
label_one = "facility set"
label_many = "facility sets"

[[tables.moves.used_by]]
table = "learnsets"
member_fields = ["move"]
label_one = "learnset"
label_many = "learnsets"

[tables.items]
label = "Items"
offset = {ITEMS_AT}
record_size = 44
count = 4
label_name_list = "items"
fields = [
  {{ name = "price", label = "Price", kind = "u16", offset = 16, length = 2 }},
]

[tables.items.shape_check]
check_fields = true
required_name_lists = ["items"]

[[tables.items.used_by]]
table = "trainers"
fields = ["items"]
member_fields = ["held_item"]
label_one = "trainer"
label_many = "trainers"

[[tables.items.used_by]]
table = "facility_sets"
fields = ["held_item"]
lookup_list = "frontier_items"
label_one = "facility set"
label_many = "facility sets"

[[tables.items.used_by]]
table = "species"
fields = ["item_common", "item_rare"]
label_one = "species"
label_many = "species"

[tables.learnsets]
label = "Learnsets"
offset = {LEARNSETS_PTR_AT}
record_size = 4
count = 4
label_name_list = "species"
fields = [
  {{ name = "learnset_ptr", label = "Learnset pointer", kind = "gba_ptr", offset = 0, length = 4, readonly = true, technical = true }},
]

[tables.learnsets.members]
prefix = "entry"
label = "Learnset"
item_label = "Move"
ptr_field = "learnset_ptr"
terminator_u16 = 0xFFFF
min_count = 0
max_count = 20
groups = ["Move"]
layouts = [{{ flags_value = 0, stride = 2, fields = {{ move = 0, level = 0 }} }}]
fields = [
  {{ name = "move", label = "Entry {{slot}} move", kind = "u16", length = 2, bits = [0, 9], min = 1, max = 4, names = "moves", link_schema = "moves" }},
  {{ name = "level", label = "Entry {{slot}} level", kind = "u8", length = 2, bits = [9, 7], min = 1, max = 100 }},
]

[tables.learnsets.shape_check]
check_fields = true
required_name_lists = ["species", "moves"]

[[tables.learnsets.related_records]]
id = "species"
label = "Species"
target_schema = "species"
link_label = "Edit species"
reason = "Stored in the species table using the same species ID."

[name_lists.species]
table = {{ offset = {SPECIES_NAMES_AT}, stride = 11, count = 4 }}
title_case = true

[name_lists.types]
table = {{ offset = {TYPE_NAMES_AT}, stride = 7, count = 2 }}
title_case = true

[name_lists.moves]
table = {{ offset = {MOVE_NAMES_AT}, stride = 13, count = 5 }}
title_case = true

[name_lists.abilities]
table = {{ offset = {ABILITY_NAMES_AT}, stride = 13, count = 3 }}
title_case = true

[name_lists.items]
table = {{ offset = {ITEMS_AT}, stride = 44, count = 4, text_len = 14 }}
title_case = true
zero_name = "None"

[name_lists.frontier_items]
lookup = {{ offset = {FRONTIER_ITEMS_AT}, stride = 2, count = 3, id_length = 2, target_list = "items" }}

[name_lists.natures]
labels = [
  "Trait0", "Trait1", "Trait2", "Trait3", "Trait4",
  "Trait5", "Trait6", "Trait7", "Trait8", "Trait9",
  "Trait10", "Trait11", "Trait12", "Trait13", "Trait14",
  "Trait15", "Trait16", "Trait17", "Trait18", "Trait19",
  "Trait20", "Trait21", "Trait22", "Trait23", "Trait24",
]
"#
        )
    }

    fn build_linked_fixture() -> (Vec<u8>, Gen3Adapter) {
        let mut rom = vec![0u8; ROM_SIZE];
        rom[0xAC..0xB0].copy_from_slice(b"BPEE");
        rom[0xB2] = 0x96;
        rom[0xBD] = compute_header_checksum(&rom);

        write_names(
            &mut rom,
            SPECIES_NAMES_AT,
            11,
            &["NONE", "FOX", "CRAB", "OWL"],
        );
        write_names(&mut rom, TYPE_NAMES_AT, 7, &["PLAIN", "SPARK"]);
        write_names(
            &mut rom,
            MOVE_NAMES_AT,
            13,
            &["NONE", "JAB", "ZAP", "GALE", "BEAM"],
        );
        write_names(
            &mut rom,
            ABILITY_NAMES_AT,
            13,
            &["NONE", "PASSIVE1", "PASSIVE2"],
        );
        write_names(&mut rom, ITEMS_AT, 44, &["NONE", "TONIC", "HERB", "BADGE"]);

        // frontier_items lookup: 0 -> item 0, 1 -> item 2 (Herb), 2 -> item 3 (Badge)
        rom[FRONTIER_ITEMS_AT..FRONTIER_ITEMS_AT + 2].copy_from_slice(&0u16.to_le_bytes());
        rom[FRONTIER_ITEMS_AT + 2..FRONTIER_ITEMS_AT + 4].copy_from_slice(&2u16.to_le_bytes());
        rom[FRONTIER_ITEMS_AT + 4..FRONTIER_ITEMS_AT + 6].copy_from_slice(&3u16.to_le_bytes());

        // Species 1..3 stats + wild items
        let sp1 = SPECIES_AT + 28;
        rom[sp1 + 12..sp1 + 14].copy_from_slice(&2u16.to_le_bytes()); // item_common = 2
        rom[sp1 + 16] = 127;
        rom[sp1 + 22] = 1;
        let sp2 = SPECIES_AT + 2 * 28;
        rom[sp2 + 14..sp2 + 16].copy_from_slice(&1u16.to_le_bytes()); // item_rare = 1
        rom[sp2 + 22] = 2;
        let sp3 = SPECIES_AT + 3 * 28;
        rom[sp3 + 22] = 1;

        // Learnsets 0..3
        let ls = [
            (LEARNSET_DATA_AT, &[][..]),
            (LEARNSET_DATA_AT + 0x08, &[(1, 1), (10, 2)][..]),
            (LEARNSET_DATA_AT + 0x18, &[(1, 2), (12, 3)][..]),
            (LEARNSET_DATA_AT + 0x28, &[(1, 4)][..]),
        ];
        for (idx, &(off, entries)) in ls.iter().enumerate() {
            write_learnset(&mut rom, off, entries);
            let ptr = GBA_ROM_BASE_ADDR + off as u32;
            rom[LEARNSETS_PTR_AT + idx * 4..LEARNSETS_PTR_AT + idx * 4 + 4]
                .copy_from_slice(&ptr.to_le_bytes());
        }

        // Trainer 0 (flags=0 default moves): 2 members both species 1 (dedup!), bag item 1
        let t0 = TRAINERS_AT;
        rom[t0] = 0;
        rom[t0 + 4..t0 + 16].copy_from_slice(&encode_gen3_text("REX", 12).expect("REX"));
        rom[t0 + 16..t0 + 18].copy_from_slice(&1u16.to_le_bytes()); // bag item 1
        rom[t0 + 32] = 2;
        rom[t0 + 36..t0 + 40]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR + PARTY_0_AT as u32).to_le_bytes());
        rom[PARTY_0_AT + 2] = 15;
        rom[PARTY_0_AT + 4..PARTY_0_AT + 6].copy_from_slice(&1u16.to_le_bytes());
        rom[PARTY_0_AT + 8 + 2] = 18;
        rom[PARTY_0_AT + 8 + 4..PARTY_0_AT + 8 + 6].copy_from_slice(&1u16.to_le_bytes());

        // Trainer 1 (flags=3 custom moves + held items): 1 member species 2, held_item 1, bag item 1 (dedup!), moves [2, 3]
        let t1 = TRAINERS_AT + 40;
        rom[t1] = 3;
        rom[t1 + 4..t1 + 16].copy_from_slice(&encode_gen3_text("LIN", 12).expect("LIN"));
        rom[t1 + 16..t1 + 18].copy_from_slice(&1u16.to_le_bytes()); // bag item 1
        rom[t1 + 32] = 1;
        rom[t1 + 36..t1 + 40]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR + PARTY_1_AT as u32).to_le_bytes());
        rom[PARTY_1_AT + 2] = 20;
        rom[PARTY_1_AT + 4..PARTY_1_AT + 6].copy_from_slice(&2u16.to_le_bytes());
        rom[PARTY_1_AT + 6..PARTY_1_AT + 8].copy_from_slice(&1u16.to_le_bytes()); // held_item 1
        rom[PARTY_1_AT + 8..PARTY_1_AT + 10].copy_from_slice(&2u16.to_le_bytes()); // move 2
        rom[PARTY_1_AT + 10..PARTY_1_AT + 12].copy_from_slice(&3u16.to_le_bytes()); // move 3

        // Facility set 0: species 1, moves [1, 2], held_item idx 1 (-> item 2)
        let f0 = FACILITY_AT;
        rom[f0..f0 + 2].copy_from_slice(&1u16.to_le_bytes());
        rom[f0 + 2..f0 + 4].copy_from_slice(&1u16.to_le_bytes());
        rom[f0 + 4..f0 + 6].copy_from_slice(&2u16.to_le_bytes());
        rom[f0 + 10] = 1;

        // Facility set 1: species 2, moves [2, 4], held_item idx 2 (-> item 3)
        let f1 = FACILITY_AT + 14;
        rom[f1..f1 + 2].copy_from_slice(&2u16.to_le_bytes());
        rom[f1 + 2..f1 + 4].copy_from_slice(&2u16.to_le_bytes());
        rom[f1 + 4..f1 + 6].copy_from_slice(&4u16.to_le_bytes());
        rom[f1 + 10] = 2;

        let header = GbaPlatformAdapter.probe_header(&rom).expect("header");
        let adapter = Gen3Adapter::from_toml(&linked_profile_toml(&header.sha256)).expect("load");
        (rom, adapter)
    }

    #[test]
    fn reverse_usage_counts_and_deduplicates_across_tables_and_lookups() {
        let (rom, adapter) = build_linked_fixture();

        // Species 1: Trainer 0 (2 slots -> 1 trainer) + Facility set 0
        let sp1 = adapter
            .view_entity(&rom, "species", &EntityId::from("1"))
            .expect("species 1");
        let shared = sp1.shared.expect("species 1 shared");
        assert_eq!(shared.text, "Used by 1 trainer, 1 facility set");
        assert_eq!(
            shared.records,
            vec![
                RecordRef {
                    schema_id: "trainers".into(),
                    id: "0".into(),
                },
                RecordRef {
                    schema_id: "facility_sets".into(),
                    id: "0".into(),
                },
            ]
        );

        // Species 0 ("None") ignored by default.
        let sp0 = adapter
            .view_entity(&rom, "species", &EntityId::from("0"))
            .expect("species 0");
        assert_eq!(sp0.shared, None);

        // Move 2: Trainer 1 + Facility sets 0 & 1 + Learnsets 1 & 2
        let mv2 = adapter
            .view_entity(&rom, "moves", &EntityId::from("2"))
            .expect("move 2");
        let shared = mv2.shared.expect("move 2 shared");
        assert_eq!(
            shared.text,
            "Used by 1 trainer, 2 facility sets, 2 learnsets"
        );
        assert_eq!(shared.records.len(), 5);

        // Item 1: Trainer 0 (bag) + Trainer 1 (bag + held_item -> deduplicated to 1!) + Species 2 (rare)
        let it1 = adapter
            .view_entity(&rom, "items", &EntityId::from("1"))
            .expect("item 1");
        let shared = it1.shared.expect("item 1 shared");
        assert_eq!(shared.text, "Used by 2 trainers, 1 species");
        assert_eq!(shared.records.len(), 3);

        // Item 2: Facility set 0 (via frontier_items lookup idx 1 -> item 2) + Species 1 (common)
        let it2 = adapter
            .view_entity(&rom, "items", &EntityId::from("2"))
            .expect("item 2");
        let shared = it2.shared.expect("item 2 shared");
        assert_eq!(shared.text, "Used by 1 facility set, 1 species");
        assert_eq!(
            shared.records,
            vec![
                RecordRef {
                    schema_id: "facility_sets".into(),
                    id: "0".into(),
                },
                RecordRef {
                    schema_id: "species".into(),
                    id: "1".into(),
                },
            ]
        );
    }

    #[test]
    fn reverse_usage_and_derived_links_degrade_cleanly_when_table_fails_shape_check() {
        let (mut rom, adapter) = build_linked_fixture();

        // Healthy ROM: trainer 0 derived ability links to species 1, default_moves links to learnset 1 & moves 1,2.
        let t0 = adapter
            .view_entity(&rom, "trainers", &EntityId::from("0"))
            .expect("trainer 0");
        let ability = t0
            .derived
            .iter()
            .find(|d| d.id == "party_0_ability")
            .expect("ability");
        assert!(ability.decided_by.contains(&ValueOrigin::Record {
            record: RecordRef {
                schema_id: "species".into(),
                id: "1".into(),
            },
            label: "Fox".into(),
        }));
        let def_moves = t0
            .derived
            .iter()
            .find(|d| d.id == "party_0_default_moves")
            .expect("default_moves");
        assert!(def_moves.decided_by.contains(&ValueOrigin::Record {
            record: RecordRef {
                schema_id: "learnsets".into(),
                id: "1".into(),
            },
            label: "Fox learnset".into(),
        }));
        assert_eq!(
            def_moves.items[0].target,
            Some(RecordRef {
                schema_id: "moves".into(),
                id: "1".into(),
            })
        );

        // Species 1 links to Learnsets 1 via related_records.
        let sp1 = adapter
            .view_entity(&rom, "species", &EntityId::from("1"))
            .expect("species 1");
        assert!(sp1.derived.iter().any(|d| d.id == "learnset"
            && d.decided_by.contains(&ValueOrigin::Record {
                record: RecordRef {
                    schema_id: "learnsets".into(),
                    id: "1".into(),
                },
                label: "Edit learnset".into(),
            })));

        // Corrupt facility_sets (out-of-range species 999) and learnsets (bad pointer 0xDEAD0000).
        rom[FACILITY_AT..FACILITY_AT + 2].copy_from_slice(&999u16.to_le_bytes());
        rom[LEARNSETS_PTR_AT..LEARNSETS_PTR_AT + 4].copy_from_slice(&0xDEAD_0000u32.to_le_bytes());

        // Species 1 reverse usage skips broken facility_sets and keeps trainers; omits broken learnsets link.
        let sp1 = adapter
            .view_entity(&rom, "species", &EntityId::from("1"))
            .expect("species 1 still readable");
        assert_eq!(
            sp1.shared.as_ref().map(|s| s.text.as_str()),
            Some("Used by 1 trainer")
        );
        assert!(sp1.derived.iter().all(|d| d.id != "learnset"));

        // Move 2 skips broken facility_sets and learnsets, still reports Trainer 1.
        let mv2 = adapter
            .view_entity(&rom, "moves", &EntityId::from("2"))
            .expect("move 2 still readable");
        assert_eq!(
            mv2.shared.as_ref().map(|s| s.text.as_str()),
            Some("Used by 1 trainer")
        );

        // Trainer 0 default_moves omits disabled learnsets link.
        let t0 = adapter
            .view_entity(&rom, "trainers", &EntityId::from("0"))
            .expect("trainer 0");
        assert!(t0.derived.iter().all(|d| !d.decided_by.iter().any(|o| {
            matches!(o, ValueOrigin::Record { record, .. } if record.schema_id == "learnsets")
        })));
    }

    #[test]
    fn emerald_profile_declares_expected_forward_and_reverse_links() {
        let adapter = Gen3Adapter::builtin_emerald().expect("emerald profile");
        let field_link = |schema_id: &str, field: &str| {
            adapter
                .schemas()
                .iter()
                .find(|s| s.id == schema_id)
                .and_then(|s| s.fields.iter().find(|f| f.name == field))
                .and_then(|f| f.display.link_schema.as_deref())
        };

        assert_eq!(field_link("trainers", "items"), Some("items"));
        assert_eq!(field_link("trainers", "party_0_species"), Some("species"));
        assert_eq!(field_link("trainers", "party_0_moves"), Some("moves"));
        assert_eq!(field_link("trainers", "party_0_held_item"), Some("items"));

        assert_eq!(field_link("facility_sets", "species"), Some("species"));
        assert_eq!(field_link("facility_sets", "moves"), Some("moves"));
        // Indirect frontier_items index must NOT set a broken link_schema = "items".
        assert_eq!(field_link("facility_sets", "held_item"), None);

        assert_eq!(field_link("species", "item_common"), Some("items"));
        assert_eq!(field_link("species", "item_rare"), Some("items"));
        assert_eq!(field_link("learnsets", "entry_0_move"), Some("moves"));

        let records = &adapter.profile().tables.records;
        assert!(!records["species"].used_by.is_empty());
        assert!(!records["moves"].used_by.is_empty());
        assert!(!records["items"].used_by.is_empty());
        assert!(!records["species"].related_records.is_empty());
        assert!(!records["learnsets"].related_records.is_empty());
        let derived = records["trainers"].derived.as_ref().expect("derived");
        assert_eq!(derived.species_schema.as_deref(), Some("species"));
        assert_eq!(derived.learnsets_schema.as_deref(), Some("learnsets"));
        assert_eq!(derived.moves_schema.as_deref(), Some("moves"));
    }

    #[test]
    fn reverse_usage_validation_rejects_invalid_profiles() {
        let (_, base_adapter) = build_linked_fixture();
        let mut bad = base_adapter.profile().clone();
        bad.tables.records.get_mut("species").unwrap().used_by[0].table = "missing".into();
        assert!(Gen3Adapter::from_profile(bad).is_err());

        let mut bad = base_adapter.profile().clone();
        bad.tables.records.get_mut("species").unwrap().used_by[0]
            .member_fields
            .clear();
        assert!(Gen3Adapter::from_profile(bad).is_err());

        let mut bad = base_adapter.profile().clone();
        bad.tables.records.get_mut("items").unwrap().used_by[1].lookup_list =
            Some("species".into());
        assert!(Gen3Adapter::from_profile(bad).is_err());

        let mut bad = base_adapter.profile().clone();
        bad.tables
            .records
            .get_mut("species")
            .unwrap()
            .related_records[0]
            .target_schema = "missing".into();
        assert!(Gen3Adapter::from_profile(bad).is_err());
    }

    #[test]
    fn reverse_usage_tracks_repointed_trainers_learnsets_and_shared_pointer_copies() {
        use std::collections::BTreeMap;

        use crate::adapters::gba_platform::FreeSpaceRange;
        use crate::sdk::{BaseProvenance, BytePatch, FieldValue, StagedEdit};

        let (mut base_rom, base_adapter) = build_linked_fixture();
        // Add free space at 0x1800..0x2000 filled with 0xFF and share Trainer 0's party pointer with Trainer 1.
        let free_start = 0x1800;
        let free_end = ROM_SIZE;
        base_rom[free_start..free_end].fill(0xFF);
        let t1 = TRAINERS_AT + 40;
        base_rom[t1] = 0; // same flags as Trainer 0
        base_rom[t1 + 32] = 2; // same size as Trainer 0
        base_rom[t1 + 36..t1 + 40]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR + PARTY_0_AT as u32).to_le_bytes());
        let sha256 = GbaPlatformAdapter
            .probe_header(&base_rom)
            .expect("header")
            .sha256;
        let mut profile = base_adapter.profile().clone();
        profile.base_sha256 = sha256.clone();
        profile.free_space = vec![FreeSpaceRange {
            start: free_start,
            end: free_end,
            fill_byte: 0xFF,
            guard_bytes: 16,
        }];
        let adapter = Gen3Adapter::from_profile(profile).expect("profile with free space");
        let base = BaseProvenance {
            sha256: &sha256,
            rom: &base_rom,
        };
        let apply = |rom: &[u8], patches: &[BytePatch]| {
            let mut next = rom.to_vec();
            for p in patches {
                next[p.offset..p.offset + p.bytes.len()].copy_from_slice(&p.bytes);
            }
            next
        };

        // Grow Trainer 1 (shared pointer) from 2 -> 3 members, setting new slot 2 to species 3.
        let edit_trainer = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([
                (
                    "party_order".into(),
                    FieldValue::List(vec![
                        FieldValue::U8(0),
                        FieldValue::U8(1),
                        FieldValue::U8(255),
                    ]),
                ),
                ("party_2_species".into(), FieldValue::U16(3)),
                ("party_2_lvl".into(), FieldValue::U8(22)),
            ]),
        };
        let patches = adapter
            .stage_edit_with_base(&base_rom, &edit_trainer, Some(base))
            .expect("repoint shared trainer");
        let rom_after_trainer = apply(&base_rom, &patches);

        // Grow Learnset 1 from 2 -> 3 entries into free space, adding move 4.
        let edit_learnset = StagedEdit {
            schema_id: "learnsets".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([
                (
                    "entry_order".into(),
                    FieldValue::List(vec![
                        FieldValue::U8(0),
                        FieldValue::U8(1),
                        FieldValue::U8(255),
                    ]),
                ),
                ("entry_2_move".into(), FieldValue::U16(4)),
                ("entry_2_level".into(), FieldValue::U8(25)),
            ]),
        };
        let patches = adapter
            .stage_edit_with_base(&rom_after_trainer, &edit_learnset, Some(base))
            .expect("repoint learnset");
        let rom = apply(&rom_after_trainer, &patches);

        // Species 1 is used by both Trainer 0 (original shared buffer) and Trainer 1 (repointed copy) + Facility set 0.
        let sp1 = adapter
            .view_entity_with_base(&rom, "species", &EntityId::from("1"), Some(base))
            .expect("species 1");
        assert_eq!(
            sp1.shared.as_ref().map(|s| s.text.as_str()),
            Some("Used by 2 trainers, 1 facility set")
        );
        // Species 3 is now used by repointed Trainer 1.
        let sp3 = adapter
            .view_entity_with_base(&rom, "species", &EntityId::from("3"), Some(base))
            .expect("species 3");
        assert_eq!(
            sp3.shared.as_ref().map(|s| s.text.as_str()),
            Some("Used by 1 trainer")
        );
        // Move 4 is now used by Facility set 1 + Learnset 1 (repointed) + Learnset 3.
        let mv4 = adapter
            .view_entity_with_base(&rom, "moves", &EntityId::from("4"), Some(base))
            .expect("move 4");
        assert_eq!(
            mv4.shared.as_ref().map(|s| s.text.as_str()),
            Some("Used by 1 facility set, 2 learnsets")
        );
    }

    pub(crate) fn build_large_usage_fixture() -> (Vec<u8>, Gen3Adapter, usize) {
        // Emerald-scale clean-room ROM: 855 trainers (3 members each), 882 facility sets (with lookup_list), 412 learnsets.
        let rom_size = 0x20000;
        let trainers_at = 0x0200; // 855 * 40 = 34200 (0x8598) -> ends 0x8798
        let parties_at = 0x8800; // 855 * 24 = 20520 (0x5028) -> ends 0xD828
        let facility_at = 0xD900; // 882 * 14 = 12348 (0x303C) -> ends 0x1093C
        let frontier_items_at = 0x10A00; // 4 * 2 = 8
        let learnsets_ptr_at = 0x10B00; // 412 * 4 = 1648 (0x670) -> ends 0x11170
        let learnset_data_at = 0x11200; // 412 * 10 = 4120 (0x1018) -> ends 0x12218
        let species_at = 0x12400; // 4 * 28 = 112
        let moves_at = 0x12500; // 5 * 12 = 60
        let items_at = 0x12600; // 4 * 44 = 176
        let species_names_at = 0x12800;
        let move_names_at = 0x12900;

        let mut rom = vec![0u8; rom_size];
        rom[0xAC..0xB0].copy_from_slice(b"BPEE");
        rom[0xB2] = 0x96;
        rom[0xBD] = compute_header_checksum(&rom);
        write_names(&mut rom, species_names_at, 11, &["NONE", "FOX", "CRAB"]);
        write_names(&mut rom, move_names_at, 13, &["NONE", "JAB", "ZAP", "GALE"]);
        write_names(&mut rom, items_at, 44, &["NONE", "TONIC", "HERB", "BADGE"]);

        // frontier_items lookup: 0 -> item 0, 1 -> item 2 (Herb)
        rom[frontier_items_at..frontier_items_at + 2].copy_from_slice(&0u16.to_le_bytes());
        rom[frontier_items_at + 2..frontier_items_at + 4].copy_from_slice(&2u16.to_le_bytes());

        for i in 0..855usize {
            let t = trainers_at + i * 40;
            let p = parties_at + i * 24;
            rom[t] = 0;
            rom[t + 32] = 3;
            rom[t + 36..t + 40].copy_from_slice(&(GBA_ROM_BASE_ADDR + p as u32).to_le_bytes());
            for s in 0..3usize {
                rom[p + s * 8 + 2] = 10;
                let sp = if i % 4 == 0 && s == 0 { 1u16 } else { 2u16 };
                rom[p + s * 8 + 4..p + s * 8 + 6].copy_from_slice(&sp.to_le_bytes());
            }
        }
        for i in 0..882usize {
            let f = facility_at + i * 14;
            let fsp = if i % 5 == 0 { 1u16 } else { 2u16 };
            rom[f..f + 2].copy_from_slice(&fsp.to_le_bytes());
            let mv = if i % 3 == 0 { 1u16 } else { 2u16 };
            rom[f + 2..f + 4].copy_from_slice(&mv.to_le_bytes());
            rom[f + 10] = (i % 2) as u8;
        }
        for i in 0..412usize {
            let off = learnset_data_at + i * 10;
            let entries: &[(u8, u16)] = if i % 2 == 0 {
                &[(1, 1), (10, 2), (20, 3), (30, 2)]
            } else {
                &[(1, 2), (10, 3), (20, 2), (30, 3)]
            };
            write_learnset(&mut rom, off, entries);
            let ptr = GBA_ROM_BASE_ADDR + off as u32;
            rom[learnsets_ptr_at + i * 4..learnsets_ptr_at + i * 4 + 4]
                .copy_from_slice(&ptr.to_le_bytes());
        }
        let header = GbaPlatformAdapter.probe_header(&rom).expect("header");
        let toml = format!(
            r#"
id = "perf-test"
title = "Perf Game"
game_code = "BPEE"
base_sha256 = "{}"

[signatures]
rom_size = {rom_size}
checks = [{{ name = "gba_game_code", offset = 0xAC, expected_hex = "42504545" }}]

[tables.trainers]
label = "Trainers"
offset = {trainers_at}
record_size = 40
count = 855
fields = [
  {{ name = "party_flags", label = "Flags", kind = "u8", offset = 0, length = 1, readonly = true, technical = true }},
  {{ name = "party_size", label = "Size", kind = "u8", offset = 32, length = 1, min = 1, max = 6 }},
  {{ name = "party_ptr", label = "Ptr", kind = "gba_ptr", offset = 36, length = 4, readonly = true, technical = true }},
]
[tables.trainers.members]
prefix = "party"
label = "Party"
item_label = "Member"
ptr_field = "party_ptr"
size_field = "party_size"
flags_field = "party_flags"
max_count = 6
valid_flags_mask = 0
layouts = [{{ flags_value = 0, stride = 8, fields = {{ lvl = 2, species = 4 }} }}]
fields = [
  {{ name = "species", label = "Species", kind = "u16", length = 2, min = 1, max = 2 }},
  {{ name = "lvl", label = "Level", kind = "u8", length = 1, min = 1, max = 100 }},
]

[tables.facility_sets]
label = "Facility sets"
offset = {facility_at}
record_size = 14
count = 882
fields = [
  {{ name = "species", label = "Species", kind = "u16", offset = 0, length = 2, min = 1, max = 2 }},
  {{ name = "moves", label = "Moves", kind = "list", offset = 2, item_kind = "u16", item_length = 2, min_len = 1, max_len = 4, item_min = 1, item_max = 3, empty_value = 0, gapless = true }},
  {{ name = "held_item", label = "Held item", kind = "u8", offset = 10, length = 1, min = 0, max = 1, names = "frontier_items" }},
]
[tables.facility_sets.shape_check]
check_fields = true
required_name_lists = ["frontier_items"]

[tables.learnsets]
label = "Learnsets"
offset = {learnsets_ptr_at}
record_size = 4
count = 412
fields = [{{ name = "learnset_ptr", label = "Ptr", kind = "gba_ptr", offset = 0, length = 4, readonly = true, technical = true }}]
[tables.learnsets.members]
prefix = "entry"
label = "Learnset"
item_label = "Move"
ptr_field = "learnset_ptr"
terminator_u16 = 0xFFFF
min_count = 0
max_count = 20
layouts = [{{ flags_value = 0, stride = 2, fields = {{ move = 0, level = 0 }} }}]
fields = [
  {{ name = "move", label = "Move", kind = "u16", length = 2, bits = [0, 9], min = 1, max = 3 }},
  {{ name = "level", label = "Level", kind = "u8", length = 2, bits = [9, 7], min = 1, max = 100 }},
]
[tables.learnsets.shape_check]
check_fields = true

[tables.species]
label = "Species"
offset = {species_at}
record_size = 28
count = 3
fields = [{{ name = "base_hp", label = "HP", kind = "u8", offset = 0, length = 1 }}]
[[tables.species.used_by]]
table = "trainers"
member_fields = ["species"]
label_one = "trainer"
label_many = "trainers"
[[tables.species.used_by]]
table = "facility_sets"
fields = ["species"]
label_one = "facility set"
label_many = "facility sets"

[tables.moves]
label = "Moves"
offset = {moves_at}
record_size = 12
count = 4
fields = [{{ name = "power", label = "Power", kind = "u8", offset = 1, length = 1 }}]
[[tables.moves.used_by]]
table = "facility_sets"
fields = ["moves"]
label_one = "facility set"
label_many = "facility sets"
[[tables.moves.used_by]]
table = "learnsets"
member_fields = ["move"]
label_one = "learnset"
label_many = "learnsets"

[tables.items]
label = "Items"
offset = {items_at}
record_size = 44
count = 4
fields = [{{ name = "price", label = "Price", kind = "u16", offset = 16, length = 2 }}]
[[tables.items.used_by]]
table = "facility_sets"
fields = ["held_item"]
lookup_list = "frontier_items"
label_one = "facility set"
label_many = "facility sets"

[name_lists.species]
table = {{ offset = {species_names_at}, stride = 11, count = 3 }}
[name_lists.moves]
table = {{ offset = {move_names_at}, stride = 13, count = 4 }}
[name_lists.items]
table = {{ offset = {items_at}, stride = 44, count = 4, text_len = 14 }}
[name_lists.frontier_items]
lookup = {{ offset = {frontier_items_at}, stride = 2, count = 2, id_length = 2, target_list = "items" }}
"#,
            header.sha256
        );
        let adapter = Gen3Adapter::from_toml(&toml).expect("load");
        (rom, adapter, facility_at)
    }

    #[test]
    fn reverse_usage_scan_stays_well_within_150ms_on_hundreds_of_records() {
        let (rom, adapter, _) = build_large_usage_fixture();
        for (schema, id, expected_text, expected_len) in [
            (
                "species",
                "1",
                "Used by 214 trainers, 177 facility sets",
                391,
            ),
            (
                "moves",
                "1",
                "Used by 294 facility sets, 206 learnsets",
                500,
            ),
            ("items", "2", "Used by 441 facility sets", 441),
        ] {
            let start = Instant::now();
            let view = adapter
                .view_entity(&rom, schema, &EntityId::from(id))
                .expect("view");
            let elapsed = start.elapsed();
            let shared = view.shared.expect("shared");
            assert_eq!(shared.text, expected_text);
            assert_eq!(shared.records.len(), expected_len);
            assert!(
                elapsed.as_millis() < 150,
                "reverse usage scan for {schema}:{id} took {} ms (budget 150 ms)",
                elapsed.as_millis()
            );
        }
    }
}
