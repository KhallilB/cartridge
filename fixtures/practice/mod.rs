use crate::adapters::gba_platform::{FreeSpaceRange, GbaPlatformAdapter};
use crate::adapters::gen3::map::MapTableConfig;
use crate::adapters::gen3::names::{NameListConfig, NameTable};
use crate::adapters::gen3::pictures::{ObjectSprites, PictureSetConfig};
use crate::adapters::gen3_engine::{
    encode_gen3_text, Gen3Adapter, Gen3Profile, SignatureCheck, EMERALD_EN_1_0_TOML,
    GBA_ROM_BASE_ADDR,
};
use crate::homebrew_fixture::compute_header_checksum;
use crate::sdk::PlatformAdapter;

/// Left blank, so pictures are off until a test draws them.
pub(crate) const PICTURE_TABLES_AT: usize = 0x0D00;
pub(crate) const CLASS_NAMES_AT: usize = 0x0A00;
pub(crate) const SPECIES_NAMES_AT: usize = 0x0C00;

/// The shipped name tables sit past the end of a small test ROM.
pub(crate) fn place_name_tables(profile: &mut Gen3Profile, classes: usize, species: usize) {
    for (list, offset) in [("trainer_classes", classes), ("species", species)] {
        let names = profile.name_lists.get_mut(list).expect("name list");
        let table = names.table.as_mut().expect("name table");
        table.offset = offset;
        table.count = 3;
    }
    profile.name_lists.remove("map_areas");
    profile.name_lists.remove("moves");
    profile.name_lists.remove("abilities");
    profile.name_lists.remove("natures");
    profile.name_lists.remove("items");
    profile.name_lists.remove("types");
    profile.name_lists.remove("item_pockets");
    profile.name_lists.remove("frontier_items");
    profile.name_lists.remove("growth_rates");
    for extra in ["facility_sets", "species", "moves", "items", "learnsets"] {
        profile.tables.records.remove(extra);
    }
    let kept_tables: std::collections::BTreeSet<String> =
        profile.tables.records.keys().cloned().collect();
    if let Some(trainers) = profile.tables.records.get_mut("trainers") {
        trainers.derived = None;
        for f in &mut trainers.fields {
            if f.names
                .as_ref()
                .is_some_and(|list| !profile.name_lists.contains_key(list))
            {
                f.names = None;
            }
            if f.link_schema
                .as_ref()
                .is_some_and(|target| !kept_tables.contains(target))
            {
                f.link_schema = None;
            }
        }
        if let Some(members) = &mut trainers.members {
            for mf in &mut members.fields {
                if mf
                    .names
                    .as_ref()
                    .is_some_and(|list| !profile.name_lists.contains_key(list))
                {
                    mf.names = None;
                }
                if mf
                    .link_schema
                    .as_ref()
                    .is_some_and(|target| !kept_tables.contains(target))
                {
                    mf.link_schema = None;
                }
            }
        }
    }
}

/// Both sets' tables, one after another, with three 8 by 8 pictures each.
pub(crate) fn place_picture_tables(profile: &mut Gen3Profile, start: usize) {
    for (i, set) in ["trainers", "species"].into_iter().enumerate() {
        let set = profile.picture_sets.get_mut(set).expect("picture set");
        let PictureSetConfig::CompressedTiles(tiles) = set else {
            panic!("expected compressed tiles");
        };
        tiles.pictures = start + i * 48;
        tiles.palettes = tiles.pictures + 24;
        tiles.count = 3;
        (tiles.width, tiles.height) = (8, 8);
    }
    // The shipped sprite tables sit past the end of a small test ROM.
    profile.picture_sets.remove("map_people");
    if let Some(people) = &mut profile.tables.map_events {
        people.sprite_picture = None;
    }
}

