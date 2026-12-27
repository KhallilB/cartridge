use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;

use serde_json::json;

use crate::adapters::gba_platform::GbaPlatformAdapter;
use crate::adapters::gen3_engine::tests::retail_emerald;
use crate::adapters::gen3_engine::{encode_gen3_text, Gen3Adapter};
use crate::homebrew_fixture::compute_header_checksum;
use crate::runtime::entities::tests::{build_runtime, TempDir};
use crate::runtime::entities::EntitySchemasResponse;
use crate::runtime::preview::ChangePreviewResponse;
use crate::sdk::{
    AdapterError, BaseProvenance, BitFlagSpec, DerivedValue, EntityId, FieldLocation, FieldType,
    FieldValue, GameAdapter, NameEntry, PlatformAdapter, ProfileMatch, StagedEdit, ValueOrigin,
};

const ROM_SIZE: usize = 0x1000;
const TRAINERS_AT: usize = 0x0200;
const TRAINER_PARTY_AT: usize = 0x0300;
const FACILITY_AT: usize = 0x0400;
const FRONTIER_ITEMS_AT: usize = 0x0500;
const SPECIES_NAMES_AT: usize = 0x0600;
const MOVE_NAMES_AT: usize = 0x0680;
const ITEM_NAMES_AT: usize = 0x0740;
const ITEM_POCKETS: [&str; 3] = ["", "Items", "Berries"];
const FACILITY_STRIDE: usize = 14;
const FACILITY_COUNT: usize = 6;
const EV_REASON: &str = "The game divides 510 across the selected stats and stores the result in one byte, so 1 stat wraps to 254.";

fn write_names(rom: &mut [u8], at: usize, stride: usize, names: &[&str]) {
    for (i, name) in names.iter().enumerate() {
        let start = at + i * stride;
        let encoded = encode_gen3_text(name, stride).expect("encode name");
        rom[start..start + stride].copy_from_slice(&encoded);
    }
}

struct FacilityEntry {
    species: u16,
    moves: [u16; 4],
    held_item: u8,
    ev_spread: u8,
    nature: u8,
    pad: u8,
}

fn write_facility_entry(rom: &mut [u8], slot: usize, entry: FacilityEntry) {
    let at = FACILITY_AT + slot * FACILITY_STRIDE;
    rom[at..at + 2].copy_from_slice(&entry.species.to_le_bytes());
    for (i, mv) in entry.moves.into_iter().enumerate() {
        rom[at + 2 + i * 2..at + 4 + i * 2].copy_from_slice(&mv.to_le_bytes());
    }
    rom[at + 10] = entry.held_item;
    rom[at + 11] = entry.ev_spread;
    rom[at + 12] = entry.nature;
    rom[at + 13] = entry.pad;
}

