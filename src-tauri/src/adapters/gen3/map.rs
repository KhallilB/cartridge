use serde::Deserialize;

pub(crate) use crate::adapters::gba_codec::{add_off, codec, rom_slice};
use crate::adapters::gba_codec::{
    decode_bgr555_palette, decompress_lz77, BYTES_PER_4BPP_TILE, BYTES_PER_PALETTE,
};
use crate::adapters::gen3::map_names::MapNames;
use crate::adapters::gen3_engine::gba_ptr_to_offset;
use crate::sdk::*;

const MAX_MAP_DIM: u32 = 512;
const MAX_MAP_TILES: usize = 65_536;
const BYTES_PER_METATILE: usize = 16;
pub(crate) const MAP_HEADER_SIZE: usize = 28;
const MAP_LAYOUT_SIZE: usize = 24;
const TILESET_SIZE: usize = 20;
const MAP_EVENTS_SIZE: usize = 20;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapTableConfig {
    pub label: String,
    /// Name list id.
    pub area_names: Option<String>,
    pub groups_offset: usize,
    pub bank_sizes: Vec<usize>,
    pub primary_metatile_count: usize,
    pub secondary_metatile_count: usize,
    pub primary_palette_count: usize,
    pub total_palettes: usize,
    pub tiles_per_primary: usize,
    pub tiles_per_secondary: usize,
}

impl MapTableConfig {
    /// Every map's bank and index, in order.
    pub(crate) fn places(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let banks = self.bank_sizes.iter().enumerate();
        banks.flat_map(|(bank, &count)| (0..count).map(move |index| (bank, index)))
    }
}

pub fn map_schema(cfg: &MapTableConfig) -> EntitySchema {
    let bytes = FieldType::Bytes { len: 0 };
    EntitySchema {
        id: "maps".into(),
        label: cfg.label.clone(),
        fields: vec![
            ro("bank", "Map Bank", FieldType::U8),
            ro("map_index", "Map Index", FieldType::U8),
            ro("layout_id", "Layout ID", FieldType::U16),
            ro("music", "Music", FieldType::U16),
            ro("region_map_section_id", "Region Section", FieldType::U8),
            ro("width", "Width (Metatiles)", FieldType::U32),
            ro("height", "Height (Metatiles)", FieldType::U32),
            ro("metatile_grid", "Metatile Grid", bytes.clone()),
            ro("primary_tiles", "Primary Tiles (4bpp)", bytes.clone()),
            ro("secondary_tiles", "Secondary Tiles (4bpp)", bytes.clone()),
            ro("primary_metatiles", "Primary Metatiles", bytes.clone()),
            ro("secondary_metatiles", "Secondary Metatiles", bytes.clone()),
            ro("palettes_rgba", "Palettes (RGBA8888)", bytes),
            ro("object_event_count", "NPC Count", FieldType::U8),
            ro("events_ptr", "Events Pointer", FieldType::Pointer),
        ],
        operations: Vec::new(),
        creation_template: None,
        members: None,
    }
}

pub(crate) fn list_maps(
    rom: &[u8],
    cfg: &MapTableConfig,
    names: &MapNames,
) -> Result<Vec<EntitySummary>, AdapterError> {
    let summary = |(bank, index)| {
        let _ = resolve_map_header_offset(rom, cfg, bank, index)?;
        Ok(EntitySummary {
            id: EntityId::from(format!("{bank}:{index}")),
            label: names.map_name(bank, index),
        })
    };
    cfg.places().map(summary).collect()
}

/// A map's size, its squares, and the block that says where its art is.
pub(crate) struct MapLayout<'a> {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) grid: &'a [u8],
    block: &'a [u8],
}

pub(crate) fn read_layout<'a>(rom: &'a [u8], header: &[u8]) -> Result<MapLayout<'a>, AdapterError> {
    let block = rom_slice(
        rom,
        gba_ptr_to_offset(u32_at(header, 0)?, rom.len())?,
        MAP_LAYOUT_SIZE,
    )?;
    let (width, height) = (u32_at(block, 0)?, u32_at(block, 4)?);
    let tile_count = (width as usize).checked_mul(height as usize);
    if width == 0
        || height == 0
        || width > MAX_MAP_DIM
        || height > MAX_MAP_DIM
        || tile_count.is_none_or(|n| n > MAX_MAP_TILES)
    {
        return Err(codec(format!("invalid map dimensions {width}x{height}")));
    }
    let grid_len = tile_count
        .and_then(|n| n.checked_mul(2))
        .ok_or_else(|| codec("grid overflow"))?;
    let grid_at = gba_ptr_to_offset(u32_at(block, 0x0C)?, rom.len())?;
    Ok(MapLayout {
        width,
        height,
        grid: rom_slice(rom, grid_at, grid_len)?,
        block,
    })
}

