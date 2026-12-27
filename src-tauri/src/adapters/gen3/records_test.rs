use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;

use serde_json::json;

use crate::adapters::gba_platform::{GbaPlatformAdapter, DEFAULT_FREE_SPACE_GUARD_BYTES};
use crate::adapters::gen3_engine::tests::retail_emerald;
use crate::adapters::gen3_engine::{encode_gen3_text, Gen3Adapter, GBA_ROM_BASE_ADDR};
use crate::homebrew_fixture::compute_header_checksum;
use crate::runtime::entities::tests::{build_runtime, TempDir};
use crate::runtime::entities::EntitySchemasResponse;
use crate::runtime::preview::ChangePreviewResponse;
use crate::sdk::{
    AdapterError, BaseProvenance, BytePatch, EntityId, FieldLocation, FieldValue, GameAdapter,
    PlatformAdapter, ProfileMatch, StagedEdit,
};

const ROM_SIZE: usize = 0x1800;
const TRAINERS_AT: usize = 0x0200;
const TRAINER_PARTY_AT: usize = 0x0300;
const SPECIES_AT: usize = 0x0400;
const MOVES_AT: usize = 0x0500;
const ITEMS_AT: usize = 0x0600;
const LEARNSETS_PTR_AT: usize = 0x0700;
const LEARNSET_DATA_AT: usize = 0x0740;
const SPECIES_NAMES_AT: usize = 0x0800;
const TYPE_NAMES_AT: usize = 0x0860;
const MOVE_NAMES_AT: usize = 0x08A0;
const ABILITY_NAMES_AT: usize = 0x0940;
const FREE_START: usize = 0x1400;
const FREE_END: usize = 0x1800;

fn write_names(rom: &mut [u8], at: usize, stride: usize, names: &[&str]) {
    for (i, name) in names.iter().enumerate() {
        let start = at + i * stride;
        let encoded = encode_gen3_text(name, stride).expect("encode name");
        rom[start..start + stride].copy_from_slice(&encoded);
    }
}

fn pack_learnset(level: u8, move_id: u16) -> u16 {
    (u16::from(level) << 9) | (move_id & 0x01FF)
}

fn write_learnset(rom: &mut [u8], at: usize, entries: &[(u8, u16)]) {
    for (i, &(level, move_id)) in entries.iter().enumerate() {
        rom[at + i * 2..at + i * 2 + 2]
            .copy_from_slice(&pack_learnset(level, move_id).to_le_bytes());
    }
    let term_at = at + entries.len() * 2;
    rom[term_at..term_at + 2].copy_from_slice(&0xFFFFu16.to_le_bytes());
}

fn apply_patches(rom: &[u8], patches: &[BytePatch]) -> Vec<u8> {
    let mut out = rom.to_vec();
    for patch in patches {
        out[patch.offset..patch.offset + patch.bytes.len()].copy_from_slice(&patch.bytes);
    }
    out
}

fn base_prov<'a>(rom: &'a [u8], sha256: &'a str) -> BaseProvenance<'a> {
    BaseProvenance { sha256, rom }
}

