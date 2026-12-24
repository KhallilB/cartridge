use std::collections::BTreeSet;

use serde::Deserialize;

use crate::adapters::gen3::map::*;
use crate::adapters::gen3_engine::{gba_ptr_to_offset, ProfileLoadError, GBA_HEADER_LEN};
use crate::sdk::*;

const MAP_EVENTS_SIZE: usize = 20;
pub(super) const OBJECT_EVENT_SIZE: usize = 24;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapEventsConfig {
    pub label: String,
    pub trainerbattle_opcode: u8,
    pub linked_trainer_schema: String,
    /// Other types pick their opponent while the game runs, so their trainer id is a placeholder.
    pub fixed_opponent_battle_types: Vec<u8>,
    pub max_script_scan_bytes: usize,
}

pub fn validate_map_configs(
    maps: Option<&MapTableConfig>,
    events: Option<&MapEventsConfig>,
    rom_size: usize,
    table_names: &BTreeSet<&str>,
) -> Result<(), ProfileLoadError> {
    let fail = |m: &str| Err(ProfileLoadError(m.into()));
    if events.is_some() && maps.is_none() {
        return fail("tables.map_events requires tables.maps");
    }
    if let Some(m) = maps {
        let end = m
            .bank_sizes
            .len()
            .checked_mul(4)
            .and_then(|b| m.groups_offset.checked_add(b));
        let counts_ok = m.primary_metatile_count > 0
            && m.secondary_metatile_count > 0
            && m.tiles_per_primary > 0
            && m.tiles_per_secondary > 0;
        if !(1..=256).contains(&m.bank_sizes.len())
            || m.bank_sizes.iter().any(|&c| c > 256)
            || m.groups_offset < GBA_HEADER_LEN
            || end.is_none_or(|e| e > rom_size)
            || !counts_ok
            || !(1..=16).contains(&m.total_palettes)
            || m.primary_palette_count > m.total_palettes
        {
            return fail("invalid maps table config");
        }
    }
    if let Some(e) = events {
        if !table_names.contains(e.linked_trainer_schema.as_str())
            || !(4..=1024).contains(&e.max_script_scan_bytes)
            || e.fixed_opponent_battle_types.is_empty()
        {
            return fail("invalid map_events table config");
        }
    }
    Ok(())
}

