use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::adapters::gen3::members::{resolve_members, MembersConfig};
use crate::adapters::gen3::names::{NameListConfig, NameReader};
use crate::adapters::gen3_engine::{
    gba_ptr_to_offset, ProfileFieldKind, ProfileLoadError, TableDescriptor,
};
use crate::sdk::{
    DerivedListItem, DerivedValue, EntityId, EntityRecord, FieldValue, RecordRef, ValueOrigin,
};

/// Derives a per-selected-bit integer share computed as `total / popcount`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BitsetDivisionConfig {
    pub id: String,
    pub label: String,
    pub field: String,
    pub total: u16,
    #[serde(default)]
    pub truncate_u8: bool,
    #[serde(default)]
    pub group: Option<String>,
    pub reason: String,
}

pub(crate) fn validate_bitset_divisions(
    tid: &str,
    table: &TableDescriptor,
) -> Result<(), ProfileLoadError> {
    let mut seen = BTreeSet::new();
    for cfg in &table.bitset_divisions {
        if cfg.id.trim().is_empty() || cfg.label.trim().is_empty() || cfg.reason.trim().is_empty() {
            return Err(ProfileLoadError(format!(
                "table '{tid}' bitset_divisions entry has empty id, label, or reason"
            )));
        }
        if !seen.insert(cfg.id.as_str()) {
            return Err(ProfileLoadError(format!(
                "table '{tid}' duplicate bitset_divisions id '{}'",
                cfg.id
            )));
        }
        if cfg.total == 0 {
            return Err(ProfileLoadError(format!(
                "table '{tid}' bitset_divisions '{}' total must be > 0",
                cfg.id
            )));
        }
        let valid_field = table
            .fields
            .iter()
            .any(|f| f.name == cfg.field && f.kind == ProfileFieldKind::Bitset);
        if !valid_field {
            return Err(ProfileLoadError(format!(
                "table '{tid}' bitset_divisions '{}' field '{}' must be a bitset field",
                cfg.id, cfg.field
            )));
        }
    }
    Ok(())
}

pub(crate) fn derive_bitset_divisions(
    table: &TableDescriptor,
    record: &EntityRecord,
) -> Vec<DerivedValue> {
    let mut out = Vec::with_capacity(table.bitset_divisions.len());
    for cfg in &table.bitset_divisions {
        let Some(field) = table.fields.iter().find(|f| f.name == cfg.field) else {
            continue;
        };
        let Some(FieldValue::Bitset(mask)) = record.fields.get(&cfg.field) else {
            continue;
        };
        let selected: Vec<&str> = field
            .flags
            .iter()
            .filter(|flag| flag.bit < 32 && (mask & (1u32 << flag.bit)) != 0)
            .map(|flag| flag.label.as_str())
            .collect();
        let Some(count) = u16::try_from(selected.len()).ok().filter(|&n| n > 0) else {
            continue;
        };
        let raw = cfg.total / count;
        let per_stat = if cfg.truncate_u8 {
            u16::from(raw as u8)
        } else {
            raw
        };
        let per_stat_text = per_stat.to_string();
        let items = selected
            .iter()
            .map(|&text| DerivedListItem {
                text: text.to_owned(),
                detail: Some(per_stat_text.clone()),
                target: None,
            })
            .collect();
        out.push(DerivedValue {
            id: cfg.id.clone(),
            label: cfg.label.clone(),
            value: format!("{per_stat} each ({})", selected.join(", ")),
            items,
            member: None,
            group: cfg.group.clone(),
            reason: cfg.reason.clone(),
            decided_by: vec![ValueOrigin::Field {
                field: field.name.clone(),
                label: field.label.clone(),
            }],
        });
    }
    out
}

const GEN3_EOS: u8 = 0xFF;
const LEARNSET_END: u16 = 0xFFFF;
const MAX_LEARNSET_ENTRIES: usize = 64;

/// Profile metadata for computing deterministic Gen 3 member derived values.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableDerivedConfig {
    pub trainer_name_field: String,
    pub gender_field: String,
    pub double_battle_field: String,
    pub species_field: String,
    pub level_field: String,
    /// Bit in `members.flags_field` that indicates stored custom moves.
    #[serde(default)]
    pub custom_moves_bit: u8,
    /// Optional member field name holding custom moves (used for unusual-choice notes).
    #[serde(default)]
    pub custom_moves_field: Option<String>,
    pub species_names: String,
    pub nature_names: String,
    pub ability_names: String,
    pub move_names: String,
    pub species_stats: SpeciesStatsTable,
    pub learnsets: LearnsetsTable,
    /// Optional schema IDs for clickable cross-record links on derived traits and default moves.
    #[serde(default)]
    pub species_schema: Option<String>,
    #[serde(default)]
    pub learnsets_schema: Option<String>,
    #[serde(default)]
    pub moves_schema: Option<String>,
}

/// Read-only species stats table metadata used for ability and gender derivation.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeciesStatsTable {
    pub offset: usize,
    pub stride: usize,
    pub count: usize,
    pub gender_ratio_offset: usize,
    pub ability_1_offset: usize,
    pub ability_2_offset: usize,
}

/// Read-only level-up learnset pointer table metadata.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LearnsetsTable {
    pub offset: usize,
    pub count: usize,
}