fn records_profile_toml(sha256: &str, include_free_space: bool) -> String {
    let free_space = if include_free_space {
        format!(
            "[[free_space]]\nstart = {FREE_START}\nend = {FREE_END}\nfill_byte = 0xFF\nguard_bytes = {DEFAULT_FREE_SPACE_GUARD_BYTES}\n"
        )
    } else {
        String::new()
    };
    format!(
        r#"
id = "synthetic-records"
title = "Synthetic Records Game"
game_code = "BPEE"
base_sha256 = "{sha256}"

[signatures]
rom_size = {ROM_SIZE}
checks = [
  {{ name = "gba_game_code", offset = 0xAC, expected_hex = "42504545" }},
  {{ name = "gba_fixed_value", offset = 0xB2, expected_hex = "96" }},
]

{free_space}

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

[tables.species]
label = "Species"
offset = {SPECIES_AT}
record_size = 28
count = 4
label_name_list = "species"
fields = [
  {{ name = "base_hp", label = "Base HP", kind = "u8", offset = 0, length = 1, group = "Stats" }},
  {{ name = "base_atk", label = "Base Atk", kind = "u8", offset = 1, length = 1, group = "Stats" }},
  {{ name = "base_def", label = "Base Def", kind = "u8", offset = 2, length = 1, group = "Stats" }},
  {{ name = "base_spd", label = "Base Speed", kind = "u8", offset = 3, length = 1, group = "Stats" }},
  {{ name = "base_spa", label = "Base SpA", kind = "u8", offset = 4, length = 1, group = "Stats" }},
  {{ name = "base_spdef", label = "Base SpD", kind = "u8", offset = 5, length = 1, group = "Stats" }},
  {{ name = "type_1", label = "Type 1", kind = "u8", offset = 6, length = 1, max = 3, names = "types", group = "Traits" }},
  {{ name = "type_2", label = "Type 2", kind = "u8", offset = 7, length = 1, max = 3, names = "types", group = "Traits" }},
  {{ name = "catch_rate", label = "Catch rate", kind = "u8", offset = 8, length = 1, group = "Traits" }},
  {{ name = "exp_yield", label = "Exp yield", kind = "u8", offset = 9, length = 1, group = "Traits" }},
  {{ name = "ev_hp", label = "EV HP", kind = "u8", offset = 10, length = 2, bits = [0, 2], max = 3, group = "EV yield" }},
  {{ name = "ev_atk", label = "EV Atk", kind = "u8", offset = 10, length = 2, bits = [2, 2], max = 3, group = "EV yield" }},
  {{ name = "ev_def", label = "EV Def", kind = "u8", offset = 10, length = 2, bits = [4, 2], max = 3, group = "EV yield" }},
  {{ name = "ev_spd", label = "EV Speed", kind = "u8", offset = 10, length = 2, bits = [6, 2], max = 3, group = "EV yield" }},
  {{ name = "ev_spa", label = "EV SpA", kind = "u8", offset = 10, length = 2, bits = [8, 2], max = 3, group = "EV yield" }},
  {{ name = "ev_spdef", label = "EV SpD", kind = "u8", offset = 10, length = 2, bits = [10, 2], max = 3, group = "EV yield" }},
  {{ name = "item_common", label = "Common item", kind = "u16", offset = 12, length = 2, max = 3, names = "items", group = "Wild items" }},
  {{ name = "item_rare", label = "Rare item", kind = "u16", offset = 14, length = 2, max = 3, names = "items", group = "Wild items" }},
  {{ name = "gender_ratio", label = "Gender ratio", kind = "u8", offset = 16, length = 1, group = "Traits" }},
  {{ name = "growth_rate", label = "Growth rate", kind = "u8", offset = 19, length = 1, max = 5, names = "growth_rates", group = "Traits" }},
  {{ name = "ability_1", label = "Ability 1", kind = "u8", offset = 22, length = 1, max = 3, names = "abilities", group = "Traits" }},
  {{ name = "ability_2", label = "Ability 2", kind = "u8", offset = 23, length = 1, max = 3, names = "abilities", group = "Traits" }},
]

[tables.species.shape_check]
check_fields = true
required_name_lists = ["species", "types", "items", "abilities"]

[tables.moves]
label = "Moves"
offset = {MOVES_AT}
record_size = 12
count = 5
label_name_list = "moves"
fields = [
  {{ name = "effect", label = "Effect", kind = "u8", offset = 0, length = 1, group = "Move" }},
  {{ name = "power", label = "Power", kind = "u8", offset = 1, length = 1, group = "Move" }},
  {{ name = "move_type", label = "Type", kind = "u8", offset = 2, length = 1, max = 3, names = "types", group = "Move" }},
  {{ name = "accuracy", label = "Accuracy", kind = "u8", offset = 3, length = 1, max = 100, group = "Move" }},
  {{ name = "pp", label = "PP", kind = "u8", offset = 4, length = 1, group = "Move" }},
  {{ name = "effect_chance", label = "Effect chance", kind = "u8", offset = 5, length = 1, max = 100, group = "Move" }},
  {{ name = "target", label = "Target", kind = "bitset", offset = 6, length = 1, group = "Move", flags = [
    {{ bit = 0, label = "OptA" }},
    {{ bit = 1, label = "OptB" }},
    {{ bit = 2, label = "OptC" }},
    {{ bit = 3, label = "OptD" }},
    {{ bit = 4, label = "OptE" }},
    {{ bit = 5, label = "OptF" }},
    {{ bit = 6, label = "OptG" }},
  ] }},
  {{ name = "priority", label = "Priority", kind = "i8", offset = 7, length = 1, min = -7, max = 7, group = "Move" }},
  {{ name = "flags", label = "Flags", kind = "bitset", offset = 8, length = 1, group = "Move", flags = [
    {{ bit = 0, label = "FlagA" }},
    {{ bit = 1, label = "FlagB" }},
    {{ bit = 2, label = "FlagC" }},
    {{ bit = 3, label = "FlagD" }},
    {{ bit = 4, label = "FlagE" }},
    {{ bit = 5, label = "FlagF" }},
  ] }},
]

[tables.moves.shape_check]
check_fields = true
required_name_lists = ["moves", "types"]

[tables.items]
label = "Items"
offset = {ITEMS_AT}
record_size = 44
count = 4
label_name_list = "items"
fields = [
  {{ name = "item_id", label = "Item ID", kind = "u16", offset = 14, length = 2, readonly = true, technical = true, group = "Item" }},
  {{ name = "price", label = "Price", kind = "u16", offset = 16, length = 2, group = "Item" }},
  {{ name = "hold_effect", label = "Hold effect", kind = "u8", offset = 18, length = 1, group = "Item" }},
  {{ name = "hold_effect_param", label = "Hold param", kind = "u8", offset = 19, length = 1, group = "Item" }},
  {{ name = "description_ptr", label = "Description pointer", kind = "gba_ptr", offset = 20, length = 4, readonly = true, technical = true, group = "Item" }},
  {{ name = "pocket", label = "Pocket", kind = "u8", offset = 26, length = 1, max = 5, names = "item_pockets", group = "Item" }},
  {{ name = "field_use_func", label = "Field use pointer", kind = "gba_ptr", offset = 28, length = 4, readonly = true, technical = true, group = "Item" }},
  {{ name = "battle_use_func", label = "Battle use pointer", kind = "gba_ptr", offset = 36, length = 4, readonly = true, technical = true, group = "Item" }},
]

[tables.items.shape_check]
check_fields = true
required_name_lists = ["items", "item_pockets"]

[tables.learnsets]
label = "Learnsets"
offset = {LEARNSETS_PTR_AT}
record_size = 4
count = 4
label_name_list = "species"
fields = [
  {{ name = "learnset_ptr", label = "Learnset pointer", kind = "gba_ptr", offset = 0, length = 4, readonly = true, technical = true }},
]

[tables.learnsets.members]
prefix = "entry"
label = "Learnset"
item_label = "Move"
ptr_field = "learnset_ptr"
terminator_u16 = 0xFFFF
min_count = 0
max_count = 20
groups = ["Move"]
layouts = [{{ flags_value = 0, stride = 2, fields = {{ move = 0, level = 0 }} }}]
fields = [
  {{ name = "move", label = "Entry {{slot}} move", short_label = "Move", member_group = "Move", kind = "u16", length = 2, bits = [0, 9], min = 1, max = 4, names = "moves" }},
  {{ name = "level", label = "Entry {{slot}} level", short_label = "Level", member_group = "Move", kind = "u8", length = 2, bits = [9, 7], min = 1, max = 100 }},
]

[tables.learnsets.shape_check]
check_fields = true
required_name_lists = ["species", "moves"]

[name_lists.species]
table = {{ offset = {SPECIES_NAMES_AT}, stride = 11, count = 4 }}
title_case = true

[name_lists.types]
table = {{ offset = {TYPE_NAMES_AT}, stride = 7, count = 4 }}
title_case = true

[name_lists.moves]
table = {{ offset = {MOVE_NAMES_AT}, stride = 13, count = 5 }}
title_case = true

[name_lists.abilities]
table = {{ offset = {ABILITY_NAMES_AT}, stride = 13, count = 4 }}
title_case = true

[name_lists.item_pockets]
labels = ["", "Items", "Balls", "Disks", "Seeds", "Keys"]

[name_lists.growth_rates]
labels = ["RateA", "RateB", "RateC", "RateD", "RateE", "RateF"]

[name_lists.items]
table = {{ offset = {ITEMS_AT}, stride = 44, count = 4, text_len = 14 }}
title_case = true
zero_name = "None"
"#
    )
}

