use super::*;

#[test]
fn everything_on_a_map_can_be_listed_and_read() {
    for folder in [emerald(), fire_red()] {
        let people = ["MAP_HOLLOW_FEN:0", "MAP_HOLLOW_FEN:1"];
        assert_eq!(ids(&folder, "map_events"), people);
        assert_eq!(ids(&folder, "map_npcs"), people);
        assert_eq!(ids(&folder, "map_warps").len(), 3);
        assert_eq!(ids(&folder, "map_triggers"), ["MAP_HOLLOW_FEN:0"]);

        let person = read(&folder, "map_npcs", "MAP_HOLLOW_FEN:0");
        assert_eq!(
            person["graphics_id"],
            FieldValue::EntityRef("OBJ_EVENT_GFX_MOTH_KEEPER".into())
        );
        assert_eq!(
            person["script"],
            FieldValue::EntityRef("HollowFen_EventScript_Keeper".into())
        );
        assert_eq!(person["movement_type"], text("MOVEMENT_TYPE_FACE_DOWN"));
        let trigger = read(&folder, "map_triggers", "MAP_HOLLOW_FEN:0");
        assert_eq!(trigger["var"], text("VAR_FEN_STATE"));
        assert_eq!(trigger["value"], text("0"));
        let door = read(&folder, "map_warps", "MAP_HOLLOW_FEN:0");
        assert_eq!(door["dest_warp"], text("1"));
        let kinds = ["map_events", "map_warps", "map_triggers", "map_signs"];
        every_field_is_in_its_schema(&folder, &kinds);
    }
}

#[test]
fn moving_a_person_changes_one_line() {
    for newline in ["\n", "\r\n"] {
        for indent in ["  ", "\t"] {
            let before = hollow_json().replace("  ", indent).replace('\n', newline);
            let mut folder = emerald();
            folder.put(HOLLOW, before.clone());
            let edit = update(
                "map_events",
                "MAP_HOLLOW_FEN:1",
                [("x", FieldValue::U16(9))],
            );
            let staged = folder.stage(&edit).expect("stage");
            assert_eq!(staged.patches.len(), 1);
            assert_eq!(folder.text(HOLLOW), before.replace("\"x\": 7", "\"x\": 9"));
        }
    }
}

#[test]
fn a_new_person_looks_like_the_ones_already_there() {
    for newline in ["\n", "\r\n"] {
        for indent in ["  ", "\t"] {
            let style = |text: &str| text.replace("  ", indent).replace('\n', newline);
            let mut folder = emerald();
            folder.put(HOLLOW, style(hollow_json()));
            let staged = folder
                .stage(&create(
                    "map_npcs",
                    [
                        ("map_id", FieldValue::EntityRef("MAP_HOLLOW_FEN".into())),
                        (
                            "sprite",
                            FieldValue::EntityRef("OBJ_EVENT_GFX_LAMP_GIRL".into()),
                        ),
                        ("x", FieldValue::U8(2)),
                        ("y", FieldValue::U8(6)),
                    ],
                ))
                .expect("stage");
            assert_eq!(staged.resolved_id, "MAP_HOLLOW_FEN:2");
            let added = "    },\n    {\n      \"graphics_id\": \"OBJ_EVENT_GFX_LAMP_GIRL\",\n      \"x\": 2,\n      \"y\": 6,\n      \"elevation\": 3,\n      \"movement_type\": \"MOVEMENT_TYPE_FACE_DOWN\",\n      \"movement_range_x\": 0,\n      \"movement_range_y\": 0,\n      \"trainer_type\": \"TRAINER_TYPE_NONE\",\n      \"trainer_sight_or_berry_tree_id\": \"0\",\n      \"script\": \"0x0\",\n      \"flag\": \"0\"\n    }\n  ],\n  \"warp_events\"";
            let want = hollow_json().replacen("    }\n  ],\n  \"warp_events\"", added, 1);
            assert_eq!(folder.text(HOLLOW), style(&want));
        }
    }
}

#[test]
fn the_first_person_on_a_map_and_the_last_one_leaving_keep_the_file_tidy() {
    let mut folder = emerald();
    let before = folder.text(TOWER).to_string();
    let person = create(
        "map_events",
        [
            ("map_id", text("MAP_TIDAL_TOWER")),
            ("graphics_id", text("OBJ_EVENT_GFX_LAMP_GIRL")),
            ("x", FieldValue::U8(1)),
            ("y", FieldValue::U8(1)),
        ],
    );
    folder.stage(&person).expect("create");
    assert!(folder
        .text(TOWER)
        .contains("\"object_events\": [\n    {\n      \"graphics_id\""));
    folder
        .stage(&delete("map_events", "MAP_TIDAL_TOWER:0"))
        .expect("delete");
    assert_eq!(folder.text(TOWER), before);
}