fn facility_profile_toml(sha256: &str) -> String {
    format!(
        r#"
id = "synthetic-facility"
title = "Synthetic Facility Game"
game_code = "BPEE"
base_sha256 = "{sha256}"

[signatures]
rom_size = {ROM_SIZE}
checks = [
  {{ name = "gba_game_code", offset = 0xAC, expected_hex = "42504545" }},
  {{ name = "gba_fixed_value", offset = 0xB2, expected_hex = "96" }},
]

[tables.trainers]
label = "Trainers"
offset = {TRAINERS_AT}
record_size = 40
count = 1
label_field = "trainer_name"
fields = [
  {{ name = "party_flags", label = "Party flags", kind = "u8", offset = 0, length = 1, readonly = true, technical = true }},
  {{ name = "trainer_name", label = "Name", kind = "gen3_text", offset = 4, length = 12 }},
  {{ name = "party_size", label = "Party size", kind = "u8", offset = 32, length = 1, min = 1, max = 6 }},
  {{ name = "party_ptr", label = "Party pointer", kind = "gba_ptr", offset = 36, length = 4, readonly = true, technical = true }},
]

[tables.trainers.members]
prefix = "party"
label = "Party"
item_label = "Member"
ptr_field = "party_ptr"
size_field = "party_size"
flags_field = "party_flags"
max_count = 6
valid_flags_mask = 0
layouts = [{{ flags_value = 0, stride = 8, fields = {{ lvl = 2, species = 4 }} }}]
fields = [
  {{ name = "species", label = "Party {{slot}} species", kind = "u16", length = 2, min = 1, max = 3, names = "species" }},
  {{ name = "lvl", label = "Party {{slot}} level", kind = "u8", length = 1, min = 1, max = 100 }},
]

[tables.facility_sets]
label = "Facility sets"
offset = {FACILITY_AT}
record_size = {FACILITY_STRIDE}
count = {FACILITY_COUNT}
fields = [
  {{ name = "species", label = "Species", short_label = "Species", kind = "u16", offset = 0, length = 2, min = 1, max = 3, names = "species", group = "Set" }},
  {{ name = "moves", label = "Moves", short_label = "Moves", kind = "list", offset = 2, item_kind = "u16", item_length = 2, min_len = 1, max_len = 4, item_min = 1, item_max = 5, empty_value = 0, gapless = true, names = "moves", group = "Set" }},
  {{ name = "held_item", label = "Held item", short_label = "Held item", kind = "u8", offset = 10, length = 1, min = 0, max = 3, names = "frontier_items", group = "Set" }},
  {{ name = "ev_spread", label = "EV spread", short_label = "EV spread", kind = "bitset", offset = 11, length = 1, min_selected = 1, group = "EV spread", flags = [
    {{ bit = 0, label = "HP" }},
    {{ bit = 1, label = "Attack" }},
    {{ bit = 2, label = "Defense" }},
    {{ bit = 3, label = "Speed" }},
    {{ bit = 4, label = "Sp. Attack" }},
    {{ bit = 5, label = "Sp. Defense" }},
  ] }},
  {{ name = "nature", label = "Nature", short_label = "Nature", kind = "u8", offset = 12, length = 1, min = 0, max = 4, names = "natures", group = "Set" }},
]

[tables.facility_sets.shape_check]
check_fields = true
required_name_lists = ["frontier_items"]

[[tables.facility_sets.bitset_divisions]]
id = "ev_breakdown"
label = "EV breakdown"
field = "ev_spread"
total = 510
truncate_u8 = true
group = "EV spread"
reason = "{EV_REASON}"

[name_lists.species]
table = {{ offset = {SPECIES_NAMES_AT}, stride = 11, count = 4 }}
title_case = true

[name_lists.moves]
table = {{ offset = {MOVE_NAMES_AT}, stride = 13, count = 6 }}
title_case = true

[name_lists.item_pockets]
labels = ["{p0}", "{p1}", "{p2}"]

[name_lists.items]
table = {{ offset = {ITEM_NAMES_AT}, stride = 44, count = 5, text_len = 14 }}
title_case = true
zero_name = "None"
detail = {{ table = {{ offset = {ITEM_NAMES_AT}, stride = 44, count = 5, label_offset = 26, label_list = "item_pockets", number_offset = 16, number_length = 2 }} }}

[name_lists.frontier_items]
lookup = {{ offset = {FRONTIER_ITEMS_AT}, stride = 2, count = 4, id_length = 2, target_list = "items" }}

[name_lists.natures]
labels = ["Calmish", "Brisk", "Steady", "Boldish", "Quietish"]
"#,
        p0 = ITEM_POCKETS[0],
        p1 = ITEM_POCKETS[1],
        p2 = ITEM_POCKETS[2],
    )
}