fn synthetic_records_fixture() -> (Vec<u8>, String, String) {
    let mut rom = vec![0xFFu8; ROM_SIZE];
    rom[..0xC0].fill(0);
    rom[0xA0..0xB3].copy_from_slice(b"SYNTH GAME  BPEE01\x96");

    // Trainer 0: 1 party member pointing at TRAINER_PARTY_AT.
    rom[TRAINERS_AT..TRAINERS_AT + 40].fill(0);
    rom[TRAINERS_AT + 4..TRAINERS_AT + 16]
        .copy_from_slice(&encode_gen3_text("REX", 12).expect("name"));
    rom[TRAINERS_AT + 32] = 1;
    let party_ptr = GBA_ROM_BASE_ADDR + TRAINER_PARTY_AT as u32;
    rom[TRAINERS_AT + 36..TRAINERS_AT + 40].copy_from_slice(&party_ptr.to_le_bytes());
    rom[TRAINER_PARTY_AT..TRAINER_PARTY_AT + 8].fill(0);
    rom[TRAINER_PARTY_AT + 2] = 10;
    rom[TRAINER_PARTY_AT + 4..TRAINER_PARTY_AT + 6].copy_from_slice(&1u16.to_le_bytes());

    // Species (4 x 28 bytes).
    rom[SPECIES_AT..SPECIES_AT + 4 * 28].fill(0);
    let sp1 = SPECIES_AT + 28;
    rom[sp1..sp1 + 6].copy_from_slice(&[11, 22, 33, 44, 55, 66]);
    rom[sp1 + 6] = 1;
    rom[sp1 + 7] = 2;
    rom[sp1 + 8] = 77;
    rom[sp1 + 9] = 88;
    let ev_word: u16 = 2 | (1 << 8);
    rom[sp1 + 10..sp1 + 12].copy_from_slice(&ev_word.to_le_bytes());
    rom[sp1 + 12..sp1 + 14].copy_from_slice(&1u16.to_le_bytes());
    rom[sp1 + 14..sp1 + 16].copy_from_slice(&2u16.to_le_bytes());
    rom[sp1 + 16] = 100;
    rom[sp1 + 19] = 2;
    rom[sp1 + 22] = 1;
    rom[sp1 + 23] = 2;

    // Moves (5 x 12 bytes).
    rom[MOVES_AT..MOVES_AT + 5 * 12].fill(0);
    let mv1 = MOVES_AT + 12;
    rom[mv1] = 7;
    rom[mv1 + 1] = 42;
    rom[mv1 + 2] = 1;
    rom[mv1 + 3] = 80;
    rom[mv1 + 4] = 17;
    rom[mv1 + 5] = 13;
    rom[mv1 + 6] = 0x08;
    rom[mv1 + 7] = (-2i8) as u8;
    rom[mv1 + 8] = 0b0011_0011;

    // Items (4 x 44 bytes).
    rom[ITEMS_AT..ITEMS_AT + 4 * 44].fill(0);
    for (i, (name, price, pocket)) in [
        ("NONE", 0u16, 0u8),
        ("SALVE", 200, 1),
        ("SEED", 50, 4),
        ("BELL", 400, 1),
    ]
    .into_iter()
    .enumerate()
    {
        let at = ITEMS_AT + i * 44;
        rom[at..at + 14].copy_from_slice(&encode_gen3_text(name, 14).expect("item"));
        rom[at + 14..at + 16].copy_from_slice(&(i as u16).to_le_bytes());
        rom[at + 16..at + 18].copy_from_slice(&price.to_le_bytes());
        rom[at + 18] = if i == 0 { 0 } else { 5 };
        rom[at + 19] = if i == 0 { 0 } else { 10 };
        let desc_ptr = if i == 0 {
            0u32
        } else {
            GBA_ROM_BASE_ADDR + 0x0A00
        };
        let field_fn = if i == 1 {
            GBA_ROM_BASE_ADDR + 0x0A21
        } else {
            0
        };
        let battle_fn = if i == 1 {
            GBA_ROM_BASE_ADDR + 0x0A41
        } else {
            0
        };
        rom[at + 20..at + 24].copy_from_slice(&desc_ptr.to_le_bytes());
        rom[at + 26] = pocket;
        rom[at + 28..at + 32].copy_from_slice(&field_fn.to_le_bytes());
        rom[at + 36..at + 40].copy_from_slice(&battle_fn.to_le_bytes());
    }

    // Learnsets: sp0 = empty, sp1 = 3 entries (unique), sp2 & sp3 share 2 entries.
    let ls0_off = LEARNSET_DATA_AT;
    let ls1_off = LEARNSET_DATA_AT + 4;
    let ls_shared_off = LEARNSET_DATA_AT + 16;
    write_learnset(&mut rom, ls0_off, &[]);
    write_learnset(&mut rom, ls1_off, &[(1, 1), (7, 2), (12, 3)]);
    write_learnset(&mut rom, ls_shared_off, &[(1, 1), (5, 4)]);
    for (sp, off) in [
        (0, ls0_off),
        (1, ls1_off),
        (2, ls_shared_off),
        (3, ls_shared_off),
    ] {
        let ptr = GBA_ROM_BASE_ADDR + off as u32;
        rom[LEARNSETS_PTR_AT + sp * 4..LEARNSETS_PTR_AT + sp * 4 + 4]
            .copy_from_slice(&ptr.to_le_bytes());
    }

    // Name tables.
    write_names(
        &mut rom,
        SPECIES_NAMES_AT,
        11,
        &["NONE", "FOXPUP", "CRAB", "MOLE"],
    );
    write_names(
        &mut rom,
        TYPE_NAMES_AT,
        7,
        &["NORM", "GALE", "MOSS", "SPARK"],
    );
    write_names(
        &mut rom,
        MOVE_NAMES_AT,
        13,
        &["-", "GUST", "PEBBLE", "DASH", "WARD"],
    );
    write_names(
        &mut rom,
        ABILITY_NAMES_AT,
        13,
        &["NONE", "BREEZE", "SHELL", "FOCUS"],
    );

    rom[0xBD] = compute_header_checksum(&rom);
    let sha = GbaPlatformAdapter::new()
        .probe_header(&rom)
        .expect("probe")
        .sha256;
    let toml = records_profile_toml(&sha, true);
    (rom, sha, toml)
}