pub fn verify_map_groups(
    rom: &[u8],
    base_rom: Option<&[u8]>,
    cfg: &MapTableConfig,
) -> Result<(), String> {
    let str_err = |e: AdapterError| e.to_string();
    for (bank, &count) in cfg.bank_sizes.iter().enumerate() {
        let ptr_off = add_off(cfg.groups_offset, bank.saturating_mul(4)).map_err(str_err)?;
        let ptr = check_u32_eq(rom, base_rom, ptr_off, &format!("map bank {bank}"))?;
        let bank_off = gba_ptr_to_offset(ptr, rom.len()).map_err(str_err)?;
        if count
            .checked_mul(4)
            .and_then(|n| bank_off.checked_add(n))
            .is_none_or(|e| e > rom.len())
        {
            return Err(format!("map bank {bank} exceeds ROM size"));
        }
        for map_idx in 0..count {
            let hdr_ptr_off = add_off(bank_off, map_idx.saturating_mul(4)).map_err(str_err)?;
            let hdr_ptr = check_u32_eq(
                rom,
                base_rom,
                hdr_ptr_off,
                &format!("map {bank}:{map_idx} header"),
            )?;
            let hdr_off = gba_ptr_to_offset(hdr_ptr, rom.len()).map_err(str_err)?;
            rom_slice(rom, hdr_off, MAP_HEADER_SIZE).map_err(str_err)?;

            let layout_ptr = check_u32_eq(rom, base_rom, hdr_off, "map layout")?;
            let layout_off = gba_ptr_to_offset(layout_ptr, rom.len()).map_err(str_err)?;
            rom_slice(rom, layout_off, 24).map_err(str_err)?;
            let w = check_u32_eq(rom, base_rom, layout_off, "map width")?;
            let h = check_u32_eq(rom, base_rom, layout_off + 4, "map height")?;
            let grid_ptr = check_u32_eq(rom, base_rom, layout_off + 0x0C, "map grid")?;
            let grid_off = gba_ptr_to_offset(grid_ptr, rom.len()).map_err(str_err)?;
            let grid_len = (w as usize)
                .checked_mul(h as usize)
                .and_then(|n| n.checked_mul(2))
                .ok_or_else(|| "map grid bounds overflow".to_owned())?;
            rom_slice(rom, grid_off, grid_len).map_err(str_err)?;

            let pri_ptr = check_u32_eq(rom, base_rom, layout_off + 0x10, "primary tileset")?;
            verify_tileset_provenance(rom, base_rom, pri_ptr)?;
            let sec_ptr = check_u32_eq(rom, base_rom, layout_off + 0x14, "secondary tileset")?;
            if sec_ptr != 0 {
                verify_tileset_provenance(rom, base_rom, sec_ptr)?;
            }

            let ev_ptr = check_u32_eq(rom, base_rom, hdr_off + 4, "map events")?;
            if ev_ptr != 0 {
                let ev_off = gba_ptr_to_offset(ev_ptr, rom.len()).map_err(str_err)?;
                let ev = rom_slice(rom, ev_off, MAP_EVENTS_SIZE).map_err(str_err)?;
                let count_ev = ev[0];
                if let Some(base) = base_rom {
                    let base_ev = rom_slice(base, ev_off, MAP_EVENTS_SIZE).map_err(str_err)?;
                    if count_ev != base_ev[0] {
                        return Err("map object event count diverged from base ROM".into());
                    }
                }
                let obj_ptr = check_u32_eq(rom, base_rom, ev_off + 4, "object events")?;
                if count_ev > 0 || obj_ptr != 0 {
                    let obj_off = gba_ptr_to_offset(obj_ptr, rom.len()).map_err(str_err)?;
                    rom_slice(
                        rom,
                        obj_off,
                        usize::from(count_ev).saturating_mul(OBJECT_EVENT_SIZE),
                    )
                    .map_err(str_err)?;
                }
            }
        }
    }
    Ok(())
}

fn check_u32_eq(
    rom: &[u8],
    base_rom: Option<&[u8]>,
    off: usize,
    label: &str,
) -> Result<u32, String> {
    let val = read_u32(rom, off).map_err(|e| e.to_string())?;
    if let Some(base) = base_rom {
        if val != read_u32(base, off).map_err(|e| e.to_string())? {
            return Err(format!("{label} pointer/value diverged from base ROM"));
        }
    }
    Ok(val)
}

fn verify_tileset_provenance(rom: &[u8], base_rom: Option<&[u8]>, ptr: u32) -> Result<(), String> {
    let str_err = |e: AdapterError| e.to_string();
    let off = gba_ptr_to_offset(ptr, rom.len()).map_err(str_err)?;
    let ts = rom_slice(rom, off, 20).map_err(str_err)?;
    if ts[0] > 1 {
        return Err(format!("invalid tileset compression flag {}", ts[0]));
    }
    if let Some(base) = base_rom {
        let base_ts = rom_slice(base, off, 20).map_err(str_err)?;
        if ts[0] != base_ts[0] {
            return Err("tileset compression flag diverged from base ROM".into());
        }
    }
    for (rel, name) in [
        (4, "tileset tiles"),
        (8, "tileset palettes"),
        (0x0C, "tileset metatiles"),
    ] {
        let sub_ptr = check_u32_eq(rom, base_rom, off + rel, name)?;
        gba_ptr_to_offset(sub_ptr, rom.len()).map_err(str_err)?;
    }
    Ok(())
}