fn synthetic_facility_fixture() -> (Vec<u8>, String, String) {
    let mut rom = vec![0u8; ROM_SIZE];
    rom[0xA0..0xB3].copy_from_slice(b"SYNTH GAME  BPEE01\x96");

    // Trainer 0: 1 party member pointing at TRAINER_PARTY_AT.
    rom[TRAINERS_AT] = 0;
    let name = encode_gen3_text("REX", 12).expect("encode trainer");
    rom[TRAINERS_AT + 4..TRAINERS_AT + 16].copy_from_slice(&name);
    rom[TRAINERS_AT + 32] = 1;
    let party_ptr = 0x0800_0000u32 + TRAINER_PARTY_AT as u32;
    rom[TRAINERS_AT + 36..TRAINERS_AT + 40].copy_from_slice(&party_ptr.to_le_bytes());
    rom[TRAINER_PARTY_AT + 2] = 10;
    rom[TRAINER_PARTY_AT + 4..TRAINER_PARTY_AT + 6].copy_from_slice(&1u16.to_le_bytes());

    // Name tables: species (0..3), moves (0..5), items (0..4).
    write_names(
        &mut rom,
        SPECIES_NAMES_AT,
        11,
        &["NONE", "FOXPUP", "CRAB", "MOLE"],
    );
    write_names(
        &mut rom,
        MOVE_NAMES_AT,
        13,
        &["-", "GUST", "SPARK", "PEBBLE", "DASH", "WARD"],
    );
    for (i, (item, price, pocket)) in [
        ("NONE", 0u16, 0u8),
        ("SALVE", 200, 1),
        ("SEED", 50, 2),
        ("BELL", 400, 1),
        ("CHARM", 300, 1),
    ]
    .into_iter()
    .enumerate()
    {
        let at = ITEM_NAMES_AT + i * 44;
        let encoded = encode_gen3_text(item, 14).expect("encode item");
        rom[at..at + 14].copy_from_slice(&encoded);
        rom[at + 16..at + 18].copy_from_slice(&price.to_le_bytes());
        rom[at + 26] = pocket;
    }

    // Indirect frontier held-item table mapping 0..=3 -> gItems [3, 1, 4, 2].
    for (i, target_id) in [3u16, 1, 4, 2].into_iter().enumerate() {
        rom[FRONTIER_ITEMS_AT + i * 2..FRONTIER_ITEMS_AT + i * 2 + 2]
            .copy_from_slice(&target_id.to_le_bytes());
    }

    // Six facility sets covering EV popcounts 1, 2, 3, 4, 5, and 6.
    for (slot, entry) in [
        FacilityEntry {
            species: 1,
            moves: [1, 2, 0, 0],
            held_item: 0,
            ev_spread: 0b00_0001,
            nature: 0,
            pad: 0xA5,
        },
        FacilityEntry {
            species: 2,
            moves: [2, 3, 4, 0],
            held_item: 1,
            ev_spread: 0b00_0011,
            nature: 1,
            pad: 0x00,
        },
        FacilityEntry {
            species: 3,
            moves: [1, 3, 5, 0],
            held_item: 2,
            ev_spread: 0b00_0111,
            nature: 2,
            pad: 0x00,
        },
        FacilityEntry {
            species: 1,
            moves: [1, 2, 3, 4],
            held_item: 3,
            ev_spread: 0b00_1111,
            nature: 3,
            pad: 0x00,
        },
        FacilityEntry {
            species: 2,
            moves: [2, 0, 0, 0],
            held_item: 0,
            ev_spread: 0b01_1111,
            nature: 4,
            pad: 0x00,
        },
        FacilityEntry {
            species: 3,
            moves: [5, 4, 3, 2],
            held_item: 1,
            ev_spread: 0b11_1111,
            nature: 0,
            pad: 0x00,
        },
    ]
    .into_iter()
    .enumerate()
    {
        write_facility_entry(&mut rom, slot, entry);
    }

    rom[0xBD] = compute_header_checksum(&rom);
    let sha = GbaPlatformAdapter::new()
        .probe_header(&rom)
        .expect("probe")
        .sha256;
    let toml = facility_profile_toml(&sha);
    (rom, sha, toml)
}

fn find_derived<'a>(list: &'a [DerivedValue], id: &str) -> &'a DerivedValue {
    list.iter()
        .find(|d| d.id == id)
        .unwrap_or_else(|| panic!("missing derived '{id}' in {list:?}"))
}

fn apply_patches(rom: &mut [u8], patches: &[crate::sdk::BytePatch]) {
    for p in patches {
        rom[p.offset..p.offset + p.bytes.len()].copy_from_slice(&p.bytes);
    }
}