#[test]
fn fire_red_people_say_what_type_they_are() {
    let mut folder = fire_red();
    let person = create(
        "map_events",
        [
            ("map_id", text("MAP_TIDAL_TOWER")),
            ("graphics_id", text("OBJ_EVENT_GFX_LAMP_GIRL")),
            ("x", FieldValue::U8(1)),
            ("y", FieldValue::U8(1)),
        ],
    );
    folder.stage(&person).expect("create");
    assert!(folder
        .text(TOWER)
        .contains("\"type\": \"object\",\n      \"graphics_id\""));
}

#[test]
fn every_mistake_in_a_person_is_reported_at_once() {
    let mut folder = emerald();
    let person = create(
        "map_events",
        [
            ("map_id", text("MAP_HOLLOW_FEN")),
            ("graphics_id", text("OBJ_EVENT_GFX_LAMP_GRIL")),
            ("x", FieldValue::U8(12)),
            ("script", text("HollowFen_EventScript_Nobody")),
            ("flag_id", text("VAR_FEN_STATE")),
            ("hat", text("red")),
        ],
    );
    let problems = folder.stage(&person).expect_err("refused");
    let found: Vec<_> = problems
        .iter()
        .map(|p| (p.code.as_str(), p.field_path.as_deref().unwrap_or_default()))
        .collect();
    for want in [
        ("UNKNOWN_FIELD", "/fields/hat"),
        ("UNKNOWN_DECOMP_SYMBOL", "/fields/graphics_id"),
        ("UNKNOWN_DECOMP_SYMBOL", "/fields/flag_id"),
        ("OUTSIDE_THE_MAP", "/fields/x"),
        ("MISSING_FIELD", "/fields/y"),
        ("SCRIPT_NOT_FOUND", "/fields/script"),
    ] {
        assert!(found.contains(&want), "{want:?} is not in {found:?}");
    }
    let sprite = problems
        .iter()
        .find(|p| p.field_path.as_deref() == Some("/fields/graphics_id"));
    let fix = sprite
        .and_then(|p| p.suggested_fix.as_deref())
        .unwrap_or_default();
    assert!(fix.contains("OBJ_EVENT_GFX_LAMP_GIRL"), "{fix}");
}

#[test]
fn a_name_outside_the_symbols_never_reaches_the_file() {
    let mut folder = emerald();
    for bad in [
        "../../x",
        "A\", \"b\": \"c",
        "FLAG_HIDE_LAMP_GIRL\n",
        "",
        "FLAG_",
        "0x1",
    ] {
        let edit = update("map_events", "MAP_HOLLOW_FEN:0", [("flag_id", text(bad))]);
        assert_eq!(
            codes(folder.stage(&edit)),
            ["UNKNOWN_DECOMP_SYMBOL"],
            "{bad:?}"
        );
    }
}

#[test]
fn a_broken_map_file_is_reported_with_its_line() {
    let mut folder = emerald();
    folder.edit(TOWER, "\"music\": \"MUS_FEN\",", "\"music\": \"MUS_FEN\"");
    let edit = update("map_events", "MAP_HOLLOW_FEN:0", [("x", FieldValue::U8(1))]);
    let problems = folder.stage(&edit).expect_err("refused");
    assert_eq!(problems[0].code, "MALFORMED_JSON");
    assert_eq!(problems[0].constraints["file"], TOWER);
    assert_eq!(problems[0].constraints["line"], "6");
}