/// The number of the area a map belongs to.
pub(crate) fn area_id(rom: &[u8], cfg: &MapTableConfig, bank: usize, index: usize) -> Option<u8> {
    map_header(rom, cfg, bank, index).ok()?.get(0x14).copied()
}

pub fn read_map(
    rom: &[u8],
    cfg: &MapTableConfig,
    id: &EntityId,
) -> Result<EntityRecord, AdapterError> {
    let (bank, map_idx) = parse_map_id(id, cfg)?;
    let hdr = map_header(rom, cfg, bank, map_idx)?;
    let events_ptr = u32_at(hdr, 4)?;
    let MapLayout {
        width,
        height,
        grid,
        block,
    } = read_layout(rom, hdr)?;

    let primary = decode_tileset(
        rom,
        u32_at(block, 0x10)?,
        cfg.tiles_per_primary,
        cfg.primary_metatile_count,
        cfg.total_palettes,
    )?;
    let sec_ptr = u32_at(block, 0x14)?;
    let secondary = if sec_ptr != 0 {
        Some(decode_tileset(
            rom,
            sec_ptr,
            cfg.tiles_per_secondary,
            cfg.secondary_metatile_count,
            cfg.total_palettes,
        )?)
    } else {
        None
    };

    if cfg.total_palettes == 0
        || cfg.total_palettes > 16
        || cfg.primary_palette_count > cfg.total_palettes
    {
        return Err(codec("invalid map palette counts"));
    }
    let (Some(split), Some(total_pal)) = (
        cfg.primary_palette_count.checked_mul(BYTES_PER_PALETTE),
        cfg.total_palettes.checked_mul(BYTES_PER_PALETTE),
    ) else {
        return Err(codec("palette size overflow"));
    };
    let mut combined_pal = primary.palettes_raw;
    if let Some(ref sec) = secondary {
        let (Some(dst), Some(src)) = (
            combined_pal.get_mut(split..total_pal),
            sec.palettes_raw.get(split..total_pal),
        ) else {
            return Err(codec("palette slice out of bounds"));
        };
        dst.copy_from_slice(src);
    }
    let palettes_rgba = decode_bgr555_palette(&combined_pal)?;
    let obj_count = if events_ptr != 0 {
        rom_slice(
            rom,
            gba_ptr_to_offset(events_ptr, rom.len())?,
            MAP_EVENTS_SIZE,
        )?[0]
    } else {
        0
    };
    let (sec_tiles, sec_meta) =
        secondary.map_or((Vec::new(), Vec::new()), |s| (s.tiles, s.metatiles));
    use FieldValue::{Bytes, Pointer, U16, U32, U8};
    let fields = [
        ("bank", U8(bank as u8)),
        ("map_index", U8(map_idx as u8)),
        ("layout_id", U16(u16_at(hdr, 0x12)?)),
        ("music", U16(u16_at(hdr, 0x10)?)),
        ("region_map_section_id", U8(hdr[0x14])),
        ("width", U32(width)),
        ("height", U32(height)),
        ("metatile_grid", Bytes(grid.to_vec())),
        ("primary_tiles", Bytes(primary.tiles)),
        ("secondary_tiles", Bytes(sec_tiles)),
        ("primary_metatiles", Bytes(primary.metatiles)),
        ("secondary_metatiles", Bytes(sec_meta)),
        ("palettes_rgba", Bytes(palettes_rgba)),
        ("object_event_count", U8(obj_count)),
        ("events_ptr", Pointer(events_ptr)),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v))
    .collect();
    Ok(EntityRecord {
        schema_id: "maps".into(),
        id: id.clone(),
        fields,
    })
}

struct DecodedTileset {
    tiles: Vec<u8>,
    metatiles: Vec<u8>,
    palettes_raw: Vec<u8>,
}

fn decode_tileset(
    rom: &[u8],
    ptr: u32,
    tile_count: usize,
    meta_count: usize,
    total_palettes: usize,
) -> Result<DecodedTileset, AdapterError> {
    let ts = rom_slice(rom, gba_ptr_to_offset(ptr, rom.len())?, TILESET_SIZE)?;
    let tiles_off = gba_ptr_to_offset(u32_at(ts, 4)?, rom.len())?;
    let expected_tiles = tile_count
        .checked_mul(BYTES_PER_4BPP_TILE)
        .ok_or_else(|| codec("tileset size overflow"))?;
    let tiles = match ts[0] {
        0 => rom_slice(rom, tiles_off, expected_tiles)?.to_vec(),
        1 => {
            let mut raw = decompress_lz77(rom, tiles_off)?;
            if raw.len() > expected_tiles {
                return Err(codec("decompressed tileset exceeds configured size"));
            }
            raw.resize(expected_tiles, 0);
            raw
        }
        flag => return Err(codec(format!("invalid tileset compression flag {flag}"))),
    };
    let pal_off = gba_ptr_to_offset(u32_at(ts, 8)?, rom.len())?;
    let palettes_raw = rom_slice(
        rom,
        pal_off,
        total_palettes.saturating_mul(BYTES_PER_PALETTE),
    )?
    .to_vec();
    let meta_off = gba_ptr_to_offset(u32_at(ts, 0x0C)?, rom.len())?;
    let metatiles =
        rom_slice(rom, meta_off, meta_count.saturating_mul(BYTES_PER_METATILE))?.to_vec();
    Ok(DecodedTileset {
        tiles,
        metatiles,
        palettes_raw,
    })
}