#[tokio::test]
async fn species_moves_items_round_trip_refuse_code_pointers_and_locate_every_byte() {
    let (rom, sha, toml) = synthetic_records_fixture();
    let adapter = Gen3Adapter::from_toml(&toml).expect("load records profile");
    let prov = Some(base_prov(&rom, &sha));

    assert_eq!(
        adapter
            .list_entities(&rom, "species")
            .expect("list species")[1]
            .label,
        "Foxpup"
    );
    assert_eq!(
        adapter.list_entities(&rom, "moves").expect("list moves")[1].label,
        "Gust"
    );
    assert_eq!(
        adapter.list_entities(&rom, "items").expect("list items")[1].label,
        "Salve"
    );

    // Species edit merges all packed EV yield bits into one contiguous patch.
    let sp_edit = StagedEdit {
        schema_id: "species".into(),
        id: "1".into(),
        changes: BTreeMap::from([
            ("base_hp".into(), FieldValue::U8(21)),
            ("base_atk".into(), FieldValue::U8(32)),
            ("base_def".into(), FieldValue::U8(43)),
            ("base_spd".into(), FieldValue::U8(54)),
            ("base_spa".into(), FieldValue::U8(65)),
            ("base_spdef".into(), FieldValue::U8(76)),
            ("type_1".into(), FieldValue::U8(2)),
            ("type_2".into(), FieldValue::U8(3)),
            ("catch_rate".into(), FieldValue::U8(51)),
            ("exp_yield".into(), FieldValue::U8(99)),
            ("ev_hp".into(), FieldValue::U8(1)),
            ("ev_atk".into(), FieldValue::U8(2)),
            ("ev_def".into(), FieldValue::U8(3)),
            ("ev_spd".into(), FieldValue::U8(1)),
            ("ev_spa".into(), FieldValue::U8(2)),
            ("ev_spdef".into(), FieldValue::U8(3)),
            ("item_common".into(), FieldValue::U16(2)),
            ("item_rare".into(), FieldValue::U16(3)),
            ("gender_ratio".into(), FieldValue::U8(42)),
            ("growth_rate".into(), FieldValue::U8(5)),
            ("ability_1".into(), FieldValue::U8(3)),
            ("ability_2".into(), FieldValue::U8(1)),
        ]),
    };
    let sp_patches = adapter
        .stage_edit_with_base(&rom, &sp_edit, prov)
        .expect("stage species");
    let sp_at = SPECIES_AT + 28;
    let ev_patches: Vec<_> = sp_patches
        .iter()
        .filter(|p| p.offset >= sp_at + 10 && p.offset < sp_at + 12)
        .collect();
    assert_eq!(ev_patches.len(), 1);
    assert_eq!(ev_patches[0].bytes.len(), 2);
    let sp_rom = apply_patches(&rom, &sp_patches);
    let sp_view = adapter
        .view_entity(&sp_rom, "species", &"1".into())
        .expect("view species");
    assert_eq!(
        sp_view.names.get("growth_rate").map(String::as_str),
        Some("RateF")
    );
    assert_eq!(
        sp_view.names.get("type_1").map(String::as_str),
        Some("Moss")
    );
    let sp_locs = adapter
        .locate_fields(
            &sp_rom,
            &sp_patches
                .iter()
                .map(|p| p.offset..p.offset + p.bytes.len())
                .collect::<Vec<_>>(),
        )
        .expect("locate species");
    for field in sp_edit.changes.keys() {
        assert!(
            sp_locs
                .iter()
                .any(|l| l.schema_id == "species" && l.field == *field),
            "missing species locate hit for {field}"
        );
    }

    // Moves edit covers signed i8 priority, target bitset, and flags bitset.
    let mv_edit = StagedEdit {
        schema_id: "moves".into(),
        id: "1".into(),
        changes: BTreeMap::from([
            ("effect".into(), FieldValue::U8(9)),
            ("power".into(), FieldValue::U8(75)),
            ("move_type".into(), FieldValue::U8(3)),
            ("accuracy".into(), FieldValue::U8(85)),
            ("pp".into(), FieldValue::U8(15)),
            ("effect_chance".into(), FieldValue::U8(30)),
            ("target".into(), FieldValue::Bitset(0x10)),
            ("priority".into(), FieldValue::I8(-6)),
            ("flags".into(), FieldValue::Bitset(0x2F)),
        ]),
    };
    let mv_patches = adapter
        .stage_edit_with_base(&rom, &mv_edit, prov)
        .expect("stage move");
    let mv_rom = apply_patches(&rom, &mv_patches);
    let mv_rec = adapter
        .read_entity(&mv_rom, "moves", &"1".into())
        .expect("read move");
    assert_eq!(mv_rec.fields.get("priority"), Some(&FieldValue::I8(-6)));
    assert_eq!(mv_rec.fields.get("target"), Some(&FieldValue::Bitset(0x10)));
    assert_eq!(mv_rec.fields.get("flags"), Some(&FieldValue::Bitset(0x2F)));
    let mv_span = MOVES_AT + 12..MOVES_AT + 21;
    let mv_locs = adapter
        .locate_fields(&mv_rom, std::slice::from_ref(&mv_span))
        .expect("locate moves");
    for field in mv_edit.changes.keys() {
        assert!(
            mv_locs
                .iter()
                .any(|l| l.schema_id == "moves" && l.field == *field),
            "missing move locate hit for {field}"
        );
    }

    // Items edit works for data fields and refuses readonly code/description/id pointers.
    let item_edit = StagedEdit {
        schema_id: "items".into(),
        id: "1".into(),
        changes: BTreeMap::from([
            ("price".into(), FieldValue::U16(350)),
            ("hold_effect".into(), FieldValue::U8(12)),
            ("hold_effect_param".into(), FieldValue::U8(20)),
            ("pocket".into(), FieldValue::U8(2)),
        ]),
    };
    let item_patches = adapter
        .stage_edit_with_base(&rom, &item_edit, prov)
        .expect("stage item");
    let item_rom = apply_patches(&rom, &item_patches);
    let item_span = ITEMS_AT + 44 + 16..ITEMS_AT + 44 + 27;
    let item_locs = adapter
        .locate_fields(&item_rom, std::slice::from_ref(&item_span))
        .expect("locate items");
    for field in item_edit.changes.keys() {
        assert!(
            item_locs
                .iter()
                .any(|l| l.schema_id == "items" && l.field == *field),
            "missing item locate hit for {field}"
        );
    }

    let items_schema = adapter
        .schemas()
        .iter()
        .find(|s| s.id == "items")
        .expect("items schema");
    for ro in [
        "item_id",
        "description_ptr",
        "field_use_func",
        "battle_use_func",
    ] {
        let fd = items_schema.fields.iter().find(|f| f.name == ro).expect(ro);
        assert!(fd.constraints.readonly && fd.display.technical, "{ro}");
        let val = if ro == "item_id" {
            FieldValue::U16(9)
        } else {
            FieldValue::Pointer(GBA_ROM_BASE_ADDR + 0x0A80)
        };
        assert!(matches!(
            adapter.stage_edit_with_base(
                &rom,
                &StagedEdit {
                    schema_id: "items".into(),
                    id: "1".into(),
                    changes: BTreeMap::from([(ro.into(), val)]),
                },
                prov,
            ),
            Err(AdapterError::ConstraintViolation { ref field, .. }) if field == ro
        ));
    }
}