fn write_names(rom: &mut [u8], at: usize, stride: usize, names: [&str; 3]) {
    for (i, name) in names.into_iter().enumerate() {
        let start = at + i * stride;
        let bytes = encode_gen3_text(name, stride).expect("encode");
        rom[start..start + stride].copy_from_slice(&bytes);
    }
}

/// Made-up trainer game that uses the Emerald layout but holds no retail data.
pub fn build_practice_game() -> (Vec<u8>, Gen3Adapter) {
    let mut rom = vec![0u8; 0x1000];
    rom[0xA0..0xB3].copy_from_slice(b"POKEMON EMERBPEE01\x96");
    rom[0xBD] = compute_header_checksum(&rom);

    // Trainer 0: empty sentinel (TRAINER_NONE: party_size=0, party_ptr=0).
    // Trainer 1: "MAY", default moves (party_flags=0, stride=8), party_size=2 at 0x0800.
    let t1 = 0x0400 + 40;
    rom[t1] = 0x00;
    rom[t1 + 1] = 1;
    rom[t1 + 4..t1 + 8].copy_from_slice(&[0xC7, 0xBB, 0xD3, 0xFF]); // "MAY"
    rom[t1 + 32] = 2;
    rom[t1 + 36..t1 + 40].copy_from_slice(&(GBA_ROM_BASE_ADDR + 0x0800).to_le_bytes());

    rom[0x0800 + 2] = 15;
    rom[0x0800 + 4..0x0800 + 6].copy_from_slice(&277u16.to_le_bytes());
    rom[0x0808 + 2] = 17;
    rom[0x0808 + 4..0x0808 + 6].copy_from_slice(&280u16.to_le_bytes());

    // Trainer 2: "STEVEN", custom moves + item (party_flags=3, stride=16), party_size=1 at 0x0900.
    let t2 = 0x0400 + 80;
    rom[t2] = 0x03;
    rom[t2 + 1] = 2;
    rom[t2 + 4..t2 + 11].copy_from_slice(&[0xCD, 0xCE, 0xBF, 0xD0, 0xBF, 0xC8, 0xFF]); // "STEVEN"
    rom[t2 + 32] = 1;
    rom[t2 + 36..t2 + 40].copy_from_slice(&(GBA_ROM_BASE_ADDR + 0x0900).to_le_bytes());
    rom[0x0900 + 2] = 77;
    rom[0x0900 + 4..0x0900 + 6].copy_from_slice(&376u16.to_le_bytes());

    write_names(&mut rom, CLASS_NAMES_AT, 13, ["SCOUT", "GUARD", "MEDIC"]);
    let species = ["MOSSLING", "EMBERFOX", "TIDECRAB"];
    write_names(&mut rom, SPECIES_NAMES_AT, 11, species);

    let header = GbaPlatformAdapter::new().probe_header(&rom).expect("probe");
    let mut profile: Gen3Profile = toml::from_str(EMERALD_EN_1_0_TOML).expect("parse emerald toml");
    profile.id = "synthetic-emerald".into();
    profile.base_sha256 = header.sha256;
    profile.signatures.rom_size = rom.len();
    profile.free_space.clear();
    profile.signatures.checks[2] = SignatureCheck {
        name: "trainer_table_sentinel".into(),
        offset: 0x0400,
        expected_hex: "00000000".into(),
    };
    let trainers = profile
        .tables
        .records
        .get_mut("trainers")
        .expect("trainers table");
    trainers.offset = 0x0400;
    trainers.count = 3;
    place_name_tables(&mut profile, CLASS_NAMES_AT, SPECIES_NAMES_AT);
    place_picture_tables(&mut profile, PICTURE_TABLES_AT);
    profile.tables.maps = None;
    profile.tables.map_events = None;

    let adapter = Gen3Adapter::from_profile(profile).expect("build adapter");
    (rom, adapter)
}

fn write_ptr(rom: &mut [u8], off: usize, target_off: usize) {
    let ptr = GBA_ROM_BASE_ADDR + target_off as u32;
    rom[off..off + 4].copy_from_slice(&ptr.to_le_bytes());
}

