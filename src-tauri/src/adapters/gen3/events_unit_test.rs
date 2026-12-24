use super::*;
use crate::adapters::gen3_engine::GBA_ROM_BASE_ADDR;

fn write_ptr(rom: &mut [u8], off: usize, target_off: usize) {
    let ptr = GBA_ROM_BASE_ADDR + target_off as u32;
    rom[off..off + 4].copy_from_slice(&ptr.to_le_bytes());
}

fn synthetic_events_rom() -> (Vec<u8>, MapTableConfig, MapEventsConfig) {
    let mut rom = vec![0u8; 0x2000];
    // Bank 0 at 0x0610 -> map 0:0 header at 0x0620, map 0:1 header at 0x0640 (null events).
    write_ptr(&mut rom, 0x0600, 0x0610);
    write_ptr(&mut rom, 0x0610, 0x0620);
    write_ptr(&mut rom, 0x0614, 0x0640);
    write_ptr(&mut rom, 0x0620, 0x0680); // shared valid layout at 0x0680
    write_ptr(&mut rom, 0x0640, 0x0680);
    write_ptr(&mut rom, 0x0624, 0x0660); // map 0:0 events_ptr = 0x0660; map 0:1 events_ptr = 0.
                                         // Layout at 0x0680: 1x1 grid at 0x06A0, primary tileset at 0x06B0.
    rom[0x0680..0x0684].copy_from_slice(&1u32.to_le_bytes());
    rom[0x0684..0x0688].copy_from_slice(&1u32.to_le_bytes());
    write_ptr(&mut rom, 0x068C, 0x06A0);
    write_ptr(&mut rom, 0x0690, 0x06B0);
    write_ptr(&mut rom, 0x06B4, 0x06D0);
    write_ptr(&mut rom, 0x06B8, 0x06D0);
    write_ptr(&mut rom, 0x06BC, 0x06D0);

    // MapEvents at 0x0660: 4 object events at 0x0700.
    rom[0x0660] = 4;
    write_ptr(&mut rom, 0x0664, 0x0700);

    // NPC 0: prelude + trainerbattle (trainer 2, valid).
    rom[0x0700] = 1;
    rom[0x0704..0x0706].copy_from_slice(&8u16.to_le_bytes());
    rom[0x0706..0x0708].copy_from_slice(&9u16.to_le_bytes());
    write_ptr(&mut rom, 0x0710, 0x0800);
    rom[0x0800..0x0806].copy_from_slice(&[0x6A, 0x5A, 0x5C, 0x00, 0x02, 0x00]);

    // NPC 1: null script pointer (0).
    rom[0x0718] = 2;

    // NPC 2: unrelated multi-byte opcode (0x0F loadpointer) whose arg byte is 0x5C -> must NOT link.
    rom[0x0730] = 3;
    write_ptr(&mut rom, 0x0740, 0x0820);
    rom[0x0820..0x0825].copy_from_slice(&[0x0F, 0x5C, 0x00, 0x01, 0x00]);

    // NPC 3: trainerbattle with out-of-range trainer ID 99 (trainer_count = 3) -> unlinked.
    rom[0x0748] = 4;
    write_ptr(&mut rom, 0x0758, 0x0840);
    rom[0x0840..0x0844].copy_from_slice(&[0x5C, 0x00, 99, 0x00]);

    let maps = MapTableConfig {
        label: "Maps".into(),
        area_names: None,
        groups_offset: 0x0600,
        bank_sizes: vec![2],
        primary_metatile_count: 1,
        secondary_metatile_count: 1,
        primary_palette_count: 1,
        total_palettes: 2,
        tiles_per_primary: 1,
        tiles_per_secondary: 1,
    };
    let events = MapEventsConfig {
        label: "Map Events".into(),
        trainerbattle_opcode: 0x5C,
        linked_trainer_schema: "trainers".into(),
        fixed_opponent_battle_types: vec![0],
        max_script_scan_bytes: 64,
        sight_types: Vec::new(),
        sight_all_ways_types: Vec::new(),
        max_sight: 0,
        runtime_sprites_from: None,
        sprite_picture: None,
        sprite_names: None,
        directions: Vec::new(),
    };
    (rom, maps, events)
}