pub(crate) fn validate_derived(
    tid: &str,
    table: &TableDescriptor,
    cfg: &TableDerivedConfig,
    all_tables: &BTreeMap<String, TableDescriptor>,
    name_lists: &BTreeMap<String, NameListConfig>,
    rom_size: usize,
) -> Result<(), ProfileLoadError> {
    let Some(members) = table.members.as_ref() else {
        return Err(ProfileLoadError(format!(
            "table '{tid}' derived config requires a members declaration"
        )));
    };
    let find_top = |name: &str| table.fields.iter().find(|f| f.name == name);
    if !find_top(&cfg.trainer_name_field).is_some_and(|f| f.kind == ProfileFieldKind::Gen3Text) {
        return Err(ProfileLoadError(format!(
            "table '{tid}' derived trainer_name_field '{}' must be gen3_text",
            cfg.trainer_name_field
        )));
    }
    if !find_top(&cfg.gender_field)
        .is_some_and(|f| matches!(f.kind, ProfileFieldKind::U8 | ProfileFieldKind::Bool))
    {
        return Err(ProfileLoadError(format!(
            "table '{tid}' derived gender_field '{}' must be u8 or bool",
            cfg.gender_field
        )));
    }
    if !find_top(&cfg.double_battle_field)
        .is_some_and(|f| matches!(f.kind, ProfileFieldKind::Bool | ProfileFieldKind::U8))
    {
        return Err(ProfileLoadError(format!(
            "table '{tid}' derived double_battle_field '{}' must be bool or u8",
            cfg.double_battle_field
        )));
    }
    if !members.fields.iter().any(|f| f.name == cfg.species_field) {
        return Err(ProfileLoadError(format!(
            "table '{tid}' derived species_field '{}' not found in members",
            cfg.species_field
        )));
    }
    if !members.fields.iter().any(|f| f.name == cfg.level_field) {
        return Err(ProfileLoadError(format!(
            "table '{tid}' derived level_field '{}' not found in members",
            cfg.level_field
        )));
    }
    if cfg.custom_moves_bit >= 8 {
        return Err(ProfileLoadError(format!(
            "table '{tid}' derived custom_moves_bit {} out of range",
            cfg.custom_moves_bit
        )));
    }
    if let Some(ref field) = cfg.custom_moves_field {
        if !members
            .fields
            .iter()
            .any(|f| f.name == *field && f.kind == ProfileFieldKind::List)
        {
            return Err(ProfileLoadError(format!(
                "table '{tid}' derived custom_moves_field '{field}' must be a member list field"
            )));
        }
    }
    for (label, list_id) in [
        ("species_names", &cfg.species_names),
        ("nature_names", &cfg.nature_names),
        ("ability_names", &cfg.ability_names),
        ("move_names", &cfg.move_names),
    ] {
        if !name_lists.contains_key(list_id) {
            return Err(ProfileLoadError(format!(
                "table '{tid}' derived {label} uses unknown name list '{list_id}'"
            )));
        }
    }
    let Some(species_list) = name_lists.get(&cfg.species_names) else {
        return Err(ProfileLoadError(format!(
            "table '{tid}' derived species_names missing"
        )));
    };
    if species_list
        .table
        .as_ref()
        .is_none_or(|t| t.pointer_at.is_some())
    {
        return Err(ProfileLoadError(format!(
            "table '{tid}' derived species_names '{}' must be a direct name table",
            cfg.species_names
        )));
    }
    let stats = &cfg.species_stats;
    let stats_end = stats
        .stride
        .checked_mul(stats.count)
        .filter(|&len| len > 0)
        .and_then(|len| stats.offset.checked_add(len));
    if stats_end.is_none_or(|end| end > rom_size)
        || stats.gender_ratio_offset >= stats.stride
        || stats.ability_1_offset >= stats.stride
        || stats.ability_2_offset >= stats.stride
    {
        return Err(ProfileLoadError(format!(
            "table '{tid}' derived species_stats bounds or field offsets are invalid"
        )));
    }
    let learnsets_end = cfg
        .learnsets
        .count
        .checked_mul(4)
        .filter(|&len| len > 0)
        .and_then(|len| cfg.learnsets.offset.checked_add(len));
    if learnsets_end.is_none_or(|end| end > rom_size) {
        return Err(ProfileLoadError(format!(
            "table '{tid}' derived learnsets table exceeds rom_size {rom_size}"
        )));
    }
    for (label, schema_id) in [
        ("species_schema", cfg.species_schema.as_deref()),
        ("learnsets_schema", cfg.learnsets_schema.as_deref()),
        ("moves_schema", cfg.moves_schema.as_deref()),
    ] {
        if let Some(id) = schema_id {
            if !all_tables.contains_key(id) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' derived {label} uses unknown table '{id}'"
                )));
            }
        }
    }
    Ok(())
}

/// Prepared backing readers for one schema's derived values.
pub(crate) struct DerivedReader<'a> {
    table: &'a TableDescriptor,
    members: &'a MembersConfig,
    cfg: &'a TableDerivedConfig,
    species_names: Option<NameReader<'a>>,
    nature_names: Option<NameReader<'a>>,
    ability_names: Option<NameReader<'a>>,
    move_names: Option<NameReader<'a>>,
    species_stats: Option<SpeciesStatsReader<'a>>,
    learnsets: Option<LearnsetsReader<'a>>,
    species_schema: Option<&'a str>,
    learnsets_schema: Option<&'a str>,
    moves_schema: Option<&'a str>,
}

#[derive(Clone, Copy)]
struct SpeciesStatsReader<'a> {
    bytes: &'a [u8],
    cfg: &'a SpeciesStatsTable,
}

impl<'a> SpeciesStatsReader<'a> {
    fn open(
        rom: &'a [u8],
        cfg: &'a SpeciesStatsTable,
        max_abilities: Option<usize>,
    ) -> Option<Self> {
        let limit = max_abilities.filter(|&n| n > 0)?;
        let len = cfg.stride.checked_mul(cfg.count).filter(|&n| n > 0)?;
        let end = cfg.offset.checked_add(len)?;
        let bytes = rom.get(cfg.offset..end)?;
        let mut any_ability = false;
        for entry in bytes.chunks_exact(cfg.stride) {
            let a1 = *entry.get(cfg.ability_1_offset)?;
            let a2 = *entry.get(cfg.ability_2_offset)?;
            if a1 != 0 {
                any_ability = true;
            }
            if usize::from(a1) >= limit || usize::from(a2) >= limit {
                return None;
            }
        }
        any_ability.then_some(Self { bytes, cfg })
    }