/// Extends `build_practice_game` with original character names and a clean-room 6 by 4 map (`0:0`, "Courtyard").
pub fn build_practice_game_with_map() -> (Vec<u8>, Gen3Adapter) {
    let (mut rom, base_adapter) = build_practice_game();
    let mut profile = base_adapter.profile().clone();
    let emerald: Gen3Profile = toml::from_str(EMERALD_EN_1_0_TOML).expect("parse emerald toml");
    rom.resize(0x2000, 0);

    // Replace trainer names and species slots with clean-room originals.
    for (slot, name) in [(0x0400 + 40, "BRAM"), (0x0400 + 80, "TESSA")] {
        let encoded = encode_gen3_text(name, 12).expect("encode trainer");
        rom[slot + 4..slot + 16].copy_from_slice(&encoded);
    }
    rom[0x0800 + 4..0x0800 + 6].copy_from_slice(&0u16.to_le_bytes());
    rom[0x0808 + 4..0x0808 + 6].copy_from_slice(&1u16.to_le_bytes());
    rom[0x0900 + 4..0x0900 + 6].copy_from_slice(&2u16.to_le_bytes());

    // Map bank 0, map 0:0 header, 6x4 layout, and events header.
    write_ptr(&mut rom, 0x1000, 0x1010);
    write_ptr(&mut rom, 0x1010, 0x1020);
    write_ptr(&mut rom, 0x1020, 0x1040);
    write_ptr(&mut rom, 0x1024, 0x1060);
    rom[0x1034] = 0;

    rom[0x1040..0x1044].copy_from_slice(&6u32.to_le_bytes());
    rom[0x1044..0x1048].copy_from_slice(&4u32.to_le_bytes());
    write_ptr(&mut rom, 0x1048, 0x1080);
    write_ptr(&mut rom, 0x104C, 0x1090);
    write_ptr(&mut rom, 0x1050, 0x1100);
    write_ptr(&mut rom, 0x1054, 0x1120);
    for idx in 0..(6 * 4) {
        let cell: u16 = if idx == 3 * 6 + 5 { 0x0C01 } else { 0x0001 };
        rom[0x1090 + idx * 2..0x1092 + idx * 2].copy_from_slice(&cell.to_le_bytes());
    }

    // Minimal valid primary and secondary tilesets.
    rom[0x1100] = 1;
    write_ptr(&mut rom, 0x1104, 0x1140);
    write_ptr(&mut rom, 0x1108, 0x1160);
    write_ptr(&mut rom, 0x110C, 0x1180);
    let lz_tile = [0x10u8, 32, 0, 0, 0x60, 0x5A, 0xF0, 0x00, 0xA0, 0x00];
    rom[0x1140..0x1140 + lz_tile.len()].copy_from_slice(&lz_tile);
    rom[0x1162..0x1164].copy_from_slice(&0x03E0u16.to_le_bytes());
    rom[0x1180..0x1182].copy_from_slice(&0x1234u16.to_le_bytes());

    rom[0x1120] = 0;
    rom[0x1121] = 1;
    write_ptr(&mut rom, 0x1124, 0x11A0);
    write_ptr(&mut rom, 0x1128, 0x11C0);
    write_ptr(&mut rom, 0x112C, 0x11E0);
    rom[0x11A0..0x11C0].fill(0xA5);
    rom[0x11C2..0x11C4].copy_from_slice(&0x7C00u16.to_le_bytes());
    rom[0x11E0..0x11E2].copy_from_slice(&0x5678u16.to_le_bytes());

    // Two map people (linked to trainers 1 and 2) and one doorway at (0, 3).
    rom[0x1060] = 2;
    rom[0x1061] = 1;
    write_ptr(&mut rom, 0x1064, 0x1200);
    write_ptr(&mut rom, 0x1068, 0x1240);

    for (slot, local_id, sprite, x, y, trainer_id, script_at) in [
        (0x1200usize, 1u8, 1u8, 1u16, 1u16, 1u8, 0x1280usize),
        (0x1218usize, 2u8, 2u8, 4u16, 1u16, 2u8, 0x1290usize),
    ] {
        rom[slot] = local_id;
        rom[slot + 1] = sprite;
        rom[slot + 4..slot + 6].copy_from_slice(&x.to_le_bytes());
        rom[slot + 6..slot + 8].copy_from_slice(&y.to_le_bytes());
        rom[slot + 9] = 8;
        rom[slot + 0x0C..slot + 0x0E].copy_from_slice(&1u16.to_le_bytes());
        rom[slot + 0x0E..slot + 0x10].copy_from_slice(&2u16.to_le_bytes());
        write_ptr(&mut rom, slot + 0x10, script_at);
        rom[script_at..script_at + 6].copy_from_slice(&[0x6A, 0x5A, 0x5C, 0x00, trainer_id, 0x00]);
    }
    rom[0x1240..0x1248].copy_from_slice(&[0, 0, 3, 0, 0, 0, 0, 0]);

    write_ptr(&mut rom, 0x1304, 0x1310);
    let area = encode_gen3_text("COURTYARD", 10).expect("encode area");
    rom[0x1310..0x1310 + area.len()].copy_from_slice(&area);

    profile.id = "synthetic-emerald-practice".into();
    profile.signatures.rom_size = rom.len();
    profile.free_space.clear();
    profile.name_lists.insert(
        "areas".into(),
        NameListConfig {
            table: Some(NameTable {
                offset: 0x1300,
                stride: 8,
                count: 1,
                pointer_at: Some(4),
                text_len: None,
            }),
            lookup: None,
            labels: None,
            title_case: true,
            zero_name: None,
            detail: None,
        },
    );
    profile.tables.maps = Some(MapTableConfig {
        label: "Maps".into(),
        area_names: Some("areas".into()),
        groups_offset: 0x1000,
        bank_sizes: vec![1],
        primary_metatile_count: 1,
        secondary_metatile_count: 1,
        primary_palette_count: 1,
        total_palettes: 2,
        tiles_per_primary: 1,
        tiles_per_secondary: 1,
    });
    let mut events = emerald.tables.map_events.expect("emerald map_events");
    events.sprite_picture = None;
    events.sprite_names = None;
    profile.tables.map_events = Some(events);

    let header = GbaPlatformAdapter::new().probe_header(&rom).expect("probe");
    profile.base_sha256 = header.sha256;
    let adapter = Gen3Adapter::from_profile(profile).expect("build map adapter");
    (rom, adapter)
}

