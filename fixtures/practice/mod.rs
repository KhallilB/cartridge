use crate::adapters::gba_platform::GbaPlatformAdapter;
use crate::adapters::gen3::pictures::PictureSetConfig;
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
    if let Some(trainers) = profile.tables.records.get_mut("trainers") {
        trainers.derived = None;
        for f in &mut trainers.fields {
            if f.names
                .as_ref()
                .is_some_and(|list| !profile.name_lists.contains_key(list))
            {
                f.names = None;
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