    fn entry(&self, species: u16) -> Option<(u8, u8, u8)> {
        let slice = self
            .bytes
            .chunks_exact(self.cfg.stride)
            .nth(usize::from(species))?;
        Some((
            *slice.get(self.cfg.gender_ratio_offset)?,
            *slice.get(self.cfg.ability_1_offset)?,
            *slice.get(self.cfg.ability_2_offset)?,
        ))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct LearnsetsReader<'a> {
    rom: &'a [u8],
    ptrs: &'a [u8],
}

impl<'a> LearnsetsReader<'a> {
    pub(crate) fn open(
        rom: &'a [u8],
        cfg: &'a LearnsetsTable,
        max_moves: Option<usize>,
    ) -> Option<Self> {
        let limit = max_moves.filter(|&n| n > 0)?;
        let len = cfg.count.checked_mul(4).filter(|&n| n > 0)?;
        let end = cfg.offset.checked_add(len)?;
        let ptrs = rom.get(cfg.offset..end)?;
        for &chunk in ptrs.as_chunks::<4>().0 {
            let ptr = u32::from_le_bytes(chunk);
            let off = gba_ptr_to_offset(ptr, rom.len()).ok()?;
            if !off.is_multiple_of(2) {
                return None;
            }
            scan_learnset_entries(rom, off, Some(limit), None)?;
        }
        Some(Self { rom, ptrs })
    }

    pub(crate) fn entries(&self, species: u16) -> Option<Vec<(u8, u16)>> {
        let &chunk = self.ptrs.as_chunks::<4>().0.get(usize::from(species))?;
        let ptr = u32::from_le_bytes(chunk);
        let off = gba_ptr_to_offset(ptr, self.rom.len()).ok()?;
        let mut out = Vec::new();
        scan_learnset_entries(self.rom, off, None, Some(&mut out))?;
        Some(out)
    }
}

fn scan_learnset_entries(
    rom: &[u8],
    start: usize,
    max_moves: Option<usize>,
    mut out: Option<&mut Vec<(u8, u16)>>,
) -> Option<()> {
    for idx in 0..=MAX_LEARNSET_ENTRIES {
        let pos = start.checked_add(idx.checked_mul(2)?)?;
        let end = pos.checked_add(2)?;
        let bytes = rom.get(pos..end)?;
        let raw = u16::from_le_bytes([*bytes.first()?, *bytes.get(1)?]);
        if raw == LEARNSET_END {
            return Some(());
        }
        if idx == MAX_LEARNSET_ENTRIES {
            return None;
        }
        let level = ((raw >> 9) & 0x7F) as u8;
        let move_id = raw & 0x1FF;
        if !(1..=100).contains(&level) || move_id == 0 {
            return None;
        }
        if let Some(limit) = max_moves {
            if usize::from(move_id) >= limit {
                return None;
            }
        }
        if let Some(buf) = out.as_deref_mut() {
            buf.push((level, move_id));
        }
    }
    None
}

pub(crate) fn declared_name_count(
    name_lists: &BTreeMap<String, NameListConfig>,
    id: &str,
) -> Option<usize> {
    let cfg = name_lists.get(id)?;
    cfg.table
        .as_ref()
        .map(|t| t.count)
        .or_else(|| cfg.lookup.as_ref().map(|l| l.count))
        .or_else(|| cfg.labels.as_ref().map(Vec::len))
}

/// Vanilla Gen 3 low-byte personality salt for trainer party generation.
pub(crate) fn personality_salt(double_battle: bool, female_trainer: bool) -> u32 {
    if double_battle {
        0x80
    } else if female_trainer {
        0x78
    } else {
        0x88
    }
}

/// Sums raw Gen 3 text bytes up to the `0xFF` terminator.
pub(crate) fn byte_sum_to_eos(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .take_while(|&&b| b != GEN3_EOS)
        .map(|&b| u32::from(b))
        .sum()
}

/// Maps species `genderRatio` and personality low byte to a gender label.
pub(crate) fn member_gender(gender_ratio: u8, personality: u32) -> &'static str {
    match gender_ratio {
        0 => "Male",
        254 => "Female",
        255 => "Genderless",
        ratio if (personality & 0xFF) < u32::from(ratio) => "Female",
        _ => "Male",
    }
}

/// Computes up to 4 initial level-up moves matching Gen 3 `GiveBoxMonInitialMoveset`.
pub(crate) fn compute_default_moves(learnset: &[(u8, u16)], level: u8) -> Vec<u16> {
    let mut moves = Vec::with_capacity(4);
    for &(move_level, move_id) in learnset {
        if move_level > level {
            break;
        }
        if move_id == 0 || moves.contains(&move_id) {
            continue;
        }
        if moves.len() < 4 {
            moves.push(move_id);
        } else {
            moves.remove(0);
            moves.push(move_id);
        }
    }
    moves
}

impl<'a> DerivedReader<'a> {
    pub(crate) fn open(
        rom: &'a [u8],
        table: &'a TableDescriptor,
        members: &'a MembersConfig,
        cfg: &'a TableDerivedConfig,
        name_lists: &'a BTreeMap<String, NameListConfig>,
        table_enabled: impl Fn(&str) -> bool,
    ) -> Self {
        let open_list = |id: &str| NameReader::open(rom, name_lists.get(id)?).ok();
        let species_names = open_list(&cfg.species_names);
        let nature_names = open_list(&cfg.nature_names);
        let ability_names = open_list(&cfg.ability_names);
        let move_names = open_list(&cfg.move_names);
        let species_stats = SpeciesStatsReader::open(
            rom,
            &cfg.species_stats,
            declared_name_count(name_lists, &cfg.ability_names),
        );
        let learnsets = LearnsetsReader::open(
            rom,
            &cfg.learnsets,
            declared_name_count(name_lists, &cfg.move_names),
        );
        let enabled_schema =
            |opt: &'a Option<String>| opt.as_deref().filter(|id| table_enabled(id));
        Self {
            table,
            members,
            cfg,
            species_names,
            nature_names,
            ability_names,
            move_names,
            species_stats,
            learnsets,
            species_schema: enabled_schema(&cfg.species_schema),
            learnsets_schema: enabled_schema(&cfg.learnsets_schema),
            moves_schema: enabled_schema(&cfg.moves_schema),
        }
    }