pub(crate) fn map_header<'a>(
    rom: &'a [u8],
    cfg: &MapTableConfig,
    bank: usize,
    map_idx: usize,
) -> Result<&'a [u8], AdapterError> {
    let start = resolve_map_header_offset(rom, cfg, bank, map_idx)?;
    rom_slice(rom, start, MAP_HEADER_SIZE)
}

pub(crate) fn resolve_map_header_offset(
    rom: &[u8],
    cfg: &MapTableConfig,
    bank: usize,
    map_idx: usize,
) -> Result<usize, AdapterError> {
    let bank_off = gba_ptr_to_offset(
        read_u32(rom, add_off(cfg.groups_offset, bank.saturating_mul(4))?)?,
        rom.len(),
    )?;
    gba_ptr_to_offset(
        read_u32(rom, add_off(bank_off, map_idx.saturating_mul(4))?)?,
        rom.len(),
    )
}

pub(crate) fn parse_map_id(
    id: &EntityId,
    cfg: &MapTableConfig,
) -> Result<(usize, usize), AdapterError> {
    let unknown = || AdapterError::UnknownEntity {
        schema_id: "maps".into(),
        id: id.clone(),
    };
    let (b_str, m_str) = id.as_str().split_once(':').ok_or_else(unknown)?;
    let bank: usize = b_str.parse().map_err(|_| unknown())?;
    let map_idx: usize = m_str.parse().map_err(|_| unknown())?;
    if cfg
        .bank_sizes
        .get(bank)
        .copied()
        .is_none_or(|n| map_idx >= n)
    {
        return Err(unknown());
    }
    Ok((bank, map_idx))
}

pub(crate) fn ro(name: &str, label: &str, field_type: FieldType) -> FieldDescriptor {
    FieldDescriptor {
        name: name.into(),
        label: label.into(),
        field_type,
        constraints: FieldConstraints {
            min: None,
            max: None,
            readonly: true,
        },
        display: FieldDisplay::default(),
    }
}

pub(crate) fn read_u32(rom: &[u8], offset: usize) -> Result<u32, AdapterError> {
    u32_at(rom_slice(rom, offset, 4)?, 0)
}

pub(crate) fn u32_at(slice: &[u8], off: usize) -> Result<u32, AdapterError> {
    slice
        .get(off..off.saturating_add(4))
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
        .map(u32::from_le_bytes)
        .ok_or_else(|| codec("truncated u32 field"))
}