#[tokio::test]
async fn learnsets_support_in_place_shrink_growth_shared_copy_and_refuse_invalid_spans() {
    let (rom, sha, toml) = synthetic_records_fixture();
    let adapter = Gen3Adapter::from_toml(&toml).expect("load records profile");
    let prov = Some(base_prov(&rom, &sha));
    let platform = GbaPlatformAdapter::new();

    // 1. In-place edit merging move + level into one 2-byte patch.
    let edit_in_place = StagedEdit {
        schema_id: "learnsets".into(),
        id: "1".into(),
        changes: BTreeMap::from([
            ("entry_0_move".into(), FieldValue::U16(4)),
            ("entry_0_level".into(), FieldValue::U8(3)),
        ]),
    };
    let in_place_patches = adapter
        .stage_edit_with_base(&rom, &edit_in_place, prov)
        .expect("in-place edit");
    assert_eq!(in_place_patches.len(), 1);
    assert_eq!(in_place_patches[0].bytes.len(), 2);
    let in_place_rom = apply_patches(&rom, &in_place_patches);
    let rec = adapter
        .read_entity(&in_place_rom, "learnsets", &"1".into())
        .expect("read");
    assert_eq!(rec.fields.get("entry_0_move"), Some(&FieldValue::U16(4)));
    assert_eq!(rec.fields.get("entry_0_level"), Some(&FieldValue::U8(3)));

    // 2. In-place shrink writes 0xFFFF terminator without repointing.
    let shrink = StagedEdit {
        schema_id: "learnsets".into(),
        id: "1".into(),
        changes: BTreeMap::from([(
            "entry_order".into(),
            FieldValue::List(vec![FieldValue::U8(0), FieldValue::U8(2)]),
        )]),
    };
    let shrink_patches = adapter
        .stage_edit_with_base(&rom, &shrink, prov)
        .expect("shrink");
    let shrunk_rom = apply_patches(&rom, &shrink_patches);
    let shrunk_ptr = u32::from_le_bytes(
        shrunk_rom[LEARNSETS_PTR_AT + 4..LEARNSETS_PTR_AT + 8]
            .try_into()
            .expect("ptr"),
    );
    assert_eq!(
        shrunk_ptr,
        GBA_ROM_BASE_ADDR + (LEARNSET_DATA_AT + 4) as u32
    );
    assert_eq!(
        &shrunk_rom[LEARNSET_DATA_AT + 8..LEARNSET_DATA_AT + 10],
        &0xFFFFu16.to_le_bytes()
    );
    let header = platform.probe_header(&shrunk_rom).expect("probe");
    assert!(matches!(
        adapter.match_rom_with_base(&header, &shrunk_rom, prov),
        ProfileMatch::Matched { .. }
    ));

    // 3. Growing unshared learnset repoints into [[free_space]] including 2-byte terminator.
    let grow = StagedEdit {
        schema_id: "learnsets".into(),
        id: "1".into(),
        changes: BTreeMap::from([
            (
                "entry_order".into(),
                FieldValue::List(vec![
                    FieldValue::U8(0),
                    FieldValue::U8(1),
                    FieldValue::U8(2),
                    FieldValue::U8(255),
                ]),
            ),
            ("entry_3_move".into(), FieldValue::U16(4)),
            ("entry_3_level".into(), FieldValue::U8(25)),
        ]),
    };
    let grow_patches = adapter
        .stage_edit_with_base(&rom, &grow, prov)
        .expect("grow");
    let grown_rom = apply_patches(&rom, &grow_patches);
    let grown_ptr = u32::from_le_bytes(
        grown_rom[LEARNSETS_PTR_AT + 4..LEARNSETS_PTR_AT + 8]
            .try_into()
            .expect("ptr"),
    );
    let grown_off = (grown_ptr - GBA_ROM_BASE_ADDR) as usize;
    assert!((FREE_START..FREE_END).contains(&grown_off));
    assert_eq!(
        &grown_rom[grown_off + 8..grown_off + 10],
        &0xFFFFu16.to_le_bytes()
    );
    let header = platform.probe_header(&grown_rom).expect("probe");
    assert!(matches!(
        adapter.match_rom_with_base(&header, &grown_rom, prov),
        ProfileMatch::Matched { .. }
    ));

    // locate_fields maps repointed pointer, entries, and trailing terminator bytes.
    let locs = adapter
        .locate_fields(
            &grown_rom,
            &[
                LEARNSETS_PTR_AT + 4..LEARNSETS_PTR_AT + 8,
                grown_off..grown_off + 10,
            ],
        )
        .expect("locate grown");
    assert!(locs
        .iter()
        .any(|l| l.field == "learnset_ptr"
            && l.bytes == (LEARNSETS_PTR_AT + 4..LEARNSETS_PTR_AT + 8)));
    assert!(locs
        .iter()
        .any(|l| l.field == "entry_3_move" && l.bytes == (grown_off + 6..grown_off + 8)));
    assert!(locs
        .iter()
        .any(|l| l.bytes == (grown_off + 8..grown_off + 10)));

    // 4. Cross-table provenance ledger catches overlap on trailing 2-byte terminator.
    let mut overlap_rom = grown_rom.clone();
    let party_overlap_off = grown_off + 8; // overlaps only the 0xFFFF terminator!
    overlap_rom[party_overlap_off..party_overlap_off + 8].fill(0);
    overlap_rom[party_overlap_off..party_overlap_off + 2].copy_from_slice(&0xFFFFu16.to_le_bytes());
    overlap_rom[party_overlap_off + 2] = 10;
    overlap_rom[party_overlap_off + 4..party_overlap_off + 6].copy_from_slice(&1u16.to_le_bytes());
    let overlap_ptr = GBA_ROM_BASE_ADDR + party_overlap_off as u32;
    overlap_rom[TRAINERS_AT + 36..TRAINERS_AT + 40].copy_from_slice(&overlap_ptr.to_le_bytes());
    let bad_header = platform.probe_header(&overlap_rom).expect("probe overlap");
    assert!(matches!(
        adapter.match_rom_with_base(&bad_header, &overlap_rom, prov),
        ProfileMatch::DowngradedToLayer1 { .. }
    ));

    // 5. Mutating a shared learnset pointer copies only the edited species and leaves the peer untouched.
    let shared_edit = StagedEdit {
        schema_id: "learnsets".into(),
        id: "2".into(),
        changes: BTreeMap::from([("entry_0_move".into(), FieldValue::U16(3))]),
    };
    let shared_patches = adapter
        .stage_edit_with_base(&rom, &shared_edit, prov)
        .expect("shared copy");
    let shared_rom = apply_patches(&rom, &shared_patches);
    let ptr2 = u32::from_le_bytes(
        shared_rom[LEARNSETS_PTR_AT + 8..LEARNSETS_PTR_AT + 12]
            .try_into()
            .expect("ptr2"),
    );
    let ptr3 = u32::from_le_bytes(
        shared_rom[LEARNSETS_PTR_AT + 12..LEARNSETS_PTR_AT + 16]
            .try_into()
            .expect("ptr3"),
    );
    assert_ne!(ptr2, ptr3);
    assert_eq!(ptr3, GBA_ROM_BASE_ADDR + (LEARNSET_DATA_AT + 16) as u32);
    let before2 = adapter
        .read_entity(&rom, "learnsets", &"2".into())
        .expect("b2");
    let after2 = adapter
        .read_entity(&shared_rom, "learnsets", &"2".into())
        .expect("a2");
    let after3 = adapter
        .read_entity(&shared_rom, "learnsets", &"3".into())
        .expect("a3");
    assert_eq!(after2.fields.get("entry_0_move"), Some(&FieldValue::U16(3)));
    assert_eq!(after3.fields.get("entry_0_move"), Some(&FieldValue::U16(1)));
    assert!(!adapter.notes(&rom, &before2, &after2).is_empty());

    // 6. Growing an empty 0-entry learnset works in both adapter and runtime preview.
    let dir = TempDir::new("learnsets-empty-grow");
    let (reg, ctx) = build_runtime(
        &dir.0,
        Arc::new(Gen3Adapter::from_toml(&toml).expect("reload")),
    );
    let rom_path = dir.0.join("records.gba");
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
                    "schema_id": "learnsets",
                    "entity_id": "0",
                    "fields": {
                        "entry_order": {"kind": "list", "value": [{"kind": "u8", "value": 255}]},
                        "entry_0_move": {"kind": "u16", "value": 2},
                        "entry_0_level": {"kind": "u8", "value": 1}
                    }
                }]
            }),
            &ctx,
        )
        .await
        .expect("preview"),
    )
    .expect("parse preview");
    assert_eq!(preview.records[0].error, None);
    let after0 = preview.records[0].after.as_ref().expect("after0");
    assert_eq!(
        after0.record.fields.get("entry_0_move"),
        Some(&FieldValue::U16(2))
    );

    // 7. Limit refusals: level 0/101, move 0/past max, count > 20, no free space.
    for (field, val) in [
        ("entry_0_level", FieldValue::U8(0)),
        ("entry_0_level", FieldValue::U8(101)),
        ("entry_0_move", FieldValue::U16(0)),
        ("entry_0_move", FieldValue::U16(5)),
        (
            "entry_order",
            FieldValue::List(vec![FieldValue::U8(255); 21]),
        ),
    ] {
        assert!(
            adapter
                .stage_edit_with_base(
                    &rom,
                    &StagedEdit {
                        schema_id: "learnsets".into(),
                        id: "1".into(),
                        changes: BTreeMap::from([(field.into(), val)]),
                    },
                    prov,
                )
                .is_err(),
            "expected refusal for {field}"
        );
    }

    let no_fs_toml = records_profile_toml(&sha, false);
    let no_fs_adapter = Gen3Adapter::from_toml(&no_fs_toml).expect("no free space profile");
    assert!(no_fs_adapter
        .stage_edit_with_base(&rom, &grow, prov)
        .is_err());

    let mut full_rom = rom.clone();
    full_rom[FREE_START..FREE_END].fill(0x00);
    full_rom[0xBD] = compute_header_checksum(&full_rom);
    let full_sha = GbaPlatformAdapter::new()
        .probe_header(&full_rom)
        .expect("probe full")
        .sha256;
    let full_adapter =
        Gen3Adapter::from_toml(&records_profile_toml(&full_sha, true)).expect("full adapter");
    assert!(full_adapter
        .stage_edit_with_base(&full_rom, &grow, Some(base_prov(&full_rom, &full_sha)))
        .is_err());
}

