use super::tests::synthetic_map_rom;
use super::*;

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