pub(crate) fn u16_at(slice: &[u8], off: usize) -> Result<u16, AdapterError> {
    slice
        .get(off..off.saturating_add(2))
        .and_then(|s| <[u8; 2]>::try_from(s).ok())
        .map(u16::from_le_bytes)
        .ok_or_else(|| codec("truncated u16 field"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::gen3_engine::GBA_ROM_BASE_ADDR;

    fn write_ptr(rom: &mut [u8], off: usize, target_off: usize) {
        let ptr = GBA_ROM_BASE_ADDR + target_off as u32;
        rom[off..off + 4].copy_from_slice(&ptr.to_le_bytes());
    }

    pub(super) fn unnamed(rom: &[u8], cfg: &MapTableConfig) -> MapNames {
        MapNames::open(rom, cfg, &Default::default(), None)
    }

    pub(super) fn synthetic_map_rom() -> (Vec<u8>, MapTableConfig) {
        let mut rom = vec![0u8; 0x2000];
        write_ptr(&mut rom, 0x0600, 0x0610);
        write_ptr(&mut rom, 0x0610, 0x0620);
        write_ptr(&mut rom, 0x0620, 0x0640);
        write_ptr(&mut rom, 0x0624, 0x0660);
        rom[0x0630..0x0632].copy_from_slice(&0x015Eu16.to_le_bytes());
        rom[0x0632..0x0634].copy_from_slice(&1u16.to_le_bytes());
        rom[0x0634] = 3;

        rom[0x0640..0x0644].copy_from_slice(&2u32.to_le_bytes());
        rom[0x0644..0x0648].copy_from_slice(&2u32.to_le_bytes());
        write_ptr(&mut rom, 0x0648, 0x0680);
        write_ptr(&mut rom, 0x064C, 0x0690);
        write_ptr(&mut rom, 0x0650, 0x06A0);
        write_ptr(&mut rom, 0x0654, 0x06C0);
        for (i, val) in [0x0001u16, 0x0402, 0x0803, 0x0C04].iter().enumerate() {
            rom[0x0690 + i * 2..0x0692 + i * 2].copy_from_slice(&val.to_le_bytes());
        }

        // Primary Tileset (LZ77 compressed 32-byte tile of 0x5A).
        rom[0x06A0] = 1;
        write_ptr(&mut rom, 0x06A4, 0x0700);
        write_ptr(&mut rom, 0x06A8, 0x0800);
        write_ptr(&mut rom, 0x06AC, 0x0900);
        let lz_tile = [0x10u8, 32, 0, 0, 0x60, 0x5A, 0xF0, 0x00, 0xA0, 0x00];
        rom[0x0700..0x0700 + lz_tile.len()].copy_from_slice(&lz_tile);
        rom[0x0802..0x0804].copy_from_slice(&0x03E0u16.to_le_bytes());
        rom[0x0900..0x0902].copy_from_slice(&0x1234u16.to_le_bytes());

        // Secondary Tileset (uncompressed 32-byte tile of 0xA5).
        rom[0x06C0] = 0;
        rom[0x06C1] = 1;
        write_ptr(&mut rom, 0x06C4, 0x0A00);
        write_ptr(&mut rom, 0x06C8, 0x0B00);
        write_ptr(&mut rom, 0x06CC, 0x0C00);
        rom[0x0A00..0x0A20].fill(0xA5);
        rom[0x0B22..0x0B24].copy_from_slice(&0x7C00u16.to_le_bytes());
        rom[0x0C00..0x0C02].copy_from_slice(&0x5678u16.to_le_bytes());
        rom[0x0660] = 2;

        let cfg = MapTableConfig {
            label: "Maps".into(),
            area_names: None,
            groups_offset: 0x0600,
            bank_sizes: vec![1],
            primary_metatile_count: 1,
            secondary_metatile_count: 1,
            primary_palette_count: 1,
            total_palettes: 2,
            tiles_per_primary: 1,
            tiles_per_secondary: 1,
        };
        (rom, cfg)
    }

    #[test]
    fn decodes_map_layout_tilesets_metatiles_and_palettes_and_fails_closed() {
        let (mut rom, cfg) = synthetic_map_rom();
        assert_eq!(map_schema(&cfg).id, "maps");

        let list = list_maps(&rom, &cfg, &unnamed(&rom, &cfg)).expect("list maps");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, EntityId::from("0:0"));

        let rec = read_map(&rom, &cfg, &EntityId::from("0:0")).expect("read map");
        assert_eq!(rec.fields.get("width"), Some(&FieldValue::U32(2)));
        assert_eq!(rec.fields.get("height"), Some(&FieldValue::U32(2)));
        assert_eq!(rec.fields.get("music"), Some(&FieldValue::U16(0x015E)));
        assert_eq!(
            rec.fields.get("primary_tiles"),
            Some(&FieldValue::Bytes(vec![0x5Au8; 32]))
        );
        assert_eq!(
            rec.fields.get("secondary_tiles"),
            Some(&FieldValue::Bytes(vec![0xA5u8; 32]))
        );
        let Some(FieldValue::Bytes(pals)) = rec.fields.get("palettes_rgba") else {
            panic!("missing palettes_rgba");
        };
        assert_eq!(&pals[4..8], &[0, 255, 0, 255]);
        assert_eq!(&pals[68..72], &[0, 0, 255, 255]);

        assert!(matches!(
            read_map(&rom, &cfg, &EntityId::from("9:0")),
            Err(AdapterError::UnknownEntity { .. })
        ));
        let mut bad_pal = cfg.clone();
        bad_pal.primary_palette_count = bad_pal.total_palettes + 1;
        assert!(matches!(
            read_map(&rom, &bad_pal, &EntityId::from("0:0")),
            Err(AdapterError::CodecError(_))
        ));
        rom[0x0650..0x0654].copy_from_slice(&(GBA_ROM_BASE_ADDR + 0x9000).to_le_bytes());
        assert!(matches!(
            read_map(&rom, &cfg, &EntityId::from("0:0")),
            Err(AdapterError::OutOfBounds { .. })
        ));
    }
}

#[cfg(test)]
#[path = "map_test.rs"]
mod padding_tests;
