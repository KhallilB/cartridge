use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::adapters::gba_platform::GbaPlatformAdapter;
use crate::adapters::gen3_engine::tests::{place_name_tables, place_picture_tables};
use crate::adapters::gen3_engine::{
    Gen3Adapter, Gen3Profile, SignatureCheck, EMERALD_EN_1_0_TOML, GBA_ROM_BASE_ADDR,
};
use crate::persistence::store::ProjectStore;
use crate::runtime::entities::{
    register_entity_commands, AdapterCatalog, EntityGetResponse, EntitySchemasResponse,
    EntitySearchResponse,
};
use crate::runtime::events::EventBus;
use crate::runtime::project::register_project_commands_with_adapters;
use crate::runtime::registry::{CallerKind, CommandContext, CommandRegistry};
use crate::runtime::writer::ProjectWriter;
use crate::sdk::{CapabilityKind, GameAdapter, PlatformAdapter, ProfileMatch, StagedEdit};

fn compute_gba_checksum(rom: &[u8]) -> u8 {
    let sum = rom[0xA0..=0xBC]
        .iter()
        .fold(0u8, |acc, &b| acc.wrapping_add(b));
    0u8.wrapping_sub(sum.wrapping_add(0x19))
}

pub(crate) fn write_ptr(rom: &mut [u8], off: usize, target_off: usize) {
    let ptr = GBA_ROM_BASE_ADDR + target_off as u32;
    rom[off..off + 4].copy_from_slice(&ptr.to_le_bytes());
}

pub(crate) fn synthetic_map_adapter_fixture() -> (Vec<u8>, Gen3Adapter) {
    let mut rom = vec![0u8; 0x2000];
    rom[0xA0..0xB3].copy_from_slice(b"POKEMON EMERBPEE01\x96");
    rom[0xBD] = compute_gba_checksum(&rom);

    let t1 = 0x0400 + 40;
    rom[t1 + 4..t1 + 8].copy_from_slice(&[0xC7, 0xBB, 0xD3, 0xFF]);
    rom[t1 + 32] = 1;
    write_ptr(&mut rom, t1 + 36, 0x0500);
    rom[0x0500 + 2] = 15;
    rom[0x0500 + 4..0x0500 + 6].copy_from_slice(&277u16.to_le_bytes());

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

    rom[0x06A0] = 1;
    write_ptr(&mut rom, 0x06A4, 0x0700);
    write_ptr(&mut rom, 0x06A8, 0x0800);
    write_ptr(&mut rom, 0x06AC, 0x0900);
    let lz_tile = [0x10u8, 32, 0, 0, 0x60, 0x5A, 0xF0, 0x00, 0xA0, 0x00];
    rom[0x0700..0x0700 + lz_tile.len()].copy_from_slice(&lz_tile);
    rom[0x0802..0x0804].copy_from_slice(&0x03E0u16.to_le_bytes());
    rom[0x0900..0x0902].copy_from_slice(&0x1234u16.to_le_bytes());

    rom[0x06C0] = 0;
    rom[0x06C1] = 1;
    write_ptr(&mut rom, 0x06C4, 0x0A00);
    write_ptr(&mut rom, 0x06C8, 0x0B00);
    write_ptr(&mut rom, 0x06CC, 0x0C00);
    rom[0x0A00..0x0A20].fill(0xA5);
    rom[0x0B22..0x0B24].copy_from_slice(&0x7C00u16.to_le_bytes());
    rom[0x0C00..0x0C02].copy_from_slice(&0x5678u16.to_le_bytes());

    rom[0x0660] = 2;
    write_ptr(&mut rom, 0x0664, 0x0D00);
    rom[0x0D00] = 1;
    rom[0x0D01] = 7;
    rom[0x0D04..0x0D06].copy_from_slice(&10u16.to_le_bytes());
    rom[0x0D06..0x0D08].copy_from_slice(&12u16.to_le_bytes());
    rom[0x0D0C..0x0D0E].copy_from_slice(&1u16.to_le_bytes());
    write_ptr(&mut rom, 0x0D10, 0x0E00);
    rom[0x0E00..0x0E06].copy_from_slice(&[0x6A, 0x5A, 0x5C, 0x00, 0x01, 0x00]);

    rom[0x0D18] = 2;
    rom[0x0D19] = 3;
    rom[0x0D1C..0x0D1E].copy_from_slice(&4u16.to_le_bytes());
    rom[0x0D1E..0x0D20].copy_from_slice(&5u16.to_le_bytes());
    write_ptr(&mut rom, 0x0D28, 0x0E20);
    rom[0x0E20..0x0E23].copy_from_slice(&[0x6A, 0x5A, 0x02]);

    let header = GbaPlatformAdapter::new().probe_header(&rom).expect("probe");
    let mut profile: Gen3Profile = toml::from_str(EMERALD_EN_1_0_TOML).expect("parse emerald toml");
    profile.id = "synthetic-emerald-maps".into();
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
        .expect("trainers");
    trainers.offset = 0x0400;
    trainers.count = 3;
    profile.tables.maps = Some(MapTableConfig {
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
    });
    place_name_tables(&mut profile, 0x1000, 0x1100);
    place_picture_tables(&mut profile, 0x1200);

    let adapter = Gen3Adapter::from_profile(profile).expect("build map adapter");
    (rom, adapter)
}