#[tokio::test]
async fn ev_spread_derived_math_matches_vanilla_truncation_in_now_and_after() {
    let (rom, _, toml) = synthetic_facility_fixture();
    let adapter = Gen3Adapter::from_toml(&toml).expect("load facility profile");

    type EvCase = (usize, &'static str, &'static [(&'static str, &'static str)]);
    let cases: [EvCase; 6] = [
        (0, "254 each (HP)", &[("HP", "254")]),
        (
            1,
            "255 each (HP, Attack)",
            &[("HP", "255"), ("Attack", "255")],
        ),
        (
            2,
            "170 each (HP, Attack, Defense)",
            &[("HP", "170"), ("Attack", "170"), ("Defense", "170")],
        ),
        (
            3,
            "127 each (HP, Attack, Defense, Speed)",
            &[
                ("HP", "127"),
                ("Attack", "127"),
                ("Defense", "127"),
                ("Speed", "127"),
            ],
        ),
        (
            4,
            "102 each (HP, Attack, Defense, Speed, Sp. Attack)",
            &[
                ("HP", "102"),
                ("Attack", "102"),
                ("Defense", "102"),
                ("Speed", "102"),
                ("Sp. Attack", "102"),
            ],
        ),
        (
            5,
            "85 each (HP, Attack, Defense, Speed, Sp. Attack, Sp. Defense)",
            &[
                ("HP", "85"),
                ("Attack", "85"),
                ("Defense", "85"),
                ("Speed", "85"),
                ("Sp. Attack", "85"),
                ("Sp. Defense", "85"),
            ],
        ),
    ];

    for (slot, expected_value, expected_items) in cases {
        let view = adapter
            .view_entity(&rom, "facility_sets", &EntityId::from(slot.to_string()))
            .expect("view facility set");
        let ev = find_derived(&view.derived, "ev_breakdown");
        assert_eq!(ev.label, "EV breakdown");
        assert_eq!(ev.value, expected_value);
        assert_eq!(ev.reason, EV_REASON);
        assert_eq!(
            ev.decided_by,
            vec![ValueOrigin::Field {
                field: "ev_spread".into(),
                label: "EV spread".into(),
            }]
        );
        let items: Vec<(&str, &str)> = ev
            .items
            .iter()
            .map(|i| (i.text.as_str(), i.detail.as_deref().unwrap_or("")))
            .collect();
        assert_eq!(items.as_slice(), expected_items);
    }

    // Check live Now -> After update via runtime change_preview.
    let dir = TempDir::new("facility-ev-preview");
    let (reg, ctx) = build_runtime(&dir.0, Arc::new(adapter));
    let rom_path = dir.0.join("facility.gba");
    fs::write(&rom_path, &rom).expect("write rom");
    reg.dispatch(
        "project_import",
        json!({"id": "p1", "rom_path": rom_path.to_string_lossy()}),
        &ctx,
    )
    .await
    .expect("import");

    let preview: ChangePreviewResponse = serde_json::from_value(
        reg.dispatch(
            "change_preview",
            json!({
                "project_id": "p1",
                "edits": [{
                    "schema_id": "facility_sets",
                    "entity_id": "0",
                    "fields": {"ev_spread": {"kind": "bitset", "value": 0b00_0101}}
                }]
            }),
            &ctx,
        )
        .await
        .expect("preview"),
    )
    .expect("parse preview");
    let rec = &preview.records[0];
    assert_eq!(rec.error, None);
    assert_eq!(
        find_derived(&rec.before.derived, "ev_breakdown").value,
        "254 each (HP)"
    );
    let after = rec.after.as_ref().expect("after view");
    assert_eq!(
        find_derived(&after.derived, "ev_breakdown").value,
        "255 each (HP, Defense)"
    );
}