#[tokio::test]
async fn per_table_shape_checks_isolate_each_table_and_view_entities_rejects_disabled() {
    let (base, sha, toml) = synthetic_records_fixture();
    let adapter = Gen3Adapter::from_toml(&toml).expect("load records profile");
    let platform = GbaPlatformAdapter::new();
    let prov = Some(base_prov(&base, &sha));

    type Case = (&'static str, &'static str, fn(&mut [u8]));
    let cases: [Case; 7] = [
        ("species", "bad type", |r| r[SPECIES_AT + 28 + 6] = 99),
        ("moves", "bad priority", |r| r[MOVES_AT + 12 + 7] = 9),
        ("moves", "bad flag bit", |r| r[MOVES_AT + 12 + 8] = 0x80),
        ("items", "bad func ptr", |r| {
            r[ITEMS_AT + 44 + 28..ITEMS_AT + 44 + 32]
                .copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
        }),
        ("items", "bad pocket", |r| r[ITEMS_AT + 44 + 26] = 9),
        ("learnsets", "unaligned ptr", |r| {
            let odd = GBA_ROM_BASE_ADDR + (LEARNSET_DATA_AT + 5) as u32;
            r[LEARNSETS_PTR_AT + 4..LEARNSETS_PTR_AT + 8].copy_from_slice(&odd.to_le_bytes());
        }),
        ("learnsets", "missing terminator", |r| {
            r[LEARNSET_DATA_AT + 4..LEARNSET_DATA_AT + 48].fill(0x01);
        }),
    ];

    for (disabled, label, corrupt) in cases {
        let mut bad = base.clone();
        corrupt(&mut bad);
        let header = platform.probe_header(&bad).expect("probe");
        assert!(
            matches!(
                adapter.match_rom_with_base(&header, &bad, prov),
                ProfileMatch::Matched { .. }
            ),
            "{label}: must isolate table"
        );
        let active: Vec<String> = adapter
            .schemas_for_rom(&bad)
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert!(!active.iter().any(|id| id == disabled), "{label}");
        assert!(active.iter().any(|id| id == "trainers"), "{label}");
        for other in ["species", "moves", "items", "learnsets"] {
            if other != disabled {
                assert!(
                    active.iter().any(|id| id == other),
                    "{label}: {other} dropped"
                );
            }
        }
        assert!(matches!(
            adapter.list_entities(&bad, disabled),
            Err(AdapterError::UnknownSchema(ref id)) if id == disabled
        ));
        assert!(matches!(
            adapter.read_entity(&bad, disabled, &"0".into()),
            Err(AdapterError::UnknownSchema(ref id)) if id == disabled
        ));
        let ids = [EntityId::from("0"), EntityId::from("1")];
        let batch: Vec<_> = adapter.view_entities(&bad, disabled, &ids).collect();
        assert_eq!(batch.len(), 2, "{label}");
        assert!(
            batch
                .iter()
                .all(|r| matches!(r, Err(AdapterError::UnknownSchema(ref id)) if id == disabled)),
            "{label}: view_entities must reject disabled table"
        );
        let batch_base: Vec<_> = adapter
            .view_entities_with_base(&bad, disabled, &ids, prov)
            .collect();
        assert!(
            batch_base
                .iter()
                .all(|r| matches!(r, Err(AdapterError::UnknownSchema(ref id)) if id == disabled)),
            "{label}: view_entities_with_base must reject disabled table"
        );
        assert!(matches!(
            adapter.view_entity_with_base(&bad, disabled, &"0".into(), prov),
            Err(AdapterError::UnknownSchema(ref id)) if id == disabled
        ));
        let (edit_field, edit_val) = match disabled {
            "species" => ("base_hp", FieldValue::U8(10)),
            "moves" => ("power", FieldValue::U8(20)),
            "items" => ("price", FieldValue::U16(123)),
            "learnsets" => ("entry_0_move", FieldValue::U16(1)),
            _ => unreachable!(),
        };
        assert!(matches!(
            adapter.stage_edit_with_base(
                &bad,
                &StagedEdit {
                    schema_id: disabled.into(),
                    id: "1".into(),
                    changes: BTreeMap::from([(edit_field.into(), edit_val)]),
                },
                prov,
            ),
            Err(AdapterError::UnknownSchema(ref id)) if id == disabled
        ));
        assert!(adapter.read_entity(&bad, "trainers", &"0".into()).is_ok());
        assert!(adapter
            .stage_edit_with_base(
                &bad,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: "0".into(),
                    changes: BTreeMap::from([("party_0_lvl".into(), FieldValue::U8(15))]),
                },
                prov,
            )
            .is_ok());
    }

    // Runtime entity_schemas drops disabled species while keeping all other PR 6 tables.
    let mut bad = base.clone();
    bad[SPECIES_AT + 28 + 6] = 99;
    bad[0xBD] = compute_header_checksum(&bad);
    let bad_sha = platform.probe_header(&bad).expect("probe bad").sha256;
    let bad_adapter =
        Gen3Adapter::from_toml(&records_profile_toml(&bad_sha, true)).expect("bad sha");
    let dir = TempDir::new("records-shape-runtime");
    let (reg, ctx) = build_runtime(&dir.0, Arc::new(bad_adapter));
    let rom_path = dir.0.join("bad-species.gba");
    fs::write(&rom_path, &bad).expect("write");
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
    let ids: Vec<&str> = schemas.schemas.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, vec!["items", "learnsets", "moves", "trainers"]);
}