/// Empty space of the authoring practice game.
pub const PRACTICE_FREE_SPACE: std::ops::Range<usize> = 0x4000..0x8000;

/// `build_practice_game_with_map` with room to add things: free space, three sprites, and more maps.
///
/// `0:1` has a person, a door and a trigger. `0:2` and `0:3` share everything on them.
/// `1:0` and `1:1` share only their list of people.
pub fn build_practice_game_for_authoring() -> (Vec<u8>, Gen3Adapter) {
    build_practice_game_for_authoring_with(|_, _| {})
}

/// `change` runs before the game's hash is taken, so what it does counts as the original.
pub(crate) fn build_practice_game_for_authoring_with(
    change: impl FnOnce(&mut Vec<u8>, &mut Gen3Profile),
) -> (Vec<u8>, Gen3Adapter) {
    let (mut rom, base_adapter) = build_practice_game_with_map();
    let mut profile = base_adapter.profile().clone();
    rom.resize(PRACTICE_FREE_SPACE.end, 0);
    rom[PRACTICE_FREE_SPACE].fill(0xFF);

    // Each map's header and events block. They all use the first map's layout.
    write_ptr(&mut rom, 0x1004, 0x2200);
    for (entry, header, events) in [
        (0x1014, 0x2000, 0x2020),
        (0x1018, 0x2080, 0x20C0),
        (0x101C, 0x20A0, 0x20C0),
        (0x2200, 0x2210, 0x2250),
        (0x2204, 0x2230, 0x2270),
    ] {
        write_ptr(&mut rom, entry, header);
        write_ptr(&mut rom, header, 0x1040);
        write_ptr(&mut rom, header + 4, events);
    }
    for (events, people) in [
        (0x2020, 0x2040),
        (0x20C0, 0x2100),
        (0x2250, 0x2290),
        (0x2270, 0x2290),
    ] {
        rom[events] = 1;
        write_ptr(&mut rom, events + 4, people);
        rom[people] = 1;
        rom[people + 4] = 2;
        rom[people + 6] = 2;
        rom[people + 9] = 1;
        write_ptr(&mut rom, people + 0x10, 0x2078);
    }
    rom[0x2078..0x207B].copy_from_slice(&[0x6A, 0x6C, 0x02]);
    // The door goes to the first map's door.
    rom[0x2021] = 1;
    write_ptr(&mut rom, 0x2028, 0x2060);
    rom[0x2060..0x2068].copy_from_slice(&[5, 0, 0, 0, 0, 0, 0, 0]);
    rom[0x2022] = 1;
    write_ptr(&mut rom, 0x202C, 0x2068);
    rom[0x2068..0x2074].copy_from_slice(&[3, 0, 1, 0, 0, 0, 0x01, 0x40, 0, 0, 0, 0]);
    write_ptr(&mut rom, 0x2074, 0x2078);

    // Three 16 by 32 sprites, each with its own colours.
    for i in 0..3 {
        let (entry, frame) = (0x2480 + i * 0x40, 0x2580 + i * 0x20);
        let tiles = 0x2600 + i * 0x100;
        write_ptr(&mut rom, 0x2400 + i * 4, entry);
        write_ptr(&mut rom, 0x2410 + i * 8, 0x2900 + i * 0x20);
        rom[0x2414 + i * 8] = i as u8 + 1;
        rom[entry..entry + 4].copy_from_slice(&[0xFF, 0xFF, i as u8 + 1, 0]);
        rom[entry + 8] = 16;
        rom[entry + 10] = 32;
        write_ptr(&mut rom, entry + 28, frame);
        write_ptr(&mut rom, frame, tiles);
        rom[frame + 5] = 1;
        rom[tiles..tiles + 0x100].fill(0x11 * (i as u8 + 1));
        for colour in 1..16 {
            rom[0x2900 + i * 0x20 + colour * 2] = colour as u8;
        }
    }

    profile.id = "synthetic-emerald-authoring".into();
    profile.signatures.rom_size = rom.len();
    profile.free_space = vec![FreeSpaceRange {
        start: PRACTICE_FREE_SPACE.start,
        end: PRACTICE_FREE_SPACE.end,
        fill_byte: 0xFF,
        guard_bytes: 16,
    }];
    profile.picture_sets.insert(
        "map_people".into(),
        PictureSetConfig::ObjectSprites(ObjectSprites {
            sprites: 0x2400,
            count: 3,
            palettes: 0x2410,
            palette_count: 3,
        }),
    );
    let maps = profile.tables.maps.as_mut().expect("maps");
    maps.bank_sizes = vec![4, 2];
    let people = profile.tables.map_events.as_mut().expect("map events");
    people.sprite_picture = Some("map_people".into());
    change(&mut rom, &mut profile);

    let header = GbaPlatformAdapter::new().probe_header(&rom).expect("probe");
    profile.base_sha256 = header.sha256;
    let adapter = Gen3Adapter::from_profile(profile).expect("build authoring adapter");
    (rom, adapter)
}