#[tokio::test]
async fn zero_ev_stats_and_undeclared_bits_are_refused_at_schema_preview_and_stage() {
    let (rom, _, toml) = synthetic_facility_fixture();
    let adapter = Gen3Adapter::from_toml(&toml).expect("load facility profile");

    // 1. Schema exposes min_selected = 1 and the 6 Gen 3 EV stat bits.
    let schema = adapter
        .schemas()
        .iter()
        .find(|s| s.id == "facility_sets")
        .expect("facility schema");
    let ev_field = schema
        .fields
        .iter()
        .find(|f| f.name == "ev_spread")
        .expect("ev_spread field");
    assert_eq!(
        ev_field.field_type,
        FieldType::Bitset {
            bits: vec![
                BitFlagSpec {
                    bit: 0,
                    label: "HP".into(),
                    description: None,
                },
                BitFlagSpec {
                    bit: 1,
                    label: "Attack".into(),
                    description: None,
                },
                BitFlagSpec {
                    bit: 2,
                    label: "Defense".into(),
                    description: None,
                },
                BitFlagSpec {
                    bit: 3,
                    label: "Speed".into(),
                    description: None,
                },
                BitFlagSpec {
                    bit: 4,
                    label: "Sp. Attack".into(),
                    description: None,
                },
                BitFlagSpec {
                    bit: 5,
                    label: "Sp. Defense".into(),
                    description: None,
                },
            ],
            min_selected: Some(1),
            max_selected: None,
        }
    );

    // 2. Runtime preview (edit_reasons) refuses 0 stats and undeclared bits.
    let dir = TempDir::new("facility-ev-zero");
    let (reg, ctx) = build_runtime(&dir.0, Arc::new(adapter));
    let rom_path = dir.0.join("facility.gba");
    fs::write(&rom_path, &rom).expect("write rom");
    reg.dispatch(
        "project_import",
        json!({"id": "p1", "rom_path": rom_path.to_string_lossy()}),
        &ctx,
    )
    .await
    .expect("import");

    for (mask, expected_err) in [
        (0u32, "EV spread: select at least 1"),
        (0x41u32, "EV spread: contains unknown flags"),
    ] {
        let preview: ChangePreviewResponse = serde_json::from_value(
            reg.dispatch(
                "change_preview",
                json!({
                    "project_id": "p1",
                    "edits": [{
                        "schema_id": "facility_sets",
                        "entity_id": "0",
                        "fields": {"ev_spread": {"kind": "bitset", "value": mask}}
                    }]
                }),
                &ctx,
            )
            .await
            .expect("preview"),
        )
        .expect("parse preview");
        assert!(preview.records[0].after.is_none());
        assert_eq!(preview.records[0].error.as_deref(), Some(expected_err));
    }

    // 3. Adapter stage_edit refuses 0 stats and undeclared bits.
    let adapter = Gen3Adapter::from_toml(&toml).expect("reload");
    assert_eq!(
        adapter.stage_edit(
            &rom,
            &StagedEdit {
                schema_id: "facility_sets".into(),
                id: "0".into(),
                changes: BTreeMap::from([("ev_spread".into(), FieldValue::Bitset(0))]),
            },
        ),
        Err(AdapterError::ConstraintViolation {
            field: "ev_spread".into(),
            message: "select at least 1".into(),
        })
    );
    assert_eq!(
        adapter.stage_edit(
            &rom,
            &StagedEdit {
                schema_id: "facility_sets".into(),
                id: "0".into(),
                changes: BTreeMap::from([("ev_spread".into(), FieldValue::Bitset(0x41))]),
            },
        ),
        Err(AdapterError::ConstraintViolation {
            field: "ev_spread".into(),
            message: "contains unknown flags".into(),
        })
    );
}