#[test]
fn locate_fields_omits_disabled_table_and_attributes_learnset_terminator() {
    let (rom, sha, toml) = synthetic_records_fixture();
    let adapter = Gen3Adapter::from_toml(&toml).expect("load records profile");
    let prov = Some(base_prov(&rom, &sha));

    let grow = StagedEdit {
        schema_id: "learnsets".into(),
        id: "0".into(),
        changes: BTreeMap::from([
            (
                "entry_order".into(),
                FieldValue::List(vec![FieldValue::U8(255)]),
            ),
            ("entry_0_move".into(), FieldValue::U16(2)),
            ("entry_0_level".into(), FieldValue::U8(1)),
        ]),
    };
    let patches = adapter
        .stage_edit_with_base(&rom, &grow, prov)
        .expect("grow empty");
    let grown = apply_patches(&rom, &patches);
    let ptr = u32::from_le_bytes(
        grown[LEARNSETS_PTR_AT..LEARNSETS_PTR_AT + 4]
            .try_into()
            .expect("ptr"),
    );
    let off = (ptr - GBA_ROM_BASE_ADDR) as usize;
    let term_range = off + 2..off + 4;
    let locs = adapter
        .locate_fields(&grown, std::slice::from_ref(&term_range))
        .expect("locate term");
    assert_eq!(
        locs,
        vec![FieldLocation {
            schema_id: "learnsets".into(),
            id: "0".into(),
            entity_label: "None".into(),
            field: "learnset_ptr".into(),
            bytes: term_range,
            stored: true,
        }]
    );

    // Disabled tables are omitted from locate_fields.
    let mut bad_species = rom.clone();
    bad_species[SPECIES_AT + 28 + 6] = 99;
    let sp_span = SPECIES_AT + 28..SPECIES_AT + 36;
    assert!(adapter
        .locate_fields(&bad_species, std::slice::from_ref(&sp_span))
        .expect("locate disabled")
        .is_empty());
}

#[test]
fn consecutive_sentinel_repoints_with_zero_guard_reserve_terminator_bytes() {
    let (rom, sha, toml) = synthetic_records_fixture();
    let zero_guard_toml = toml.replace(
        &format!("guard_bytes = {DEFAULT_FREE_SPACE_GUARD_BYTES}"),
        "guard_bytes = 0",
    );
    let adapter = Gen3Adapter::from_toml(&zero_guard_toml).expect("load zero-guard profile");
    let prov = Some(base_prov(&rom, &sha));
    let platform = GbaPlatformAdapter::new();

    // Species 2 shares a 2-entry learnset (6 bytes incl. 0xFFFF); repoint takes [FREE_START..FREE_START+6].
    let first_edit = StagedEdit {
        schema_id: "learnsets".into(),
        id: "2".into(),
        changes: BTreeMap::from([("entry_0_move".into(), FieldValue::U16(3))]),
    };
    let first_patches = adapter
        .stage_edit_with_base(&rom, &first_edit, prov)
        .expect("first repoint");
    let after_first = apply_patches(&rom, &first_patches);
    let first_ptr = u32::from_le_bytes(
        after_first[LEARNSETS_PTR_AT + 8..LEARNSETS_PTR_AT + 12]
            .try_into()
            .expect("first ptr"),
    );
    let first_off = (first_ptr - GBA_ROM_BASE_ADDR) as usize;
    assert_eq!(first_off, FREE_START);
    assert_eq!(
        &after_first[first_off + 4..first_off + 6],
        &0xFFFFu16.to_le_bytes()
    );

    // Growing species 1 next must not overlap the trailing 2-byte terminator at first_off+4..first_off+6.
    let second_edit = StagedEdit {
        schema_id: "learnsets".into(),
        id: "1".into(),
        changes: BTreeMap::from([
            (
                "entry_order".into(),
                FieldValue::List(vec![
                    FieldValue::U8(0),
                    FieldValue::U8(1),
                    FieldValue::U8(2),
                    FieldValue::U8(255),
                ]),
            ),
            ("entry_3_move".into(), FieldValue::U16(4)),
            ("entry_3_level".into(), FieldValue::U8(20)),
        ]),
    };
    let second_patches = adapter
        .stage_edit_with_base(&after_first, &second_edit, prov)
        .expect("second repoint");
    let after_second = apply_patches(&after_first, &second_patches);
    let second_ptr = u32::from_le_bytes(
        after_second[LEARNSETS_PTR_AT + 4..LEARNSETS_PTR_AT + 8]
            .try_into()
            .expect("second ptr"),
    );
    let second_off = (second_ptr - GBA_ROM_BASE_ADDR) as usize;
    assert!(
        second_off >= first_off + 6,
        "second repoint overwrote terminator"
    );
    assert_eq!(
        &after_second[first_off + 4..first_off + 6],
        &0xFFFFu16.to_le_bytes()
    );
    let header = platform.probe_header(&after_second).expect("probe second");
    assert!(matches!(
        adapter.match_rom_with_base(&header, &after_second, prov),
        ProfileMatch::Matched { .. }
    ));
}

#[test]
fn in_place_sentinel_edit_refuses_word_matching_terminator() {
    let (rom, _, toml) = synthetic_records_fixture();
    let wide_toml = toml
        .replace("min = 1, max = 4, names = \"moves\"", "min = 1, max = 511")
        .replace("min = 1, max = 100", "min = 1, max = 127")
        .replace(
            "required_name_lists = [\"species\", \"moves\"]",
            "required_name_lists = [\"species\"]",
        );
    let adapter = Gen3Adapter::from_toml(&wide_toml).expect("load wide sentinel profile");

    // Combined edit forming 0xFFFF in place is refused.
    let err = adapter.stage_edit(
        &rom,
        &StagedEdit {
            schema_id: "learnsets".into(),
            id: "1".into(),
            changes: BTreeMap::from([
                ("entry_0_move".into(), FieldValue::U16(0x01FF)),
                ("entry_0_level".into(), FieldValue::U8(0x7F)),
            ]),
        },
    );
    assert!(matches!(
        err,
        Err(AdapterError::ConstraintViolation { ref message, .. })
            if message.contains("0xFFFF")
    ));

    // Editing only move when level already holds 0x7F also refuses 0xFFFF.
    let mut primed = rom.clone();
    primed[LEARNSET_DATA_AT + 4..LEARNSET_DATA_AT + 6]
        .copy_from_slice(&pack_learnset(0x7F, 1).to_le_bytes());
    let primed_sha = GbaPlatformAdapter::new()
        .probe_header(&primed)
        .expect("probe primed")
        .sha256;
    let primed_toml = wide_toml.replace(&rom_sha(&rom), &primed_sha);
    let primed_adapter = Gen3Adapter::from_toml(&primed_toml).expect("load primed profile");
    let single_err = primed_adapter.stage_edit(
        &primed,
        &StagedEdit {
            schema_id: "learnsets".into(),
            id: "1".into(),
            changes: BTreeMap::from([("entry_0_move".into(), FieldValue::U16(0x01FF))]),
        },
    );
    assert!(matches!(
        single_err,
        Err(AdapterError::ConstraintViolation { ref message, .. })
            if message.contains("0xFFFF")
    ));
}