    pub(crate) fn of(
        &self,
        rom: &[u8],
        rec: &[u8],
        rec_start: usize,
        record: &EntityRecord,
    ) -> Vec<DerivedValue> {
        let Ok(info) = resolve_members(rom, rec, self.table, self.members, rec_start) else {
            return Vec::new();
        };
        if info.size == 0 {
            return Vec::new();
        }
        let Some(name_field) = self
            .table
            .fields
            .iter()
            .find(|f| f.name == self.cfg.trainer_name_field)
        else {
            return Vec::new();
        };
        let Some(raw_trainer_name) = name_field
            .offset
            .checked_add(name_field.length)
            .and_then(|end| rec.get(name_field.offset..end))
        else {
            return Vec::new();
        };
        let trainer_sum = byte_sum_to_eos(raw_trainer_name);
        let double_battle = bool_flag(record.fields.get(&self.cfg.double_battle_field));
        let female_trainer = bool_flag(record.fields.get(&self.cfg.gender_field));
        let salt = personality_salt(double_battle, female_trainer);
        let has_custom_moves = (info.flags & (1u8 << self.cfg.custom_moves_bit)) != 0;

        let trainer_name_origin = self.top_origin(&self.cfg.trainer_name_field);
        let gender_origin = self.top_origin(&self.cfg.gender_field);
        let double_origin = self.top_origin(&self.cfg.double_battle_field);

        let mut running_hash = self.species_names.is_some().then_some(0u32);
        let mut prior_species: Vec<ValueOrigin> = Vec::with_capacity(usize::from(info.size));
        let mut out = Vec::new();

        for slot in 0..info.size {
            let species_key = self.members.field_name(slot, &self.cfg.species_field);
            let level_key = self.members.field_name(slot, &self.cfg.level_field);
            let Some(species) = u16_value(record.fields.get(&species_key)) else {
                running_hash = None;
                continue;
            };
            let species_origin = self.member_origin(slot, &self.cfg.species_field);
            prior_species.push(species_origin.clone());

            let personality = match (running_hash, self.species_names) {
                (Some(hash), Some(names)) => {
                    if let Some(sp_bytes) = names.raw_entry_bytes(u32::from(species)) {
                        let next = hash
                            .wrapping_add(trainer_sum)
                            .wrapping_add(byte_sum_to_eos(sp_bytes));
                        running_hash = Some(next);
                        Some((next << 8).wrapping_add(salt))
                    } else {
                        running_hash = None;
                        None
                    }
                }
                _ => {
                    running_hash = None;
                    None
                }
            };

            if let (Some(pid), Some(natures)) = (personality, self.nature_names) {
                if let Some(nature_name) = natures.shown(pid % 25) {
                    let mut decided_by = vec![
                        trainer_name_origin.clone(),
                        gender_origin.clone(),
                        double_origin.clone(),
                    ];
                    decided_by.extend(prior_species.iter().cloned());
                    out.push(DerivedValue {
                        id: self.members.field_name(slot, "nature"),
                        label: "Nature".into(),
                        value: nature_name,
                        items: Vec::new(),
                        member: Some(slot),
                        group: Some("Traits".into()),
                        reason: "Worked out in battle from the trainer's name, gender, battle style, and species.".into(),
                        decided_by,
                    });
                }
            }

            let species_record_origin = self.species_schema.map(|schema_id| {
                let label = self
                    .species_names
                    .and_then(|n| n.shown(u32::from(species)))
                    .unwrap_or_else(|| format!("#{species}"));
                ValueOrigin::Record {
                    record: RecordRef {
                        schema_id: schema_id.to_owned(),
                        id: EntityId::from(species.to_string()),
                    },
                    label,
                }
            });

            if let Some((gender_ratio, ability_1, ability_2)) =
                self.species_stats.and_then(|stats| stats.entry(species))
            {
                if let Some(abilities) = self.ability_names {
                    let pid_low = personality.unwrap_or(salt);
                    let ability_id = if ability_2 != 0 && (pid_low & 1) == 1 {
                        ability_2
                    } else {
                        ability_1
                    };
                    if ability_id != 0 {
                        if let Some(ability_name) = abilities.shown(u32::from(ability_id)) {
                            let reason = if ability_2 == 0 {
                                "Fixed by this species's only ability."
                            } else {
                                "Normal trainers always use this species's first ability slot in vanilla battles."
                            };
                            let mut decided_by = vec![species_origin.clone()];
                            if let Some(origin) = species_record_origin.clone() {
                                decided_by.push(origin);
                            }
                            out.push(DerivedValue {
                                id: self.members.field_name(slot, "ability"),
                                label: "Ability".into(),
                                value: ability_name,
                                items: Vec::new(),
                                member: Some(slot),
                                group: Some("Traits".into()),
                                reason: reason.into(),
                                decided_by,
                            });
                        }
                    }
                }

                let fixed_gender = matches!(gender_ratio, 0 | 254 | 255);
                let mut gender_decided_by = if fixed_gender {
                    vec![species_origin.clone()]
                } else {
                    vec![
                        gender_origin.clone(),
                        double_origin.clone(),
                        species_origin.clone(),
                    ]
                };
                if let Some(origin) = species_record_origin {
                    gender_decided_by.push(origin);
                }
                let gender_reason = if fixed_gender {
                    "Fixed by the species's gender ratio."
                } else {
                    "Worked out in battle from the trainer's gender, battle style, and species ratio."
                };
                out.push(DerivedValue {
                    id: self.members.field_name(slot, "gender"),
                    label: "Gender".into(),
                    value: member_gender(gender_ratio, salt).into(),
                    items: Vec::new(),
                    member: Some(slot),
                    group: Some("Traits".into()),
                    reason: gender_reason.into(),
                    decided_by: gender_decided_by,
                });
            }

            if !has_custom_moves {
                if let (Some(level), Some(learnsets), Some(moves_reader)) = (
                    u8_value(record.fields.get(&level_key)),
                    self.learnsets,
                    self.move_names,
                ) {
                    if let Some(entries) = learnsets.entries(species) {
                        let move_ids = compute_default_moves(&entries, level);
                        let items: Option<Vec<DerivedListItem>> = move_ids
                            .into_iter()
                            .map(|id| {
                                Some(DerivedListItem {
                                    text: moves_reader.shown(u32::from(id))?,
                                    detail: None,
                                    target: self.moves_schema.map(|schema_id| RecordRef {
                                        schema_id: schema_id.to_owned(),
                                        id: EntityId::from(id.to_string()),
                                    }),
                                })
                            })
                            .collect();
                        if let Some(items) = items {
                            let summary = if items.is_empty() {
                                "None".into()
                            } else {
                                items
                                    .iter()
                                    .map(|i| i.text.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            };
                            let level_origin = self.member_origin(slot, &self.cfg.level_field);
                            let mut decided_by = vec![species_origin, level_origin];
                            if let Some(schema_id) = self.learnsets_schema {
                                let label = self
                                    .species_names
                                    .and_then(|n| n.shown(u32::from(species)))
                                    .map_or_else(
                                        || format!("#{species} learnset"),
                                        |name| format!("{name} learnset"),
                                    );
                                decided_by.push(ValueOrigin::Record {
                                    record: RecordRef {
                                        schema_id: schema_id.to_owned(),
                                        id: EntityId::from(species.to_string()),
                                    },
                                    label,
                                });
                            }
                            out.push(DerivedValue {
                                id: self.members.field_name(slot, "default_moves"),
                                label: "Default moves".into(),
                                value: summary,
                                items,
                                member: Some(slot),
                                group: Some("Moves".into()),
                                reason: "Uses the last 4 level-up moves up to this level because this layout does not store custom moves.".into(),
                                decided_by,
                            });
                        }
                    }
                }
            }
        }
        out
    }

    fn top_origin(&self, field: &str) -> ValueOrigin {
        let label = self
            .table
            .fields
            .iter()
            .find(|f| f.name == field)
            .map_or_else(|| field.to_owned(), |f| f.label.clone());
        ValueOrigin::Field {
            field: field.to_owned(),
            label,
        }
    }

    fn member_origin(&self, slot: u8, field: &str) -> ValueOrigin {
        let full = self.members.field_name(slot, field);
        let slot_num = (usize::from(slot) + 1).to_string();
        let label = self
            .members
            .fields
            .iter()
            .find(|f| f.name == field)
            .map_or_else(|| full.clone(), |f| f.label.replace("{slot}", &slot_num));
        ValueOrigin::Field { field: full, label }
    }
}

fn bool_flag(value: Option<&FieldValue>) -> bool {
    match value {
        Some(FieldValue::Bool(v)) => *v,
        Some(FieldValue::U8(v)) => *v != 0,
        _ => false,
    }
}

fn u16_value(value: Option<&FieldValue>) -> Option<u16> {
    match value {
        Some(FieldValue::U16(v)) => Some(*v),
        Some(FieldValue::U8(v)) => Some(u16::from(*v)),
        _ => None,
    }
}

fn u8_value(value: Option<&FieldValue>) -> Option<u8> {
    match value {
        Some(FieldValue::U8(v)) => Some(*v),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;

    use crate::adapters::gba_platform::GbaPlatformAdapter;
    use crate::adapters::gen3::names::{NameListConfig, NameTable};
    use crate::adapters::gen3_engine::tests::{
        retail_emerald, synthetic_emerald_fixture, SPECIES_NAMES_AT,
    };
    use crate::adapters::gen3_engine::{encode_gen3_text, Gen3Adapter, GBA_ROM_BASE_ADDR};
    use crate::homebrew_fixture::compute_header_checksum;
    use crate::sdk::{
        AdapterError, DerivedValue, EntityId, FieldAvailability, FieldValue, GameAdapter,
        PlatformAdapter, StagedEdit, ValueOrigin,
    };

    use super::{LearnsetsTable, SpeciesStatsTable, TableDerivedConfig};

    pub(crate) const ABILITY_NAMES_AT: usize = 0x0600;
    pub(crate) const MOVE_NAMES_AT: usize = 0x0640;
    pub(crate) const SPECIES_STATS_AT: usize = 0x06C0;
    pub(crate) const LEARNSETS_PTR_AT: usize = 0x0740;
    pub(crate) const LEARNSET_DATA_AT: usize = 0x0760;

    fn write_gen3_names(rom: &mut [u8], at: usize, stride: usize, names: &[&str]) {
        for (i, name) in names.iter().enumerate() {
            let start = at + i * stride;
            let bytes = encode_gen3_text(name, stride).expect("encode name");
            rom[start..start + stride].copy_from_slice(&bytes);
        }
    }

    /// Clean-room trainer ROM with species stats, learnsets, abilities, moves, and styles.
    pub(crate) fn derived_practice_fixture() -> (Vec<u8>, Gen3Adapter) {
        let (mut rom, base_adapter) = synthetic_emerald_fixture();
        let mut profile = base_adapter.profile().clone();

        // Trainer 1 ("REX", male, single battle, flags=0): slot 0 = species 1 lvl 15, slot 1 = species 2 lvl 17.
        let t1 = 0x0400 + 40;
        rom[t1 + 2] = 0x00; // male
        rom[t1 + 4..t1 + 16].copy_from_slice(&encode_gen3_text("REX", 12).expect("REX"));
        rom[t1 + 24] = 0; // single battle
        rom[0x0800 + 2] = 15;
        rom[0x0800 + 4..0x0800 + 6].copy_from_slice(&1u16.to_le_bytes());
        rom[0x0808 + 2] = 17;
        rom[0x0808 + 4..0x0808 + 6].copy_from_slice(&2u16.to_le_bytes());

        // Trainer 2 ("VENA", female, flags=3 custom moves): slot 0 = species 1 lvl 12.
        let t2 = 0x0400 + 80;
        rom[t2] = 0x03;
        rom[t2 + 2] = 0x80; // female
        rom[t2 + 4..t2 + 16].copy_from_slice(&encode_gen3_text("VENA", 12).expect("VENA"));
        rom[t2 + 24] = 0;
        rom[0x0900 + 2] = 12;
        rom[0x0900 + 4..0x0900 + 6].copy_from_slice(&1u16.to_le_bytes());

        // Species names at SPECIES_NAMES_AT (stride 11, count 3): 0=NONE, 1=FOXPUP, 2=CRAB.
        write_gen3_names(&mut rom, SPECIES_NAMES_AT, 11, &["NONE", "FOXPUP", "CRAB"]);
        // Ability names at ABILITY_NAMES_AT (stride 13, count 4).
        write_gen3_names(
            &mut rom,
            ABILITY_NAMES_AT,
            13,
            &["NONE", "SWIFT", "GUARD", "SPARK"],
        );
        // Move names at MOVE_NAMES_AT (stride 13, count 7).
        write_gen3_names(
            &mut rom,
            MOVE_NAMES_AT,
            13,
            &["NONE", "GUST", "SPARK", "PEBBLE", "DASH", "SHIELD", "BOLT"],
        );

        // Species 1 (FOXPUP) at stride 28: 50/50 gender ratio, abilities Swift (1) and Guard (2).
        let sp1 = SPECIES_STATS_AT + 28;
        rom[sp1 + 16] = 127;
        rom[sp1 + 22] = 1;
        rom[sp1 + 23] = 2;
        // Species 2 (CRAB): gender_ratio=254 (always female), ability_1=2 (Guard), ability_2=0.
        let sp2 = SPECIES_STATS_AT + 56;
        rom[sp2 + 16] = 254;
        rom[sp2 + 22] = 2;
        rom[sp2 + 23] = 0;

        // Learnsets: 3 pointers at LEARNSETS_PTR_AT.
        let encode_entry = |level: u16, move_id: u16| -> [u8; 2] {
            ((level << 9) | (move_id & 0x1FF)).to_le_bytes()
        };
        let ls0_off = LEARNSET_DATA_AT;
        rom[ls0_off..ls0_off + 2].copy_from_slice(&0xFFFFu16.to_le_bytes());
        let ls1_off = ls0_off + 4;
        let ls1_entries = [
            encode_entry(1, 1),  // Gust
            encode_entry(5, 2),  // Spark
            encode_entry(8, 3),  // Pebble
            encode_entry(10, 4), // Dash
            encode_entry(12, 2), // Spark (duplicate: must not shift Gust out)
            encode_entry(14, 5), // Shield (shifts Gust out -> Spark, Pebble, Dash, Shield)
            encode_entry(20, 6), // Bolt (above level 15: stops)
            0xFFFFu16.to_le_bytes(),
        ];
        for (i, bytes) in ls1_entries.iter().enumerate() {
            rom[ls1_off + i * 2..ls1_off + i * 2 + 2].copy_from_slice(bytes);
        }
        let ls2_off = ls1_off + ls1_entries.len() * 2;
        let ls2_entries = [
            encode_entry(1, 3),
            encode_entry(9, 5),
            0xFFFFu16.to_le_bytes(),
        ];
        for (i, bytes) in ls2_entries.iter().enumerate() {
            rom[ls2_off + i * 2..ls2_off + i * 2 + 2].copy_from_slice(bytes);
        }
        for (i, off) in [ls0_off, ls1_off, ls2_off].into_iter().enumerate() {
            let ptr = GBA_ROM_BASE_ADDR + off as u32;
            rom[LEARNSETS_PTR_AT + i * 4..LEARNSETS_PTR_AT + i * 4 + 4]
                .copy_from_slice(&ptr.to_le_bytes());
        }

        rom[0xBD] = compute_header_checksum(&rom);
        let header = GbaPlatformAdapter::new().probe_header(&rom).expect("probe");
        profile.base_sha256 = header.sha256;

        profile.name_lists.insert(
            "abilities".into(),
            NameListConfig {
                table: Some(NameTable {
                    offset: ABILITY_NAMES_AT,
                    stride: 13,
                    count: 4,
                    pointer_at: None,
                    text_len: None,
                }),
                lookup: None,
                labels: None,
                title_case: true,
                zero_name: None,
                detail: None,
            },
        );
        profile.name_lists.insert(
            "moves".into(),
            NameListConfig {
                table: Some(NameTable {
                    offset: MOVE_NAMES_AT,
                    stride: 13,
                    count: 7,
                    pointer_at: None,
                    text_len: None,
                }),
                lookup: None,
                labels: None,
                title_case: true,
                zero_name: None,
                detail: None,
            },
        );
        profile.name_lists.insert(
            "natures".into(),
            NameListConfig {
                table: None,
                lookup: None,
                labels: Some((0..25).map(|n| format!("Style{n}")).collect()),
                title_case: false,
                zero_name: None,
                detail: None,
            },
        );

        let trainers = profile
            .tables
            .records
            .get_mut("trainers")
            .expect("trainers");
        trainers.derived = Some(TableDerivedConfig {
            trainer_name_field: "trainer_name".into(),
            gender_field: "gender".into(),
            double_battle_field: "double_battle".into(),
            species_field: "species".into(),
            level_field: "lvl".into(),
            custom_moves_bit: 0,
            custom_moves_field: Some("moves".into()),
            species_names: "species".into(),
            nature_names: "natures".into(),
            ability_names: "abilities".into(),
            move_names: "moves".into(),
            species_stats: SpeciesStatsTable {
                offset: SPECIES_STATS_AT,
                stride: 28,
                count: 3,
                gender_ratio_offset: 16,
                ability_1_offset: 22,
                ability_2_offset: 23,
            },
            learnsets: LearnsetsTable {
                offset: LEARNSETS_PTR_AT,
                count: 3,
            },
            species_schema: None,
            learnsets_schema: None,
            moves_schema: None,
        });

        let adapter = Gen3Adapter::from_profile(profile).expect("build derived adapter");
        (rom, adapter)
    }

    fn find_derived<'a>(list: &'a [DerivedValue], id: &str) -> &'a DerivedValue {
        list.iter()
            .find(|d| d.id == id)
            .unwrap_or_else(|| panic!("missing derived '{id}' in {list:?}"))
    }