pub fn map_events_schema(cfg: &MapEventsConfig) -> EntitySchema {
    use FieldType::{Pointer, Text, U16, U32, U8};
    let defs = [
        ("map_id", "Map ID", Text { max_len: 16 }),
        ("bank", "Map Bank", U8),
        ("map_index", "Map Index", U8),
        ("local_id", "Local ID", U8),
        ("graphics_id", "Sprite ID", U8),
        ("x", "X", U16),
        ("y", "Y", U16),
        ("elevation", "Elevation", U8),
        ("movement_type", "Movement Type", U8),
        ("trainer_type", "Trainer Type", U16),
        ("trainer_range", "Sight Range", U16),
        ("flag_id", "Flag ID", U16),
        ("script_ptr", "Script Pointer", Pointer),
        ("script_offset", "Script ROM Offset", U32),
        (
            "linked_trainer_id",
            "Linked Trainer ID",
            Text { max_len: 16 },
        ),
        (
            "linked_trainer_schema",
            "Linked Trainer Schema",
            Text { max_len: 32 },
        ),
    ];
    EntitySchema {
        id: "map_events".into(),
        label: cfg.label.clone(),
        fields: defs.into_iter().map(|(n, l, t)| ro(n, l, t)).collect(),
        operations: Vec::new(),
        creation_template: None,
    }
}

pub fn list_map_events(
    rom: &[u8],
    maps: &MapTableConfig,
    events_cfg: &MapEventsConfig,
    trainer_count: usize,
) -> Result<Vec<EntitySummary>, AdapterError> {
    let mut out = Vec::new();
    for (bank, &count) in maps.bank_sizes.iter().enumerate() {
        for map_idx in 0..count {
            let (_, events) = resolve_object_events(rom, maps, bank, map_idx)?;
            for (ev_idx, rec) in events.as_chunks::<OBJECT_EVENT_SIZE>().0.iter().enumerate() {
                let (_, battle) =
                    resolve_trainer_from_script(rom, u32_at(rec, 0x10)?, events_cfg, trainer_count);
                out.push(EntitySummary {
                    id: EntityId::from(format!("{bank}:{map_idx}:{ev_idx}")),
                    label: event_label(bank, map_idx, rec[0], battle.as_ref()),
                });
            }
        }
    }
    Ok(out)
}

pub(super) fn event_label(
    bank: usize,
    map_idx: usize,
    local_id: u8,
    battle: Option<&FixedBattle>,
) -> String {
    let suffix = battle.map_or_else(String::new, |b| format!(" (trainer {})", b.trainer));
    format!("Map {bank}:{map_idx} NPC #{local_id}{suffix}")
}

pub fn read_map_event(
    rom: &[u8],
    maps: &MapTableConfig,
    events_cfg: &MapEventsConfig,
    trainer_count: usize,
    id: &EntityId,
) -> Result<EntityRecord, AdapterError> {
    let (bank, map_idx, ev_idx) = parse_map_event_id(id, maps)?;
    let (_, events) = resolve_object_events(rom, maps, bank, map_idx)?;
    let rec = events
        .as_chunks::<OBJECT_EVENT_SIZE>()
        .0
        .get(ev_idx)
        .ok_or_else(|| unknown_event(id))?;
    let script_ptr = u32_at(rec, 0x10)?;
    let (script_offset, battle) =
        resolve_trainer_from_script(rom, script_ptr, events_cfg, trainer_count);
    let lid = battle
        .as_ref()
        .map_or_else(String::new, |b| b.trainer.to_string());
    let lsch = if battle.is_some() {
        events_cfg.linked_trainer_schema.clone()
    } else {
        String::new()
    };
    use FieldValue::{Pointer, Text, U16, U32, U8};
    let fields = [
        ("map_id", Text(format!("{bank}:{map_idx}"))),
        ("bank", U8(bank as u8)),
        ("map_index", U8(map_idx as u8)),
        ("local_id", U8(rec[0])),
        ("graphics_id", U8(rec[1])),
        ("x", U16(u16_at(rec, 4)?)),
        ("y", U16(u16_at(rec, 6)?)),
        ("elevation", U8(rec[8])),
        ("movement_type", U8(rec[9])),
        ("trainer_type", U16(u16_at(rec, 0x0C)?)),
        ("trainer_range", U16(u16_at(rec, 0x0E)?)),
        ("flag_id", U16(u16_at(rec, 0x14)?)),
        ("script_ptr", Pointer(script_ptr)),
        ("script_offset", U32(script_offset)),
        ("linked_trainer_id", Text(lid)),
        ("linked_trainer_schema", Text(lsch)),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v))
    .collect();
    Ok(EntityRecord {
        schema_id: "map_events".into(),
        id: id.clone(),
        fields,
    })
}