#[test]
fn resolves_npc_events_to_linked_trainer_ids_and_script_offsets() {
    let (mut rom, adapter) = synthetic_map_adapter_fixture();
    let header = GbaPlatformAdapter::new().probe_header(&rom).expect("probe");
    assert!(matches!(
        adapter.match_rom(&header, &rom),
        ProfileMatch::Matched { capabilities, .. }
            if capabilities.iter().any(|c| c.kind == CapabilityKind::MapView && c.available)
    ));

    let events = adapter
        .list_entities(&rom, "map_events")
        .expect("list map_events");
    assert_eq!(events.len(), 2);
    let trainers = adapter.list_entities(&rom, "trainers");
    let trainer = &trainers.expect("list trainers")[1].label;
    assert_eq!(events[0].label, format!("{trainer}, Map 0:0"));
    assert_eq!(events[1].label, "Person 2, Map 0:0");

    let npc = adapter
        .read_entity(&rom, "map_events", &EntityId::from("0:0:0"))
        .expect("read trainer NPC");
    assert_eq!(npc.fields.get("x"), Some(&FieldValue::U16(10)));
    assert_eq!(npc.fields.get("y"), Some(&FieldValue::U16(12)));
    assert_eq!(
        npc.fields.get("script_offset"),
        Some(&FieldValue::U32(0x0E00))
    );
    assert_eq!(
        npc.fields.get("linked_trainer_id"),
        Some(&FieldValue::Text("1".into()))
    );
    assert_eq!(
        npc.fields.get("linked_trainer_schema"),
        Some(&FieldValue::Text("trainers".into()))
    );

    let regular = adapter
        .read_entity(&rom, "map_events", &EntityId::from("0:0:1"))
        .expect("read regular NPC");
    assert_eq!(
        regular.fields.get("linked_trainer_id"),
        Some(&FieldValue::Text(String::new()))
    );

    let ro_edit = StagedEdit {
        schema_id: "maps".into(),
        id: EntityId::from("0:0"),
        changes: BTreeMap::from([("music".into(), FieldValue::U16(1))]),
    };
    assert!(matches!(
        adapter.apply_stage(&rom, &ro_edit),
        Err(AdapterError::ConstraintViolation { .. })
    ));

    // One character's broken script must not hide the others on its map.
    rom[0x0D10..0x0D14].copy_from_slice(&0x0200_0000u32.to_le_bytes());
    let broken = adapter
        .read_entity(&rom, "map_events", &EntityId::from("0:0:0"))
        .expect("read NPC with an invalid script pointer");
    assert_eq!(
        broken.fields.get("linked_trainer_id"),
        Some(&FieldValue::Text(String::new()))
    );
    assert_eq!(
        broken.fields.get("script_ptr"),
        Some(&FieldValue::Pointer(0x0200_0000))
    );
    let events = adapter
        .list_entities(&rom, "map_events")
        .expect("list events beside an invalid script pointer");
    assert_eq!(events.len(), 2);
}

#[test]
fn shipped_profile_links_only_battle_types_with_a_fixed_opponent() {
    let (mut rom, adapter) = synthetic_map_adapter_fixture();
    // Emerald: 5 and 7 are rematches, 9 is Battle Pyramid, 12 is Trainer Hill, 13 is undefined.
    for (battle_type, linked) in [
        (0u8, "1"),
        (1, "1"),
        (2, "1"),
        (3, "1"),
        (4, "1"),
        (5, ""),
        (6, "1"),
        (7, ""),
        (8, "1"),
        (9, ""),
        (12, ""),
        (13, ""),
    ] {
        rom[0x0E03] = battle_type;
        let npc = adapter
            .read_entity(&rom, "map_events", &EntityId::from("0:0:0"))
            .expect("read trainer NPC");
        assert_eq!(
            npc.fields.get("linked_trainer_id"),
            Some(&FieldValue::Text(linked.into())),
            "battle type {battle_type}"
        );
    }
}