    #[test]
    fn gen3_view_entity_emits_can_be_stored_for_absent_layout_fields_and_not_stored_for_evs() {
        let (rom, adapter) = derived_practice_fixture();

        // Trainer 1 uses flags=0 (no held_item stored) and has 2 members; unshared 0->2 upgrades in place.
        let t1 = adapter
            .view_entity(&rom, "trainers", &EntityId::from("1"))
            .expect("view trainer 1");
        let expected_item_action = Some(crate::sdk::EnableStorageAction {
            label: "Store held items".into(),
            impact: "Upgrades this party layout in place and leaves other members empty.".into(),
            field: "party_has_items".into(),
            value: FieldValue::Bool(true),
        });
        assert_eq!(
            t1.availability.get("party_0_held_item"),
            Some(&FieldAvailability::CanBeStored {
                reason: "This layout does not store held items yet.".into(),
                enable_action: expected_item_action.clone(),
            })
        );
        assert_eq!(
            t1.availability.get("party_1_held_item"),
            Some(&FieldAvailability::CanBeStored {
                reason: "This layout does not store held items yet.".into(),
                enable_action: expected_item_action,
            })
        );
        assert_eq!(
            t1.availability.get("party_0_evs"),
            Some(&FieldAvailability::NotStored {
                reason: "Always 0 on normal trainers; changing them requires new game code.".into(),
            })
        );
        assert_eq!(
            t1.availability.get("party_1_evs"),
            Some(&FieldAvailability::NotStored {
                reason: "Always 0 on normal trainers; changing them requires new game code.".into(),
            })
        );
        // Stored fields default to Stored and are omitted from availability.
        assert!(!t1.availability.contains_key("party_0_species"));
        assert!(!t1.availability.contains_key("party_0_lvl"));
        // Inactive slot 2 has no availability entries.
        assert!(!t1.availability.contains_key("party_2_held_item"));
        assert!(!t1.availability.contains_key("party_2_evs"));

        // Trainer 2 uses flags=3 (held_item IS stored), so held_item is absent from availability while evs stays NotStored.
        let t2 = adapter
            .view_entity(&rom, "trainers", &EntityId::from("2"))
            .expect("view trainer 2");
        assert!(!t2.availability.contains_key("party_0_held_item"));
        assert_eq!(
            t2.availability.get("party_0_evs"),
            Some(&FieldAvailability::NotStored {
                reason: "Always 0 on normal trainers; changing them requires new game code.".into(),
            })
        );
    }