#[test]
fn facility_round_trip_indirect_items_gap_refusal_and_locate_fields() {
    let (rom, _, toml) = synthetic_facility_fixture();
    let adapter = Gen3Adapter::from_toml(&toml).expect("load facility profile");

    // Indirect held-item table resolves indices 0..=3 -> Bell, Salve, Charm, Seed with details.
    let frontier_items = adapter
        .name_list(&rom, "frontier_items")
        .expect("frontier_items");
    assert_eq!(
        frontier_items,
        vec![
            NameEntry {
                value: 0,
                name: "Bell".into(),
                detail: Some("Items · 400".into()),
            },
            NameEntry {
                value: 1,
                name: "Salve".into(),
                detail: Some("Items · 200".into()),
            },
            NameEntry {
                value: 2,
                name: "Charm".into(),
                detail: Some("Items · 300".into()),
            },
            NameEntry {
                value: 3,
                name: "Seed".into(),
                detail: Some("Berries · 50".into()),
            },
        ]
    );

    let before = adapter
        .view_entity(&rom, "facility_sets", &"0".into())
        .expect("view set 0");
    assert_eq!(
        before.names.get("species").map(String::as_str),
        Some("Foxpup")
    );
    assert_eq!(
        before.names.get("moves").map(String::as_str),
        Some("Gust, Spark")
    );
    assert_eq!(
        before.names.get("held_item").map(String::as_str),
        Some("Bell")
    );
    assert_eq!(
        before.names.get("nature").map(String::as_str),
        Some("Calmish")
    );

    // Gap and empty moves are refused.
    assert!(adapter
        .stage_edit(
            &rom,
            &StagedEdit {
                schema_id: "facility_sets".into(),
                id: "0".into(),
                changes: BTreeMap::from([(
                    "moves".into(),
                    FieldValue::List(vec![
                        FieldValue::U16(1),
                        FieldValue::U16(0),
                        FieldValue::U16(2),
                    ]),
                )]),
            },
        )
        .is_err());
    assert!(adapter
        .stage_edit(
            &rom,
            &StagedEdit {
                schema_id: "facility_sets".into(),
                id: "0".into(),
                changes: BTreeMap::from([("moves".into(), FieldValue::List(vec![]))]),
            },
        )
        .is_err());

    // Round-trip edit all 5 fields; padding byte +13 stays 0xA5.
    let edit = StagedEdit {
        schema_id: "facility_sets".into(),
        id: "0".into(),
        changes: BTreeMap::from([
            ("species".into(), FieldValue::U16(3)),
            (
                "moves".into(),
                FieldValue::List(vec![
                    FieldValue::U16(5),
                    FieldValue::U16(4),
                    FieldValue::U16(1),
                ]),
            ),
            ("held_item".into(), FieldValue::U8(3)),
            ("ev_spread".into(), FieldValue::Bitset(0b10_0010)),
            ("nature".into(), FieldValue::U8(4)),
        ]),
    };
    let patches = adapter.stage_edit(&rom, &edit).expect("stage round-trip");
    let mut edited = rom.clone();
    apply_patches(&mut edited, &patches);
    assert_eq!(edited[FACILITY_AT + 13], 0xA5);

    let after = adapter
        .view_entity(&edited, "facility_sets", &"0".into())
        .expect("view after");
    assert_eq!(
        after.record.fields.get("species"),
        Some(&FieldValue::U16(3))
    );
    assert_eq!(
        after.record.fields.get("moves"),
        Some(&FieldValue::List(vec![
            FieldValue::U16(5),
            FieldValue::U16(4),
            FieldValue::U16(1),
        ]))
    );
    assert_eq!(
        after.record.fields.get("held_item"),
        Some(&FieldValue::U8(3))
    );
    assert_eq!(
        after.names.get("held_item").map(String::as_str),
        Some("Seed")
    );
    assert_eq!(
        after.record.fields.get("ev_spread"),
        Some(&FieldValue::Bitset(0b10_0010))
    );
    assert_eq!(after.record.fields.get("nature"), Some(&FieldValue::U8(4)));
    assert_eq!(
        find_derived(&after.derived, "ev_breakdown").value,
        "255 each (Attack, Sp. Defense)"
    );

    // Every editable byte (+0..+13) maps back to its named field.
    let edited_span = FACILITY_AT..FACILITY_AT + 13;
    let locs = adapter
        .locate_fields(&edited, std::slice::from_ref(&edited_span))
        .expect("locate");
    assert_eq!(
        locs,
        vec![
            FieldLocation {
                schema_id: "facility_sets".into(),
                id: "0".into(),
                entity_label: "#0".into(),
                field: "species".into(),
                bytes: FACILITY_AT..FACILITY_AT + 2,
                stored: true,
            },
            FieldLocation {
                schema_id: "facility_sets".into(),
                id: "0".into(),
                entity_label: "#0".into(),
                field: "moves".into(),
                bytes: FACILITY_AT + 2..FACILITY_AT + 10,
                stored: true,
            },
            FieldLocation {
                schema_id: "facility_sets".into(),
                id: "0".into(),
                entity_label: "#0".into(),
                field: "held_item".into(),
                bytes: FACILITY_AT + 10..FACILITY_AT + 11,
                stored: true,
            },
            FieldLocation {
                schema_id: "facility_sets".into(),
                id: "0".into(),
                entity_label: "#0".into(),
                field: "ev_spread".into(),
                bytes: FACILITY_AT + 11..FACILITY_AT + 12,
                stored: true,
            },
            FieldLocation {
                schema_id: "facility_sets".into(),
                id: "0".into(),
                entity_label: "#0".into(),
                field: "nature".into(),
                bytes: FACILITY_AT + 12..FACILITY_AT + 13,
                stored: true,
            },
        ]
    );
}