#[tokio::test]
async fn entity_queries_expose_decoded_maps_and_npc_links_via_schema_agnostic_dtos() {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "cartridge-gen3-maps-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");

    let (rom, adapter) = synthetic_map_adapter_fixture();
    let store = ProjectStore::open_unchecked(&dir).expect("store");
    let events = EventBus::default();
    let writer = ProjectWriter::spawn(store, events.clone()).expect("spawn writer");
    let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
    let catalog = AdapterCatalog::new(vec![Arc::new(adapter)]);

    let mut reg = CommandRegistry::new();
    register_project_commands_with_adapters(&mut reg, Arc::clone(&platform), catalog.clone())
        .expect("register project commands");
    register_entity_commands(&mut reg, platform, catalog).expect("register entity commands");
    let ctx = CommandContext {
        caller: CallerKind::Ui,
        active_capabilities: BTreeSet::new(),
        writer,
        events,
    };
    let rom_path = dir.join("synthetic-map.gba");
    fs::write(&rom_path, &rom).expect("write synthetic rom");
    reg.dispatch(
        "project_import",
        json!({"id": "p-map", "rom_path": rom_path.to_string_lossy()}),
        &ctx,
    )
    .await
    .expect("import project");

    let schemas: EntitySchemasResponse = serde_json::from_value(
        reg.dispatch("entity_schemas", json!({"project_id": "p-map"}), &ctx)
            .await
            .expect("entity_schemas"),
    )
    .expect("parse schemas");
    assert!(schemas.schemas.iter().any(|s| s.id == "maps"));
    assert!(schemas.schemas.iter().any(|s| s.id == "map_events"));

    let search: EntitySearchResponse = serde_json::from_value(
        reg.dispatch(
            "entity_search",
            json!({"project_id": "p-map", "schema_id": "maps"}),
            &ctx,
        )
        .await
        .expect("entity_search maps"),
    )
    .expect("parse search");
    assert_eq!(search.total, 1);

    let map_get: EntityGetResponse = serde_json::from_value(
        reg.dispatch(
            "entity_get",
            json!({"project_id": "p-map", "schema_id": "maps", "entity_id": "0:0"}),
            &ctx,
        )
        .await
        .expect("entity_get map"),
    )
    .expect("parse map");
    assert_eq!(
        map_get.record.fields.get("width"),
        Some(&FieldValue::U32(2))
    );
    assert_eq!(
        map_get.record.fields.get("primary_tiles"),
        Some(&FieldValue::Bytes(vec![0x5Au8; 32]))
    );

    let ev_get: EntityGetResponse = serde_json::from_value(
        reg.dispatch(
            "entity_get",
            json!({"project_id": "p-map", "schema_id": "map_events", "entity_id": "0:0:0"}),
            &ctx,
        )
        .await
        .expect("entity_get map_events"),
    )
    .expect("parse event");
    assert_eq!(
        ev_get.record.fields.get("linked_trainer_id"),
        Some(&FieldValue::Text("1".into()))
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn downgrades_descendant_rom_when_nested_map_pointers_diverge() {
    let (base, adapter) = synthetic_map_adapter_fixture();
    let platform = GbaPlatformAdapter::new();
    let base_sha = platform.probe_header(&base).expect("probe base").sha256;
    let base_prov = BaseProvenance {
        sha256: &base_sha,
        rom: &base,
    };

    // Valid trainer edit on a descendant ROM still matches and stages cleanly.
    let mut rev1 = base.clone();
    rev1[0x0500 + 2] = 22;
    let rev1_hdr = platform.probe_header(&rev1).expect("probe rev1");
    assert!(adapter
        .match_rom_with_base(&rev1_hdr, &rev1, Some(base_prov))
        .is_matched());

    // Repointing map header (0x0610), layout (0x0620), events (0x0624), or tileset (0x0650)
    // to another valid in-bounds address must downgrade to Layer 1 and reject edits.
    let edit = StagedEdit {
        schema_id: "trainers".into(),
        id: EntityId::from("1"),
        changes: BTreeMap::from([("party_0_lvl".into(), FieldValue::U8(30))]),
    };
    for (ptr_off, alt_target) in [
        (0x0610usize, 0x0640usize),
        (0x0620, 0x0660),
        (0x0624, 0x0640),
        (0x0650, 0x06C0),
    ] {
        let mut repointed = base.clone();
        write_ptr(&mut repointed, ptr_off, alt_target);
        let hdr = platform.probe_header(&repointed).expect("probe repointed");
        assert!(matches!(
            adapter.match_rom_with_base(&hdr, &repointed, Some(base_prov)),
            ProfileMatch::DowngradedToLayer1 { .. }
        ));
        assert!(matches!(
            adapter.apply_stage_with_base(&repointed, &edit, Some(base_prov)),
            Err(AdapterError::DowngradedToLayer1(_))
        ));
    }
}

#[test]
fn every_map_and_character_field_a_byte_changes_is_located() {
    let (before, adapter) = synthetic_map_adapter_fixture();
    // The map header past its pointers, both characters, and the first one's script.
    for (schema, id, bytes) in [
        ("maps", "0:0", 0x0630..0x063C),
        ("map_events", "0:0:0", 0x0D00..0x0D18),
        ("map_events", "0:0:1", 0x0D18..0x0D30),
        ("map_events", "0:0:0", 0x0E00..0x0E06),
    ] {
        for offset in bytes {
            let changed = offset..offset + 1;
            let mut after = before.clone();
            after[offset] ^= 2;
            let read = |rom: &[u8]| {
                adapter
                    .read_entity(rom, schema, &EntityId::from(id))
                    .expect("read entity")
                    .fields
            };
            let located: BTreeSet<String> = [&before, &after]
                .into_iter()
                .flat_map(|rom| {
                    let hits = adapter.locate_fields(rom, std::slice::from_ref(&changed));
                    hits.expect("locate fields")
                })
                .filter(|at| at.schema_id == schema && at.id.as_str() == id)
                .map(|at| at.field)
                .collect();
            let old = read(&before);
            for (field, value) in read(&after) {
                // Both follow from script_ptr and linked_trainer_id, which are located.
                if ["script_offset", "linked_trainer_schema"].contains(&field.as_str()) {
                    continue;
                }
                assert!(
                    old.get(&field) == Some(&value) || located.contains(&field),
                    "0x{offset:X} changes {field}, located {located:?}"
                );
            }
        }
    }
}

/// Names the changes between two versions of the map fixture, given as (offset, byte) edits.
fn named_changes(from_edits: &[(usize, u8)], to_edits: &[(usize, u8)]) -> serde_json::Value {
    let (base, adapter) = synthetic_map_adapter_fixture();
    let platform = GbaPlatformAdapter::new();
    let edited = |rom: &[u8], edits: &[(usize, u8)]| {
        let mut rom = rom.to_vec();
        for &(offset, byte) in edits {
            rom[offset] = byte;
        }
        rom
    };
    let from = edited(&base, from_edits);
    let to = edited(&from, to_edits);
    let sha256 = platform.probe_header(&base).expect("probe base").sha256;
    let diff = crate::runtime::field_diff::name_changes(
        &platform,
        &AdapterCatalog::new(vec![Arc::new(adapter)]),
        BaseProvenance {
            sha256: &sha256,
            rom: &base,
        },
        &from,
        &to,
        &platform.diff(&from, &to).expect("diff"),
    );
    let diff = serde_json::to_value(diff).expect("serialize diff");
    let names: Vec<_> = diff["changes"]
        .as_array()
        .expect("named changes")
        .iter()
        .map(|c| json!([c["field"], c["before"]["value"], c["after"]["value"]]))
        .collect();
    json!({"changes": names, "unnamed": diff["unnamed"]})
}

#[test]
fn a_battle_type_change_is_never_hidden_behind_the_linked_trainer() {
    for (why, edits, linked_after) in [
        ("still linked", vec![(0x0E03, 4u8), (0x0E04, 2)], "2"),
        ("no longer linked", vec![(0x0E03, 5)], ""),
    ] {
        assert_eq!(
            named_changes(&[], &edits),
            json!({
                "changes": [["linked_trainer_id", "1", linked_after]],
                "unnamed": [{"offset": 0x0E03, "len": 1}]
            }),
            "{why}"
        );
    }
}

#[test]
fn one_unreadable_map_does_not_hide_other_named_changes() {
    // Damaged tile art makes the map unreadable; its music and a trainer's level then change.
    assert_eq!(
        named_changes(&[(0x0700, 0x11)], &[(0x0502, 20), (0x0630, 0x60)]),
        json!({
            "changes": [["party_0_lvl", 15, 20]],
            "unnamed": [{"offset": 0x0630, "len": 1}]
        })
    );
}
