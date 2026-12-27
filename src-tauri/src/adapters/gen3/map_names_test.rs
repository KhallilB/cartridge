use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::adapters::gba_platform::GbaPlatformAdapter;
use crate::adapters::gen3::events::tests::{synthetic_map_adapter_fixture, write_ptr};
use crate::adapters::gen3::names::NameTable;
use crate::adapters::gen3_engine::tests::retail_emerald;
use crate::adapters::gen3_engine::{encode_gen3_text, Gen3Adapter};
use crate::sdk::{BaseProvenance, EntityId, FieldValue, GameAdapter, PlatformAdapter, StagedEdit};

pub(crate) const FIGHTER: usize = 0x0D00;
pub(crate) const BYSTANDER: usize = 0x0D18;
const FIGHTER_NAME: usize = 0x0400 + 40 + 4;
const HOLD_HEADER: usize = 0x1340;
const HOLD_EVENTS: usize = 0x1400;
pub(crate) const HOLD_PERSON: usize = 0x1420;
const AREAS: usize = 0x1440;
const DECK_NAME: usize = 0x1460;
const HOLD_NAME: usize = 0x1470;

fn put_text(rom: &mut [u8], at: usize, text: &str) {
    let bytes = encode_gen3_text(text, text.chars().count() + 1).expect("encode");
    rom[at..at + bytes.len()].copy_from_slice(&bytes);
}

/// Map 0:0 is "Deck One" and holds two people. Maps 0:1, with one more, and 0:2 share "Hold".
pub(crate) fn ship() -> (Vec<u8>, Gen3Adapter) {
    let (mut rom, adapter) = synthetic_map_adapter_fixture();
    let mut profile = adapter.profile().clone();

    put_text(&mut rom, FIGHTER_NAME, "NELL");
    (rom[FIGHTER], rom[BYSTANDER]) = (1, 3);

    // The byte at 0x14 of a header is the area.
    rom[0x0634] = 0;
    for (slot, header) in [(0x0614, HOLD_HEADER), (0x0618, 0x1360)] {
        write_ptr(&mut rom, slot, header);
        write_ptr(&mut rom, header, 0x0640);
        rom[header + 0x14] = 1;
    }
    write_ptr(&mut rom, HOLD_HEADER + 4, HOLD_EVENTS);
    rom[HOLD_EVENTS] = 1;
    write_ptr(&mut rom, HOLD_EVENTS + 4, HOLD_PERSON);
    rom[HOLD_PERSON] = 3;

    let areas = [(DECK_NAME, "DECK ONE"), (HOLD_NAME, "HOLD")];
    for (i, (text_at, name)) in areas.into_iter().enumerate() {
        write_ptr(&mut rom, AREAS + i * 8 + 4, text_at);
        put_text(&mut rom, text_at, name);
    }
    let areas = NameListConfig {
        table: Some(NameTable {
            offset: AREAS,
            stride: 8,
            count: 2,
            pointer_at: Some(4),
            text_len: None,
        }),
        lookup: None,
        labels: None,
        title_case: true,
        zero_name: None,
        detail: None,
    };
    profile.name_lists.insert("areas".into(), areas);
    let maps = profile.tables.maps.as_mut().expect("maps");
    maps.bank_sizes = vec![3];
    maps.area_names = Some("areas".into());

    let header = GbaPlatformAdapter::new().probe_header(&rom).expect("probe");
    profile.base_sha256 = header.sha256;
    let adapter = Gen3Adapter::from_profile(profile).expect("build adapter");
    (rom, adapter)
}

fn labels(rom: &[u8], adapter: &Gen3Adapter, schema: &str) -> Vec<String> {
    let listed = adapter.list_entities(rom, schema).expect("list");
    listed.into_iter().map(|e| e.label).collect()
}

#[test]
fn a_map_is_named_after_its_area() {
    let (rom, adapter) = ship();
    assert_eq!(
        labels(&rom, &adapter, "maps"),
        ["Deck One", "Hold (0:1)", "Hold (0:2)"]
    );
}