#[tokio::test]
async fn failed_facility_shape_check_disables_only_facility_table() {
    let (base, sha, toml) = synthetic_facility_fixture();
    let adapter = Gen3Adapter::from_toml(&toml).expect("load facility profile");
    let platform = GbaPlatformAdapter::new();
    let prov = Some(BaseProvenance {
        sha256: &sha,
        rom: &base,
    });

    type Corruption = (&'static str, fn(&mut [u8]));
    let corruptions: [Corruption; 7] = [
        ("species zero", |r| {
            r[FACILITY_AT..FACILITY_AT + 2].copy_from_slice(&0u16.to_le_bytes());
        }),
        ("move gap", |r| {
            r[FACILITY_AT + 2..FACILITY_AT + 8].copy_from_slice(&[1, 0, 0, 0, 2, 0]);
        }),
        ("move out of range", |r| {
            r[FACILITY_AT + 2..FACILITY_AT + 4].copy_from_slice(&99u16.to_le_bytes());
        }),
        ("held_item out of range", |r| r[FACILITY_AT + 10] = 9),
        ("ev_spread zero", |r| r[FACILITY_AT + 11] = 0),
        ("ev_spread reserved bit", |r| r[FACILITY_AT + 11] = 0x41),
        ("frontier_items out of range target", |r| {
            r[FRONTIER_ITEMS_AT..FRONTIER_ITEMS_AT + 2].copy_from_slice(&99u16.to_le_bytes());
        }),
    ];

    for (label, corrupt) in corruptions {
        let mut bad = base.clone();
        corrupt(&mut bad);
        let header = platform.probe_header(&bad).expect("probe bad");
        assert!(
            matches!(
                adapter.match_rom_with_base(&header, &bad, prov),
                ProfileMatch::Matched { .. }
            ),
            "{label}: must not downgrade whole ROM"
        );
        let active: Vec<String> = adapter
            .schemas_for_rom(&bad)
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(active, vec!["trainers"], "{label}");
        assert!(matches!(
            adapter.list_entities(&bad, "facility_sets"),
            Err(AdapterError::UnknownSchema(ref id)) if id == "facility_sets"
        ));
        assert!(matches!(
            adapter.read_entity(&bad, "facility_sets", &"0".into()),
            Err(AdapterError::UnknownSchema(ref id)) if id == "facility_sets"
        ));
        assert!(matches!(
            adapter.stage_edit_with_base(
                &bad,
                &StagedEdit {
                    schema_id: "facility_sets".into(),
                    id: "0".into(),
                    changes: BTreeMap::from([("nature".into(), FieldValue::U8(1))]),
                },
                prov,
            ),
            Err(AdapterError::UnknownSchema(ref id)) if id == "facility_sets"
        ));
        let facility_span = FACILITY_AT..FACILITY_AT + 13;
        assert!(adapter
            .locate_fields(&bad, std::slice::from_ref(&facility_span))
            .expect("locate")
            .is_empty());

        // Trainers stay readable and editable.
        assert!(adapter.read_entity(&bad, "trainers", &"0".into()).is_ok());
        assert!(adapter
            .stage_edit_with_base(
                &bad,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: "0".into(),
                    changes: BTreeMap::from([("party_0_lvl".into(), FieldValue::U8(20))]),
                },
                prov,
            )
            .is_ok());
    }

    // Check runtime entity_schemas omits disabled facility_sets while keeping trainers readable.
    let mut bad = base.clone();
    bad[FACILITY_AT + 12] = 99;
    bad[0xBD] = compute_header_checksum(&bad);
    let bad_sha = platform.probe_header(&bad).expect("probe bad").sha256;
    let bad_adapter = Gen3Adapter::from_toml(&facility_profile_toml(&bad_sha)).expect("bad sha");
    let dir = TempDir::new("facility-shape-runtime");
    let (reg, ctx) = build_runtime(&dir.0, Arc::new(bad_adapter));
    let rom_path = dir.0.join("bad-facility.gba");
    fs::write(&rom_path, &bad).expect("write bad");
    reg.dispatch(
        "project_import",
        json!({"id": "p1", "rom_path": rom_path.to_string_lossy()}),
        &ctx,
    )
    .await
    .expect("import");

    let schemas: EntitySchemasResponse = serde_json::from_value(
        reg.dispatch("entity_schemas", json!({"project_id": "p1"}), &ctx)
            .await
            .expect("schemas"),
    )
    .expect("parse schemas");
    assert_eq!(
        schemas
            .schemas
            .iter()
            .map(|s| s.id.as_str())
            .collect::<Vec<_>>(),
        vec!["trainers"]
    );
    assert!(reg
        .dispatch(
            "entity_get",
            json!({"project_id": "p1", "schema_id": "facility_sets", "entity_id": "0"}),
            &ctx,
        )
        .await
        .is_err());
    assert!(reg
        .dispatch(
            "entity_get",
            json!({"project_id": "p1", "schema_id": "trainers", "entity_id": "0"}),
            &ctx,
        )
        .await
        .is_ok());
}