#[test]
fn a_map_that_borrows_its_people_is_changed_only_at_the_owner_and_never_silently() {
    let mut folder = emerald();
    let shared = "{\n  \"id\": \"MAP_TIDAL_TOWER\",\n  \"name\": \"TidalTower\",\n  \"layout\": \"LAYOUT_TIDAL_TOWER\",\n  \"shared_events_map\": \"HollowFen\"\n}\n";
    folder.put(TOWER, shared);
    folder.edit(HOLLOW, "\"dest_warp_id\": \"1\"", "\"dest_warp_id\": \"0\"");
    let on_borrower = create(
        "map_warps",
        [
            ("map_id", text("MAP_TIDAL_TOWER")),
            ("x", FieldValue::U8(1)),
            ("y", FieldValue::U8(1)),
            ("dest_map", text("MAP_HOLLOW_FEN")),
            ("dest_warp", text("0")),
        ],
    );
    assert_eq!(codes(folder.stage(&on_borrower)), ["SHARED_MAP_EVENTS"]);
    let on_owner = update("map_events", "MAP_HOLLOW_FEN:0", [("x", FieldValue::U8(1))]);
    let staged = folder.stage(&on_owner).expect("stage");
    assert_eq!(staged.diagnostics[0].code, "SHARED_MAP_EVENTS");
    assert_eq!(staged.diagnostics[0].severity, DiagnosticSeverity::Warning);
    assert!(staged.diagnostics[0].message.contains("MAP_TIDAL_TOWER"));
}

#[test]
fn a_person_others_are_counted_after_is_not_deleted() {
    let mut folder = emerald();
    assert_eq!(
        codes(folder.stage(&delete("map_events", "MAP_HOLLOW_FEN:0"))),
        ["LOCAL_IDS_WOULD_CHANGE"]
    );
    folder
        .stage(&delete("map_events", "MAP_HOLLOW_FEN:1"))
        .expect("the last one");
    folder.edit(
        HOLLOW,
        "\"graphics_id\"",
        "\"local_id\": \"LOCALID_KEEPER\",\n      \"graphics_id\"",
    );
    folder.edit(
        "data/maps/HollowFen/scripts.inc",
        "\tlock\n",
        "\tlock\n\tturnobject LOCALID_KEEPER, DIR_EAST\n",
    );
    assert_eq!(
        codes(folder.stage(&delete("map_events", "MAP_HOLLOW_FEN:0"))),
        ["PERSON_IN_USE"]
    );
}

#[test]
fn a_door_another_map_leads_to_is_not_deleted() {
    let mut folder = emerald();
    let problems = folder
        .stage(&delete("map_warps", "MAP_TIDAL_TOWER:0"))
        .expect_err("refused");
    assert_eq!(problems[0].code, "DOOR_STILL_USED");
    assert!(
        problems[0].message.contains("MAP_HOLLOW_FEN:0"),
        "{}",
        problems[0].message
    );
    folder.edit(HOLLOW, "\"dest_warp_id\": \"1\"", "\"dest_warp_id\": \"0\"");
    folder
        .stage(&delete("map_warps", "MAP_TIDAL_TOWER:1"))
        .expect("nobody goes there");
    folder.edit(
        "data/maps/HollowFen/scripts.inc",
        "\tlock\n",
        "\twarp MAP_TIDAL_TOWER, 0, 3, 3\n",
    );
    folder.edit(HOLLOW, "\"MAP_TIDAL_TOWER\"", "\"MAP_HOLLOW_FEN\"");
    assert_eq!(
        codes(folder.stage(&delete("map_warps", "MAP_TIDAL_TOWER:0"))),
        ["DOOR_STILL_USED"]
    );
}

#[test]
fn a_door_must_lead_to_a_door() {
    let mut folder = emerald();
    let lead = |to: &str| update("map_warps", "MAP_HOLLOW_FEN:0", [("dest_warp", text(to))]);
    assert_eq!(codes(folder.stage(&lead("2"))), ["WARP_NOT_FOUND"]);
    folder.stage(&lead("0")).expect("there is a door 0");
    // The door already there leads to 0, which is fine, but map and door are checked together.
    let map = update(
        "map_warps",
        "MAP_HOLLOW_FEN:0",
        [("dest_map", text("MAP_NOWHERE"))],
    );
    assert_eq!(codes(folder.stage(&map)), ["UNKNOWN_DECOMP_SYMBOL"]);
}

#[test]
fn places_have_the_type_they_have_in_a_rom() {
    let folder = emerald();
    let schemas = DecompGen3Adapter.schemas(&folder).expect("schemas");
    for list in ["map_events", "map_warps", "map_triggers", "map_signs"] {
        let schema = schemas.iter().find(|s| s.id == list).expect(list);
        for name in ["x", "y"] {
            let field = schema.fields.iter().find(|f| f.name == name);
            assert_eq!(
                field.expect(name).field_type,
                FieldType::U16,
                "{list} {name}"
            );
        }
    }
    assert_eq!(
        read(&folder, "map_events", "MAP_HOLLOW_FEN:0")["x"],
        FieldValue::U16(3)
    );
}
