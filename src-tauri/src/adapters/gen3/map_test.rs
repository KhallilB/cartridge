use super::tests::{synthetic_map_rom, unnamed};
use super::*;
use crate::adapters::gen3_engine::{Gen3Adapter, GBA_ROM_BASE_ADDR};

#[test]
fn pads_short_compressed_tileset_and_rejects_oversized_tileset() {
    let (mut rom, mut cfg) = synthetic_map_rom();
    cfg.tiles_per_primary = 2;
    let rec = read_map(&rom, &cfg, &EntityId::from("0:0")).expect("read padded map");
    let mut expected = vec![0x5Au8; 32];
    expected.resize(64, 0);
    assert_eq!(
        rec.fields.get("primary_tiles"),
        Some(&FieldValue::Bytes(expected))
    );

    cfg.tiles_per_primary = 1;
    let oversized = [0x10u8, 36, 0, 0, 0x60, 0x5A, 0xF0, 0x00, 0xE0, 0x00];
    rom[0x0700..0x0700 + oversized.len()].copy_from_slice(&oversized);
    assert!(matches!(
        read_map(&rom, &cfg, &EntityId::from("0:0")),
        Err(AdapterError::CodecError(_))
    ));
}

/// Clean-room ROM where every map slot of the shipped config points at one 1x1 map.
/// Primary palettes are red and secondary palettes are blue.
fn rom_for_shipped_config(cfg: &MapTableConfig) -> Vec<u8> {
    const SLOTS: usize = 0x100;
    const HEADER: usize = 0x500;
    const LAYOUT: usize = 0x520;
    const PRIMARY: usize = 0x540;
    const SECONDARY: usize = 0x560;
    const PRIMARY_PALETTES: usize = 0x600;
    const SECONDARY_PALETTES: usize = 0x800;
    const ZEROES: usize = 0x1000;

    fn put(rom: &mut [u8], off: usize, value: u32) {
        rom[off..off + 4].copy_from_slice(&value.to_le_bytes());
    }
    let ptr = |off: usize| GBA_ROM_BASE_ADDR + off as u32;

    let mut rom = vec![0u8; cfg.groups_offset + cfg.bank_sizes.len() * 4];
    for bank in 0..cfg.bank_sizes.len() {
        put(&mut rom, cfg.groups_offset + bank * 4, ptr(SLOTS));
    }
    for slot in 0..256 {
        put(&mut rom, SLOTS + slot * 4, ptr(HEADER));
    }
    put(&mut rom, HEADER, ptr(LAYOUT));
    put(&mut rom, LAYOUT, 1);
    put(&mut rom, LAYOUT + 4, 1);
    put(&mut rom, LAYOUT + 0x0C, ptr(ZEROES));
    put(&mut rom, LAYOUT + 0x10, ptr(PRIMARY));
    put(&mut rom, LAYOUT + 0x14, ptr(SECONDARY));
    for (tileset, palettes, color) in [
        (PRIMARY, PRIMARY_PALETTES, 0x001Fu16),
        (SECONDARY, SECONDARY_PALETTES, 0x7C00),
    ] {
        put(&mut rom, tileset + 4, ptr(ZEROES));
        put(&mut rom, tileset + 8, ptr(palettes));
        put(&mut rom, tileset + 0x0C, ptr(ZEROES));
        rom[palettes..palettes + 0x200]
            .as_chunks_mut::<2>()
            .0
            .fill(color.to_le_bytes());
    }
    rom
}

#[test]
fn shipped_emerald_config_lists_map_19_1_and_takes_palette_6_from_the_secondary_tileset() {
    let adapter = Gen3Adapter::builtin_emerald().expect("load builtin emerald");
    let cfg = adapter.profile().tables.maps.as_ref().expect("maps table");
    let rom = rom_for_shipped_config(cfg);
    let id = EntityId::from("19:1");

    let maps = list_maps(&rom, cfg, &unnamed(&rom, cfg)).expect("list maps");
    assert!(maps.iter().any(|m| m.id == id), "map 19:1 is not listed");

    let map = read_map(&rom, cfg, &EntityId::from("0:0")).expect("read map");
    let Some(FieldValue::Bytes(palettes)) = map.fields.get("palettes_rgba") else {
        panic!("missing palettes_rgba");
    };
    let first_color = |slot: usize| &palettes[slot * 64 + 4..slot * 64 + 8];
    assert_eq!(first_color(5), [255, 0, 0, 255], "slot 5 is primary");
    assert_eq!(first_color(6), [0, 0, 255, 255], "slot 6 is secondary");
}