/// Returns where the map's character records start, and their bytes.
pub(super) fn resolve_object_events<'a>(
    rom: &'a [u8],
    cfg: &MapTableConfig,
    bank: usize,
    map_idx: usize,
) -> Result<(usize, &'a [u8]), AdapterError> {
    let hdr_off = resolve_map_header_offset(rom, cfg, bank, map_idx)?;
    let events_ptr = u32_at(rom_slice(rom, hdr_off, MAP_HEADER_SIZE)?, 4)?;
    if events_ptr == 0 {
        return Ok((0, &[]));
    }
    let ev = rom_slice(
        rom,
        gba_ptr_to_offset(events_ptr, rom.len())?,
        MAP_EVENTS_SIZE,
    )?;
    let (count, obj_ptr) = (ev[0], u32_at(ev, 4)?);
    if count == 0 && obj_ptr == 0 {
        return Ok((0, &[]));
    }
    let start = gba_ptr_to_offset(obj_ptr, rom.len())?;
    let len = usize::from(count).saturating_mul(OBJECT_EVENT_SIZE);
    Ok((start, rom_slice(rom, start, len)?))
}

/// The battle command that links a character to its trainer.
pub(super) struct FixedBattle {
    pub(super) trainer: u16,
    /// Bytes from the start of the script to the command.
    pub(super) script_pos: usize,
}

/// Scripts are editable content, not table structure, so an unreadable one unlinks only its
/// character. Structural pointers still downgrade the whole ROM in `verify_map_groups`.
pub(super) fn resolve_trainer_from_script(
    rom: &[u8],
    script_ptr: u32,
    cfg: &MapEventsConfig,
    trainer_count: usize,
) -> (u32, Option<FixedBattle>) {
    match gba_ptr_to_offset(script_ptr, rom.len()) {
        Ok(start) => (
            start as u32,
            fixed_opponent(rom.get(start..).unwrap_or_default(), cfg, trainer_count),
        ),
        Err(_) => (0, None),
    }
}

fn fixed_opponent(
    script: &[u8],
    cfg: &MapEventsConfig,
    trainer_count: usize,
) -> Option<FixedBattle> {
    let battle_at = script
        .iter()
        .take(cfg.max_script_scan_bytes)
        .position(|op| !matches!(op, 0x00 | 0x01 | 0x5A | 0x6A | 0x6B))?;
    let &[opcode, battle_type, lo, hi] = script.get(battle_at..)?.first_chunk::<4>()?;
    let trainer = u16::from_le_bytes([lo, hi]);
    (opcode == cfg.trainerbattle_opcode
        && cfg.fixed_opponent_battle_types.contains(&battle_type)
        && usize::from(trainer) < trainer_count)
        .then_some(FixedBattle {
            trainer,
            script_pos: battle_at,
        })
}

fn unknown_event(id: &EntityId) -> AdapterError {
    AdapterError::UnknownEntity {
        schema_id: "map_events".into(),
        id: id.clone(),
    }
}

fn parse_map_event_id(
    id: &EntityId,
    cfg: &MapTableConfig,
) -> Result<(usize, usize, usize), AdapterError> {
    let parts: Vec<usize> = id
        .as_str()
        .split(':')
        .map(|s| s.parse().map_err(|_| unknown_event(id)))
        .collect::<Result<_, _>>()?;
    match parts.as_slice() {
        &[b, m, e] if cfg.bank_sizes.get(b).copied().is_some_and(|n| m < n) => Ok((b, m, e)),
        _ => Err(unknown_event(id)),
    }
}

#[cfg(test)]
#[path = "events_unit_test.rs"]
mod unit_tests;

#[cfg(test)]
#[path = "events_test.rs"]
mod tests;