fn rom_sha(rom: &[u8]) -> String {
    GbaPlatformAdapter::new()
        .probe_header(rom)
        .expect("probe sha")
        .sha256
}

#[test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
fn emerald_rom_verifies_all_pr6_tables_without_printing_retail_data() {
    let (rom, adapter) = retail_emerald();
    let platform = GbaPlatformAdapter::new();
    let sha = platform.probe_header(&rom).expect("probe").sha256;
    let prov = Some(base_prov(&rom, &sha));
    let active: Vec<String> = adapter
        .schemas_for_rom(&rom)
        .into_iter()
        .map(|s| s.id)
        .collect();

    let expected = [
        ("facility_sets", 882usize),
        ("species", 412usize),
        ("moves", 355usize),
        ("items", 377usize),
        ("learnsets", 412usize),
    ];
    for (table_id, count) in expected {
        assert!(active.iter().any(|id| id == table_id), "table missing");
        let list = adapter.list_entities(&rom, table_id).expect("list ok");
        assert_eq!(list.len(), count, "unexpected record count");
        let ids: Vec<EntityId> = (0..count).map(|i| EntityId::from(i.to_string())).collect();
        let mut read_count = 0usize;
        for view in adapter.view_entities_with_base(&rom, table_id, &ids, prov) {
            let _ = view.expect("view ok");
            read_count += 1;
        }
        assert_eq!(read_count, count, "read count mismatch");
    }

    // Round-trip checks on non-zero entry 1 (and facility_sets 0) in memory; print only counts and status.
    let checks: [(&str, StagedEdit); 4] = [
        (
            "facility_sets",
            StagedEdit {
                schema_id: "facility_sets".into(),
                id: "0".into(),
                changes: BTreeMap::from([("nature".into(), FieldValue::U8(1))]),
            },
        ),
        (
            "species",
            StagedEdit {
                schema_id: "species".into(),
                id: "1".into(),
                changes: BTreeMap::from([("ev_hp".into(), FieldValue::U8(1))]),
            },
        ),
        (
            "moves",
            StagedEdit {
                schema_id: "moves".into(),
                id: "1".into(),
                changes: BTreeMap::from([("power".into(), FieldValue::U8(55))]),
            },
        ),
        (
            "items",
            StagedEdit {
                schema_id: "items".into(),
                id: "1".into(),
                changes: BTreeMap::from([("price".into(), FieldValue::U16(250))]),
            },
        ),
    ];
    for (table_id, edit) in checks {
        let patches = adapter
            .stage_edit_with_base(&rom, &edit, prov)
            .expect("stage");
        let edited = apply_patches(&rom, &patches);
        let header = platform.probe_header(&edited).expect("probe edited");
        assert!(
            matches!(
                adapter.match_rom_with_base(&header, &edited, prov),
                ProfileMatch::Matched { .. }
            ),
            "match after edit failed"
        );
        let spans: Vec<_> = patches
            .iter()
            .map(|p| p.offset..p.offset + p.bytes.len())
            .collect();
        let locs = adapter.locate_fields(&edited, &spans).expect("locate");
        assert!(
            locs.iter().any(|l| l.schema_id == table_id),
            "locate failed"
        );
    }

    // Verify readonly item code pointers refuse edits.
    for ro in [
        "item_id",
        "description_ptr",
        "field_use_func",
        "battle_use_func",
    ] {
        let val = if ro == "item_id" {
            FieldValue::U16(2)
        } else {
            FieldValue::Pointer(GBA_ROM_BASE_ADDR + 0x100)
        };
        assert!(adapter
            .stage_edit_with_base(
                &rom,
                &StagedEdit {
                    schema_id: "items".into(),
                    id: "1".into(),
                    changes: BTreeMap::from([(ro.into(), val)]),
                },
                prov,
            )
            .is_err());
    }

    // Grow the first non-full learnset in memory by 1 slot and confirm provenance + locate succeed.
    let (ls_id, mut order) = (0..412usize)
        .find_map(|idx| {
            let id = idx.to_string();
            let rec = adapter
                .read_entity(&rom, "learnsets", &id.as_str().into())
                .ok()?;
            let Some(FieldValue::List(order)) = rec.fields.get("entry_order").cloned() else {
                return None;
            };
            (order.len() < 20).then_some((id, order))
        })
        .expect("no non-full learnset");
    let new_slot = order.len();
    order.push(FieldValue::U8(255));
    let grow = StagedEdit {
        schema_id: "learnsets".into(),
        id: ls_id.as_str().into(),
        changes: BTreeMap::from([
            ("entry_order".into(), FieldValue::List(order)),
            (format!("entry_{new_slot}_move"), FieldValue::U16(1)),
            (format!("entry_{new_slot}_level"), FieldValue::U8(99)),
        ]),
    };
    let patches = adapter
        .stage_edit_with_base(&rom, &grow, prov)
        .expect("grow learnset");
    let grown = apply_patches(&rom, &patches);
    let header = platform.probe_header(&grown).expect("probe grown");
    assert!(matches!(
        adapter.match_rom_with_base(&header, &grown, prov),
        ProfileMatch::Matched { .. }
    ));
    let grown_spans: Vec<_> = patches
        .iter()
        .map(|p| p.offset..p.offset + p.bytes.len())
        .collect();
    let grown_locs = adapter
        .locate_fields(&grown, &grown_spans)
        .expect("locate grown learnset");
    assert!(
        grown_locs.iter().any(|l| l.schema_id == "learnsets"
            && l.id.as_str() == ls_id
            && l.field == "learnset_ptr"),
        "missing grown learnset_ptr locate hit"
    );
    let move_field = format!("entry_{new_slot}_move");
    assert!(
        grown_locs
            .iter()
            .any(|l| l.schema_id == "learnsets" && l.id.as_str() == ls_id && l.field == move_field),
        "missing grown entry move locate hit"
    );
    let ls_table_off = adapter.profile().tables.records["learnsets"].offset;
    let ptr_off = ls_table_off + ls_id.parse::<usize>().expect("ls idx") * 4;
    let new_ptr = u32::from_le_bytes(grown[ptr_off..ptr_off + 4].try_into().expect("grown ptr"));
    let new_off = (new_ptr - GBA_ROM_BASE_ADDR) as usize;
    let term_span = new_off + (new_slot + 1) * 2..new_off + (new_slot + 2) * 2;
    assert!(
        grown_locs
            .iter()
            .any(|l| l.schema_id == "learnsets" && l.id.as_str() == ls_id && l.bytes == term_span),
        "missing grown terminator locate hit"
    );

    println!("PR6 tables verified: {} tables passed", expected.len());
}