#[test]
fn profile_validation_rejects_invalid_lookup_shape_check_and_bitset_division() {
    let (_, _, toml) = synthetic_facility_fixture();
    assert!(Gen3Adapter::from_toml(&toml).is_ok());

    for (from, to) in [
        (
            "target_list = \"items\"",
            "target_list = \"frontier_items\"",
        ),
        ("target_list = \"items\"", "target_list = \"missing\""),
        ("id_length = 2", "id_length = 3"),
        (
            "required_name_lists = [\"frontier_items\"]",
            "required_name_lists = [\"nope\"]",
        ),
        ("field = \"ev_spread\"", "field = \"nature\""),
        ("total = 510", "total = 0"),
        ("label = \"EV breakdown\"", "label = \"\""),
    ] {
        let broken = toml.replace(from, to);
        assert_ne!(broken, toml, "replacement missed: {from}");
        assert!(
            Gen3Adapter::from_toml(&broken).is_err(),
            "expected error for {from} -> {to}"
        );
    }

    // Chained lookup lists must be rejected.
    let chained = format!(
        "{toml}\n[name_lists.nested_lookup]\nlookup = {{ offset = {FRONTIER_ITEMS_AT}, stride = 2, count = 4, id_length = 2, target_list = \"frontier_items\" }}\n"
    );
    assert!(Gen3Adapter::from_toml(&chained).is_err());
}

#[test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
fn emerald_rom_verifies_facility_sets_and_ev_math_without_printing_retail_data() {
    let (rom, adapter) = retail_emerald();
    let active: Vec<String> = adapter
        .schemas_for_rom(&rom)
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert!(active.iter().any(|id| id == "facility_sets"));

    let items = adapter
        .name_list(&rom, "frontier_items")
        .expect("frontier_items");
    assert_eq!(items.len(), 63);

    let list = adapter
        .list_entities(&rom, "facility_sets")
        .expect("list facility_sets");
    assert_eq!(list.len(), 882);

    let ids: Vec<EntityId> = (0..882).map(|i| EntityId::from(i.to_string())).collect();
    let mut seen_counts = [false; 6];
    for view in adapter.view_entities(&rom, "facility_sets", &ids) {
        let view = view.expect("view");
        let Some(FieldValue::Bitset(mask)) = view.record.fields.get("ev_spread") else {
            panic!("missing ev_spread");
        };
        assert_eq!(mask & !0x3F, 0);
        let count = mask.count_ones() as usize;
        assert!((1..=6).contains(&count));
        seen_counts[count - 1] = true;
        let expected_ev = ((510u16 / count as u16) as u8).to_string();
        let ev = find_derived(&view.derived, "ev_breakdown");
        assert_eq!(ev.items.len(), count);
        assert!(ev
            .items
            .iter()
            .all(|i| i.detail.as_deref() == Some(expected_ev.as_str())));
    }
    assert!(seen_counts.iter().any(|&seen| seen));
}