#[test]
fn an_unreadable_area_name_leaves_the_map_number() {
    let (base, adapter) = ship();
    let mut rom = base.clone();
    rom[AREAS + 4..AREAS + 8].fill(0);
    assert_eq!(
        labels(&rom, &adapter, "maps"),
        ["Map 0:0", "Hold (0:1)", "Hold (0:2)"]
    );

    // Names are only decoration, so the game still opens and can still be edited.
    let platform = GbaPlatformAdapter::new();
    let sha256 = platform.probe_header(&base).expect("probe").sha256;
    let base = Some(BaseProvenance {
        sha256: &sha256,
        rom: &base,
    });
    rom[AREAS..AREAS + 16].fill(0);
    assert_eq!(labels(&rom, &adapter, "maps")[1], "Map 0:1");
    let header = platform.probe_header(&rom).expect("probe");
    assert!(adapter
        .match_rom_with_base(&header, &rom, base)
        .is_matched());
    let edit = StagedEdit {
        schema_id: "trainers".into(),
        id: EntityId::from("1"),
        changes: BTreeMap::from([("party_0_lvl".into(), FieldValue::U8(30))]),
    };
    assert!(adapter.stage_edit_with_base(&rom, &edit, base).is_ok());
}

#[test]
fn an_area_name_of_only_spaces_leaves_the_map_number() {
    let (mut rom, adapter) = ship();
    put_text(&mut rom, DECK_NAME, "  ");
    assert_eq!(labels(&rom, &adapter, "maps")[0], "Map 0:0");
}

#[test]
fn a_person_is_named_after_their_trainer_or_number() {
    let (mut rom, adapter) = ship();
    let people = [
        "NELL, Deck One",
        "Person 3, Deck One",
        "Person 3, Hold (0:1)",
    ];
    assert_eq!(labels(&rom, &adapter, "map_events"), people);

    rom[FIGHTER_NAME] = 0xFF;
    let unnamed = labels(&rom, &adapter, "map_events");
    assert_eq!(unnamed[0], "Person 1, Deck One");
}

#[test]
fn a_change_on_a_map_is_named_like_the_lists() {
    let (rom, adapter) = ship();
    // Each person's place, then a map's music.
    for (at, label) in [
        (FIGHTER + 4, "NELL, Deck One"),
        (HOLD_PERSON + 4, "Person 3, Hold (0:1)"),
        (HOLD_HEADER + 0x10, "Hold (0:1)"),
    ] {
        let byte = at..at + 1;
        let found = adapter.locate_fields(&rom, std::slice::from_ref(&byte));
        let found = found.expect("locate");
        let found: Vec<_> = found.iter().map(|f| f.entity_label.as_str()).collect();
        assert_eq!(found, [label]);
    }
}

#[test]
fn area_names_may_be_left_out_but_not_misspelt() {
    let (rom, adapter) = ship();
    let load = |list: Option<&str>| {
        let mut profile = adapter.profile().clone();
        profile.tables.maps.as_mut().expect("maps").area_names = list.map(Into::into);
        Gen3Adapter::from_profile(profile)
    };
    let unnamed = load(None).expect("load");
    assert_eq!(
        labels(&rom, &unnamed, "maps"),
        ["Map 0:0", "Map 0:1", "Map 0:2"]
    );
    assert!(load(Some("nope")).is_err());
}

#[test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
fn most_retail_maps_have_a_name_of_their_own() {
    let (rom, adapter) = retail_emerald();
    let maps = adapter.list_entities(&rom, "maps").expect("list maps");
    let numbered = |id: &EntityId| format!("Map {}", id.as_str());
    let named = maps.iter().filter(|m| m.label != numbered(&m.id)).count();
    println!("{named} of {} maps have an area name", maps.len());
    assert!(named * 2 > maps.len());
    let different: BTreeSet<_> = maps.iter().map(|m| &m.label).collect();
    assert_eq!(different.len(), maps.len(), "two maps share a name");
}