#[test]
fn parses_npc_links_null_ptrs_multibyte_opcodes_and_out_of_range_trainers() {
    let (rom, maps, events) = synthetic_events_rom();
    let tables = BTreeSet::from(["trainers"]);
    validate_map_configs(Some(&maps), Some(&events), rom.len(), &tables).expect("valid config");
    let mut no_types = events.clone();
    no_types.fixed_opponent_battle_types.clear();
    assert!(validate_map_configs(Some(&maps), Some(&no_types), rom.len(), &tables).is_err());
    assert_eq!(map_events_schema(&events).id, "map_events");

    let names = MapNames::open(&rom, &maps, &Default::default(), None);
    let list = list_map_events(&rom, &maps, &events, 3, &names).expect("list events");
    assert_eq!(list.len(), 4);

    let npc0 = read_map_event(&rom, &maps, &events, 3, &EntityId::from("0:0:0")).expect("npc0");
    assert_eq!(
        npc0.fields.get("script_offset"),
        Some(&FieldValue::U32(0x0800))
    );
    assert_eq!(
        npc0.fields.get("linked_trainer_id"),
        Some(&FieldValue::Text("2".into()))
    );

    let npc1 = read_map_event(&rom, &maps, &events, 3, &EntityId::from("0:0:1")).expect("npc1");
    assert_eq!(npc1.fields.get("script_offset"), Some(&FieldValue::U32(0)));
    assert_eq!(
        npc1.fields.get("linked_trainer_id"),
        Some(&FieldValue::Text(String::new()))
    );

    let npc2 = read_map_event(&rom, &maps, &events, 3, &EntityId::from("0:0:2")).expect("npc2");
    assert_eq!(
        npc2.fields.get("linked_trainer_id"),
        Some(&FieldValue::Text(String::new()))
    );

    let npc3 = read_map_event(&rom, &maps, &events, 3, &EntityId::from("0:0:3")).expect("npc3");
    assert_eq!(
        npc3.fields.get("linked_trainer_id"),
        Some(&FieldValue::Text(String::new()))
    );
}

#[test]
fn unlinks_unreadable_scripts_and_rejects_divergent_bank_pointers() {
    let (mut rom, maps, events) = synthetic_events_rom();
    let base = rom.clone();
    verify_map_groups(&rom, Some(&base), &maps).expect("matching base");

    // Divergent bank pointer on descendant ROM fails closed.
    let mut repointed = rom.clone();
    write_ptr(&mut repointed, 0x0600, 0x0620);
    assert!(verify_map_groups(&repointed, Some(&base), &maps).is_err());

    // A script pointer outside the ROM, or a battle cut off by its end, unlinks only that NPC.
    let tail = rom.len() - 2;
    rom[tail] = 0x5C;
    for (ptr, offset) in [
        (0x0200_0000u32, 0u32),
        (GBA_ROM_BASE_ADDR + tail as u32, tail as u32),
    ] {
        rom[0x0710..0x0714].copy_from_slice(&ptr.to_le_bytes());
        let npc = read_map_event(&rom, &maps, &events, 3, &EntityId::from("0:0:0")).expect("npc0");
        assert_eq!(
            npc.fields.get("linked_trainer_id"),
            Some(&FieldValue::Text(String::new()))
        );
        assert_eq!(
            npc.fields.get("script_offset"),
            Some(&FieldValue::U32(offset))
        );
        let names = MapNames::open(&rom, &maps, &Default::default(), None);
        let list = list_map_events(&rom, &maps, &events, 3, &names).expect("list events");
        assert_eq!(list.len(), 4);
    }
}