    #[test]
    fn gen3_stage_edit_and_edit_reasons_refuse_can_be_stored_and_not_stored_fields_with_reason() {
        let (rom, adapter) = derived_practice_fixture();

        let item_err = adapter
            .stage_edit(
                &rom,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("1"),
                    changes: BTreeMap::from([("party_0_held_item".into(), FieldValue::U16(10))]),
                },
            )
            .expect_err("CanBeStored field must be refused in stage_edit");
        assert_eq!(
            item_err,
            AdapterError::ConstraintViolation {
                field: "party_0_held_item".into(),
                message: "This layout does not store held items yet.".into(),
            }
        );

        let ev_err = adapter
            .stage_edit(
                &rom,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("1"),
                    changes: BTreeMap::from([("party_0_evs".into(), FieldValue::U8(4))]),
                },
            )
            .expect_err("NotStored field must be refused in stage_edit");
        assert_eq!(
            ev_err,
            AdapterError::ConstraintViolation {
                field: "party_0_evs".into(),
                message: "Always 0 on normal trainers; changing them requires new game code."
                    .into(),
            }
        );
    }

    #[test]
    fn gen3_derived_personality_nature_ability_gender_and_default_moves_compute_on_clean_room_fixture(
    ) {
        let (rom, adapter) = derived_practice_fixture();

        let t1 = adapter
            .view_entity(&rom, "trainers", &EntityId::from("1"))
            .expect("view trainer 1");

        // Slot 0: REX (605) + FOXPUP (1214) = 1819; pid = (1819 << 8) + 0x88 = 465800; 465800 % 25 = 0.
        let n0 = find_derived(&t1.derived, "party_0_nature");
        assert_eq!(n0.value, "Style0");
        assert_eq!(n0.member, Some(0));
        assert!(n0.decided_by.contains(&ValueOrigin::Field {
            field: "trainer_name".into(),
            label: "Name".into(),
        }));
        assert!(n0.decided_by.contains(&ValueOrigin::Field {
            field: "double_battle".into(),
            label: "Double battle".into(),
        }));
        assert!(n0.decided_by.contains(&ValueOrigin::Field {
            field: "gender".into(),
            label: "Gender".into(),
        }));
        assert!(n0.decided_by.contains(&ValueOrigin::Field {
            field: "party_0_species".into(),
            label: "Party 1 species".into(),
        }));

        let a0 = find_derived(&t1.derived, "party_0_ability");
        assert_eq!(a0.value, "Swift");
        assert_eq!(a0.member, Some(0));
        assert_eq!(
            a0.decided_by,
            vec![ValueOrigin::Field {
                field: "party_0_species".into(),
                label: "Party 1 species".into(),
            }]
        );

        let g0 = find_derived(&t1.derived, "party_0_gender");
        assert_eq!(g0.value, "Male");
        assert_eq!(g0.member, Some(0));

        // Default moves for FOXPUP at level 15: Spark, Pebble, Dash, Shield (duplicate Spark skipped).
        let m0 = find_derived(&t1.derived, "party_0_default_moves");
        assert_eq!(m0.value, "Spark, Pebble, Dash, Shield");
        assert_eq!(m0.member, Some(0));
        let item_texts: Vec<&str> = m0.items.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(item_texts, ["Spark", "Pebble", "Dash", "Shield"]);
        assert!(m0.decided_by.contains(&ValueOrigin::Field {
            field: "party_0_species".into(),
            label: "Party 1 species".into(),
        }));
        assert!(m0.decided_by.contains(&ValueOrigin::Field {
            field: "party_0_lvl".into(),
            label: "Party 1 level".into(),
        }));

        // Slot 1 accumulates nameHash: 1819 + 605 + 768 = 3192; pid = (3192 << 8) + 0x88 = 817288; 817288 % 25 = 13.
        let n1 = find_derived(&t1.derived, "party_1_nature");
        assert_eq!(n1.value, "Style13");
        assert_eq!(n1.member, Some(1));
        assert_eq!(find_derived(&t1.derived, "party_1_ability").value, "Guard");
        assert_eq!(find_derived(&t1.derived, "party_1_gender").value, "Female");
        assert_eq!(
            find_derived(&t1.derived, "party_1_default_moves").value,
            "Pebble, Shield"
        );

        // Trainer 2 (female, flags=3 custom moves): 50/50 FOXPUP uses salt 0x78 < 127 => Female; no default moves.
        let t2 = adapter
            .view_entity(&rom, "trainers", &EntityId::from("2"))
            .expect("view trainer 2");
        assert_eq!(find_derived(&t2.derived, "party_0_gender").value, "Female");
        assert!(t2.derived.iter().all(|d| d.id != "party_0_default_moves"));
    }

    #[test]
    fn gen3_view_entity_omits_derived_value_cleanly_when_backing_table_shape_fails() {
        let (base_rom, adapter) = derived_practice_fixture();

        // Corrupt species_stats ability byte out of range -> omits ability & gender, keeps nature & default moves.
        let mut bad_stats = base_rom.clone();
        bad_stats[SPECIES_STATS_AT + 28 + 22] = 0xFE;
        let view = adapter
            .view_entity(&bad_stats, "trainers", &EntityId::from("1"))
            .expect("view still succeeds with bad species_stats");
        assert!(view.derived.iter().any(|d| d.id == "party_0_nature"));
        assert!(view.derived.iter().any(|d| d.id == "party_0_default_moves"));
        assert!(view.derived.iter().all(|d| d.id != "party_0_ability"));
        assert!(view.derived.iter().all(|d| d.id != "party_0_gender"));

        // Corrupt both ability_names and species_stats -> must still fail closed and omit gender too.
        let mut bad_both = base_rom.clone();
        bad_both[ABILITY_NAMES_AT..ABILITY_NAMES_AT + 13].fill(0xBB);
        bad_both[SPECIES_STATS_AT + 28 + 22] = 0xFE;
        let view = adapter
            .view_entity(&bad_both, "trainers", &EntityId::from("1"))
            .expect("view still succeeds when both ability_names and species_stats fail");
        assert!(view.derived.iter().any(|d| d.id == "party_0_nature"));
        assert!(view.derived.iter().any(|d| d.id == "party_0_default_moves"));
        assert!(view.derived.iter().all(|d| d.id != "party_0_ability"));
        assert!(view.derived.iter().all(|d| d.id != "party_0_gender"));

        // Corrupt learnset pointer -> omits default moves, keeps nature, ability, and gender.
        let mut bad_learnsets = base_rom.clone();
        bad_learnsets[LEARNSETS_PTR_AT..LEARNSETS_PTR_AT + 4].fill(0x00);
        let view = adapter
            .view_entity(&bad_learnsets, "trainers", &EntityId::from("1"))
            .expect("view still succeeds with bad learnsets");
        assert!(view.derived.iter().any(|d| d.id == "party_0_nature"));
        assert!(view.derived.iter().any(|d| d.id == "party_0_ability"));
        assert!(view.derived.iter().any(|d| d.id == "party_0_gender"));
        assert!(view.derived.iter().all(|d| d.id != "party_0_default_moves"));

        // Corrupt species_names (missing 0xFF terminator) -> omits nature, keeps default moves.
        let mut bad_names = base_rom;
        bad_names[SPECIES_NAMES_AT..SPECIES_NAMES_AT + 11].fill(0xBB);
        let view = adapter
            .view_entity(&bad_names, "trainers", &EntityId::from("1"))
            .expect("view still succeeds with bad species_names");
        assert!(view.derived.iter().all(|d| d.id != "party_0_nature"));
        assert!(view.derived.iter().any(|d| d.id == "party_0_default_moves"));
    }

    #[test]
    #[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
    fn emerald_rom_verifies_derived_traits_and_default_moves_without_printing_retail_data() {
        let (rom, adapter) = retail_emerald();
        let ids: Vec<EntityId> = (0..855).map(|id: u32| id.to_string().into()).collect();
        fn find_id<'a>(list: &'a [DerivedValue], id: &str) -> &'a DerivedValue {
            list.iter()
                .find(|d| d.id == id)
                .unwrap_or_else(|| panic!("missing derived '{id}' (count={})", list.len()))
        }
        let (mut checked_members, mut default_move_members, mut custom_move_members) = (0, 0, 0);
        for view in adapter.view_entities(&rom, "trainers", &ids) {
            let view = view.expect("view");
            let Some(FieldValue::U8(size)) = view.record.fields.get("party_size") else {
                panic!("missing party_size");
            };
            let Some(FieldValue::U8(flags)) = view.record.fields.get("party_flags") else {
                panic!("missing party_flags");
            };
            for slot in 0..*size {
                checked_members += 1;
                let ev_key = format!("party_{slot}_evs");
                assert!(matches!(
                    view.availability.get(&ev_key),
                    Some(FieldAvailability::NotStored { .. })
                ));
                let nature = find_id(&view.derived, &format!("party_{slot}_nature"));
                assert!(!nature.value.is_empty() && !nature.decided_by.is_empty());
                let ability = find_id(&view.derived, &format!("party_{slot}_ability"));
                assert!(!ability.value.is_empty());
                let gender = find_id(&view.derived, &format!("party_{slot}_gender"));
                assert!(matches!(
                    gender.value.as_str(),
                    "Male" | "Female" | "Genderless"
                ));
                let moves_id = format!("party_{slot}_default_moves");
                if flags & 1 == 0 {
                    default_move_members += 1;
                    let moves = find_id(&view.derived, &moves_id);
                    assert!(!moves.items.is_empty() && moves.items.len() <= 4);
                    assert!(!moves.decided_by.is_empty());
                } else {
                    custom_move_members += 1;
                    assert!(view.derived.iter().all(|d| d.id != moves_id));
                }
            }
        }
        assert_eq!(checked_members, 1825);
        assert!(default_move_members > 0 && custom_move_members > 0);
    }
}
