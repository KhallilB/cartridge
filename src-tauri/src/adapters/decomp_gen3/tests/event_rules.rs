//! What each value on a map may be, and what a change to one is checked against.

use super::*;
use crate::adapters::decomp_gen3::c_uses::MOST_FOLDERS;

const SCRIPTS: &str = "data/maps/HollowFen/scripts.inc";
const TOWER_SCRIPTS: &str = "data/maps/TidalTower/scripts.inc";

fn on_person(name: &str, value: FieldValue) -> AuthoringMutation {
    update("map_events", "MAP_HOLLOW_FEN:0", [(name, value)])
}

fn on_door(name: &str, value: FieldValue) -> AuthoringMutation {
    update("map_warps", "MAP_HOLLOW_FEN:0", [(name, value)])
}

fn trigger(map: &str) -> AuthoringMutation {
    create(
        "map_triggers",
        [
            ("map_id", text(map)),
            ("x", FieldValue::U8(1)),
            ("y", FieldValue::U8(1)),
            ("var", text("VAR_FEN_STATE")),
            ("script", text("HollowFen_EventScript_Keeper")),
        ],
    )
}

fn door_on(map: &str) -> [(&'static str, FieldValue); 5] {
    [
        ("map_id", text(map)),
        ("x", FieldValue::U8(1)),
        ("y", FieldValue::U8(1)),
        ("dest_map", text("MAP_HOLLOW_FEN")),
        ("dest_warp", text("0")),
    ]
}

/// The first problem's code, or `None` when the change is accepted.
fn refused(folder: &Folder, change: &AuthoringMutation) -> Option<String> {
    codes(folder.clone().stage(change)).into_iter().next()
}

fn name_people(folder: &mut Folder) {
    for (look, name) in [("MOTH_KEEPER", "KEEPER"), ("LAMP_GIRL", "GIRL")] {
        let look = format!("\"graphics_id\": \"OBJ_EVENT_GFX_{look}\"");
        let named = format!("\"local_id\": \"LOCALID_{name}\",\n      {look}");
        folder.edit(HOLLOW, &look, &named);
    }
}

#[test]
fn a_schema_lists_each_field_once_and_only_what_can_be_done() {
    use SchemaOperation::*;
    let mut read_only = emerald();
    read_only.files.remove("include/constants/flags.h");
    for (folder, can_edit) in [(emerald(), true), (read_only, false)] {
        let schemas = DecompGen3Adapter.schemas(&folder).expect("schemas");
        for (id, has_kinds) in [
            ("map_events", true),
            ("map_warps", false),
            ("map_triggers", true),
            ("map_signs", true),
        ] {
            let schema = schemas.iter().find(|s| s.id == id).expect(id);
            let named: Vec<_> = schema.fields.iter().map(|f| f.name.as_str()).collect();
            let once: BTreeSet<_> = named.iter().collect();
            assert_eq!(once.len(), named.len(), "{named:?}");
            assert_eq!(named.contains(&"kind"), has_kinds, "{id}");
            let all: &[_] = if can_edit {
                &[Read, Update, Create, Delete]
            } else {
                &[Read]
            };
            assert_eq!(schema.operations, all, "{id}");
            assert_eq!(schema.creation_template.is_some(), can_edit, "{id}");
        }
        for kind in [
            CapabilityKind::EntityEdit,
            CapabilityKind::EntityCreate,
            CapabilityKind::EntityDelete,
        ] {
            let all = DecompGen3Adapter.capabilities(&folder);
            let found = all.iter().find(|c| c.kind == kind).expect("listed");
            assert_eq!(found.available, can_edit, "{kind:?}");
        }
    }
    let schemas = DecompGen3Adapter.schemas(&emerald()).expect("schemas");
    let people = schemas.iter().find(|s| s.id == "map_events");
    let template = people.and_then(|s| s.creation_template.clone());
    let template = template.expect("template");
    assert_eq!(template["elevation"], FieldValue::U8(3));
    assert_eq!(template["movement_type"], text("MOVEMENT_TYPE_FACE_DOWN"));
    assert!(!template.contains_key("x") && !template.contains_key("local_id"));
}

#[test]
fn a_record_says_which_map_it_is_on_and_what_kind_it_is() {
    let mut folder = emerald();
    folder.edit(HOLLOW, "\"x\": 1,", "\"type\": \"warp\",\n      \"x\": 1,");
    let map = FieldValue::EntityRef("MAP_HOLLOW_FEN".into());
    let trigger = read(&folder, "map_triggers", "MAP_HOLLOW_FEN:0");
    assert_eq!(trigger["map_id"], map);
    assert_eq!(trigger["kind"], FieldValue::Enum("trigger".into()));
    let door = read(&folder, "map_warps", "MAP_HOLLOW_FEN:0");
    assert_eq!(door["map_id"], map);
    assert_eq!(door["x"], FieldValue::U16(1));
    assert!(!door.contains_key("kind"));
}

#[test]
fn an_id_that_is_not_there_or_is_spelled_another_way_is_unknown() {
    let folder = emerald();
    for id in ["MAP_HOLLOW_FEN:9", "MAP_HOLLOW_FEN:00", "MAP_HOLLOW_FEN:+0"] {
        let found = DecompGen3Adapter.read_entity(&folder, "map_triggers", &id.into());
        assert_eq!(codes(found), ["ENTITY_REF_MISSING"], "{id}");
        let gone = delete("map_triggers", id);
        assert_eq!(
            refused(&folder, &gone).as_deref(),
            Some("ENTITY_REF_MISSING"),
            "{id}"
        );
    }
}

#[test]
fn a_new_trigger_says_its_type_in_every_layout_and_a_door_has_none() {
    for mut folder in [emerald(), fire_red()] {
        folder.stage(&trigger("MAP_TIDAL_TOWER")).expect("trigger");
        let added = "\"coord_events\": [\n    {\n      \"type\": \"trigger\",";
        assert!(folder.text(TOWER).contains(added));
        folder
            .stage(&create("map_warps", door_on("MAP_TIDAL_TOWER")))
            .expect("door");
        assert_eq!(folder.text(TOWER).matches("\"type\"").count(), 1);
    }
}

#[test]
fn a_kind_that_cannot_be_made_is_refused_with_the_ones_that_can() {
    let mut folder = emerald();
    let kind = |schema: &str, kind: &str| {
        let on = ("map_id", text("MAP_HOLLOW_FEN"));
        create(schema, [on, ("kind", text(kind))])
    };
    for (schema, name, fix) in [
        ("map_events", "clone", "Use object."),
        ("map_signs", "hidden_item", "Use sign."),
        ("map_triggers", "sign", "Use trigger or weather."),
        (
            "map_warps",
            "door",
            "Leave out kind; map_warps has only one kind of record.",
        ),
    ] {
        let problems = folder.stage(&kind(schema, name)).expect_err("refused");
        assert_eq!(problems[0].code, "UNSUPPORTED_KIND", "{schema}");
        assert_eq!(problems[0].suggested_fix.as_deref(), Some(fix), "{schema}");
    }
}

#[test]
fn a_kind_that_can_be_made_is_written_as_the_type() {
    let mut folder = emerald();
    let weather = create(
        "map_triggers",
        [
            ("map_id", text("MAP_TIDAL_TOWER")),
            ("kind", text("weather")),
            ("x", FieldValue::U8(1)),
            ("y", FieldValue::U8(1)),
            ("weather", text("COORD_EVENT_WEATHER_MIST")),
        ],
    );
    folder.stage(&weather).expect("weather");
    let made = read(&folder, "map_triggers", "MAP_TIDAL_TOWER:0");
    assert_eq!(made["kind"], FieldValue::Enum("weather".into()));
}

#[test]
fn a_new_record_on_a_map_that_is_not_there_is_refused() {
    let mut folder = emerald();
    let unknown = create("map_warps", door_on("MAP_NOWHERE"));
    let problems = folder.stage(&unknown).expect_err("refused");
    assert_eq!(problems[0].code, "UNKNOWN_DECOMP_SYMBOL");
    assert_eq!(problems[0].field_path.as_deref(), Some("/fields/map_id"));
}

#[test]
fn a_map_holds_only_so_many_people() {
    let mut folder = emerald();
    let person = create(
        "map_events",
        [
            ("map_id", text("MAP_TIDAL_TOWER")),
            ("graphics_id", text("OBJ_EVENT_GFX_LAMP_GIRL")),
            ("x", FieldValue::U8(1)),
            ("y", FieldValue::U8(1)),
        ],
    );
    let people = vec!["{\"x\": 1}"; 63].join(", ");
    let filled = format!("\"object_events\": [{people}]");
    folder.edit(TOWER, "\"object_events\": []", &filled);
    folder.stage(&person).expect("the last place");
    let problems = folder.stage(&person).expect_err("full");
    assert_eq!(problems[0].code, "MAP_LIST_FULL");
    assert_eq!(problems[0].constraints["max"], "64");
}

#[test]
fn a_place_is_checked_against_the_size_of_its_own_map() {
    let folder = emerald();
    for (name, last) in [("x", 11), ("y", 9)] {
        assert_eq!(
            refused(&folder, &on_person(name, FieldValue::U8(last))),
            None
        );
        let outside = on_person(name, FieldValue::U8(last + 1));
        let problems = folder.clone().stage(&outside).expect_err("outside");
        assert_eq!(problems[0].code, "OUTSIDE_THE_MAP");
        assert_eq!(problems[0].constraints["max"], last.to_string());
        let fix = format!("Use 0 to {last}.");
        assert_eq!(problems[0].suggested_fix.as_deref(), Some(fix.as_str()));
    }
    let on_tower = update("map_warps", "MAP_TIDAL_TOWER:0", [("x", FieldValue::U8(6))]);
    assert_eq!(
        refused(&folder, &on_tower).as_deref(),
        Some("OUTSIDE_THE_MAP")
    );
}

#[test]
fn a_map_whose_size_is_not_known_takes_no_new_places() {
    let layouts = "data/layouts/layouts.json";
    let mut no_layout = emerald();
    no_layout.edit(HOLLOW, "  \"layout\": \"LAYOUT_HOLLOW_FEN\",\n", "");
    no_layout.edit(layouts, "{}", "{\"width\": 30, \"height\": 30}");
    let mut no_width = emerald();
    no_width.edit(layouts, "\"width\": 12", "\"width\": 0");
    for folder in [no_layout, no_width] {
        let moved = on_person("x", FieldValue::U8(1));
        assert_eq!(
            refused(&folder, &moved).as_deref(),
            Some("UNSUPPORTED_SOURCE_LAYOUT")
        );
    }
}

#[test]
fn each_value_is_held_to_what_the_game_can_read() {
    let mut folder = emerald();
    folder.edit(
        HOLLOW,
        "\"bg_events\": []",
        "\"bg_events\": [{\"type\": \"sign\", \"x\": 1, \"y\": 1, \"elevation\": 0, \
         \"player_facing_dir\": \"BG_EVENT_PLAYER_FACING_ANY\", \"script\": \"0x0\"}]",
    );
    let facing = |to: &str| update("map_signs", "MAP_HOLLOW_FEN:0", [("facing", text(to))]);
    for (change, code) in [
        (on_person("trainer_range", text("255")), None),
        (
            on_person("trainer_range", text("256")),
            Some("UNKNOWN_DECOMP_SYMBOL"),
        ),
        (
            on_person("trainer_range", text("007")),
            Some("UNKNOWN_DECOMP_SYMBOL"),
        ),
        (on_person("elevation", FieldValue::U8(15)), None),
        (
            on_person("elevation", FieldValue::U8(16)),
            Some("CONSTRAINT_VIOLATION"),
        ),
        (on_person("script", text("HollowFen_MapScripts")), None),
        (facing("BG_EVENT_PLAYER_FACING_EAST"), None),
        (facing("EAST"), Some("CONSTRAINT_VIOLATION")),
        (on_door("dest_warp", text("00")), Some("WARP_NOT_FOUND")),
    ] {
        assert_eq!(refused(&folder, &change).as_deref(), code, "{change:?}");
    }
}

#[test]
fn a_script_can_be_in_any_file_the_game_builds_scripts_from() {
    let mut folder = emerald();
    folder.put("data/scripts/shared.inc", "Shared_One::\n\tend\n");
    folder.put("data/scripts/notes.txt", "Notes_One::\n\tend\n");
    folder.put("data/event_scripts.s", "Main_One::\n\tend\n");
    folder.put(
        "data/maps/TidalTower/scripts.pory",
        "script Pory_One { end }\n",
    );
    for (label, code) in [
        ("Shared_One", None),
        ("Main_One", None),
        ("Pory_One", None),
        ("Notes_One", Some("SCRIPT_NOT_FOUND")),
        // Made from the .pory, so it isn't the file to look in.
        ("TidalTower_MapScripts", Some("SCRIPT_NOT_FOUND")),
    ] {
        let change = on_person("script", text(label));
        assert_eq!(refused(&folder, &change).as_deref(), code, "{label}");
    }
}

#[test]
fn a_value_this_record_does_not_have_is_not_added() {
    let mut folder = emerald();
    folder.edit(HOLLOW, "      \"elevation\": 3,\n", "");
    let change = on_person("elevation", FieldValue::U8(4));
    assert_eq!(refused(&folder, &change).as_deref(), Some("UNKNOWN_FIELD"));
}

#[test]
fn a_value_given_under_both_of_its_names_must_be_the_same() {
    let folder = emerald();
    let looks = |a: &str, b: &str| {
        let both = [("graphics_id", text(a)), ("sprite", text(b))];
        update("map_events", "MAP_HOLLOW_FEN:0", both)
    };
    let [girl, keeper] = ["OBJ_EVENT_GFX_LAMP_GIRL", "OBJ_EVENT_GFX_MOTH_KEEPER"];
    assert_eq!(refused(&folder, &looks(girl, girl)), None);
    assert_eq!(
        refused(&folder, &looks(girl, keeper)).as_deref(),
        Some("CONFLICTING_FIELDS")
    );
}

#[test]
fn moving_a_door_to_another_map_checks_the_door_it_kept() {
    let mut folder = emerald();
    let to_fen = on_door("dest_map", text("MAP_HOLLOW_FEN"));
    // It leads to door 1, and the fen has only door 0.
    assert_eq!(refused(&folder, &to_fen).as_deref(), Some("WARP_NOT_FOUND"));
    folder.edit(HOLLOW, "\"dest_warp_id\": \"1\"", "\"dest_warp_id\": \"7\"");
    let moved = on_door("x", FieldValue::U8(2));
    assert_eq!(
        refused(&folder, &moved),
        None,
        "the door itself is as it was"
    );
    folder.edit(HOLLOW, "\"dest_warp_id\": \"7\"", "\"dest_warp_id\": \"0\"");
    assert_eq!(refused(&folder, &to_fen), None);
}

#[test]
fn a_door_the_game_fills_in_takes_any_number_or_a_door_name() {
    let mut folder = emerald();
    let lead = |to: FieldValue| {
        let both = [("dest_map", text("MAP_DYNAMIC")), ("dest_warp", to)];
        update("map_warps", "MAP_HOLLOW_FEN:0", both)
    };
    assert_eq!(
        refused(&folder, &lead(text("9"))).as_deref(),
        Some("UNKNOWN_DECOMP_SYMBOL"),
        "this folder has no such map"
    );
    let names = "#define MAP_DYNAMIC 1\n#define MAP_LOOSE 2\n#define WARP_ID_FILLED_IN 3\n";
    folder.put("include/constants/made_up_maps.h", names);
    for (to, code) in [
        (text("9"), None),
        (text("WARP_ID_FILLED_IN"), None),
        (text("WARP_ID_OTHER"), Some("UNKNOWN_DECOMP_SYMBOL")),
        (text("MAP_TIDAL_TOWER:0"), Some("WARP_ON_ANOTHER_MAP")),
    ] {
        assert_eq!(
            refused(&folder, &lead(to.clone())).as_deref(),
            code,
            "{to:?}"
        );
    }
    let loose = on_door("dest_map", text("MAP_LOOSE"));
    assert_eq!(
        refused(&folder, &loose).as_deref(),
        Some("UNKNOWN_DECOMP_SYMBOL")
    );
}

/// Echo uses everything on the tower.
fn add_echo(folder: &mut Folder) {
    let groups = "data/maps/map_groups.json";
    folder.edit(groups, "\"TidalTower\"", "\"TidalTower\", \"Echo\"");
    let echo = "{\"id\": \"MAP_ECHO\", \"layout\": \"LAYOUT_TIDAL_TOWER\", \"shared_events_map\": \"TidalTower\"}";
    folder.put("data/maps/Echo/map.json", echo);
}

#[test]
fn a_borrowing_map_names_its_owner_and_its_doors_can_be_named_either_way() {
    let mut folder = emerald();
    add_echo(&mut folder);
    let problems = folder.stage(&trigger("MAP_ECHO")).expect_err("refused");
    assert_eq!(problems[0].code, "SHARED_MAP_EVENTS");
    assert_eq!(problems[0].constraints["owner"], "MAP_TIDAL_TOWER");
    let lead = [
        ("dest_map", text("MAP_ECHO")),
        ("dest_warp", FieldValue::EntityRef("MAP_ECHO:1".into())),
    ];
    let lead = update("map_warps", "MAP_HOLLOW_FEN:0", lead);
    assert_eq!(refused(&folder, &lead), None);
}

#[test]
fn a_persons_name_must_be_new_and_one_scripts_can_use() {
    let mut folder = emerald();
    folder.edit(
        TOWER,
        "\"object_events\": []",
        "\"object_events\": [{\"local_id\": \"LOCALID_UPSTAIRS\"}]",
    );
    folder.put(
        "include/constants/made_up_ids.h",
        "#define LOCALID_IN_HEADER 4\n",
    );
    for (name, code) in [
        ("LOCALID_GUARD_2", None),
        ("GUARD", Some("INVALID_LOCAL_ID")),
        ("LOCALID_", Some("INVALID_LOCAL_ID")),
        ("LOCALID_A B", Some("INVALID_LOCAL_ID")),
        ("LOCALID_UPSTAIRS", Some("INVALID_LOCAL_ID")),
        ("LOCALID_IN_HEADER", Some("INVALID_LOCAL_ID")),
    ] {
        let change = on_person("local_id", text(name));
        assert_eq!(refused(&folder, &change).as_deref(), code, "{name}");
    }
}

#[test]
fn a_map_tool_whose_code_for_names_is_left_out_of_the_build_ignores_them() {
    let mut folder = emerald();
    folder.put(MAP_TOOL, "#if 0\nperson[\"local_id\"];\n#endif\n");
    let change = on_person("local_id", text("LOCALID_NEW"));
    assert_eq!(
        refused(&folder, &change).as_deref(),
        Some("LOCAL_ID_UNSUPPORTED")
    );
}

#[test]
fn someone_copied_onto_another_map_keeps_their_name_and_place() {
    let rename = on_person("local_id", text("LOCALID_GUARD"));
    let last = delete("map_events", "MAP_HOLLOW_FEN:1");
    for (map, who, renamed, deleted) in [
        ("MAP_HOLLOW_FEN", "LOCALID_KEEPER", true, false),
        ("MAP_HOLLOW_FEN", "LOCALID_GIRL", false, true),
        ("MAP_HOLLOW_FEN", "2", false, true),
        ("MAP_HOLLOW_FEN", "1", false, false),
        ("MAP_TIDAL_TOWER", "LOCALID_KEEPER", false, false),
        ("MAP_TIDAL_TOWER", "2", false, false),
    ] {
        let mut folder = fire_red();
        name_people(&mut folder);
        let copy = format!(
            "\"object_events\": [{{\"type\": \"clone\", \"target_local_id\": \"{who}\", \"target_map\": \"{map}\"}}]"
        );
        folder.edit(TOWER, "\"object_events\": []", &copy);
        for (change, used) in [(&rename, renamed), (&last, deleted)] {
            let code = used.then_some("PERSON_IN_USE");
            assert_eq!(refused(&folder, change).as_deref(), code, "{who} on {map}");
        }
    }
}

#[test]
fn a_number_in_a_script_means_someone_on_that_scripts_map_or_the_one_it_names() {
    let last = delete("map_events", "MAP_HOLLOW_FEN:1");
    for (path, line, warned) in [
        (SCRIPTS, "removeobject 2", true),
        (TOWER_SCRIPTS, "removeobject 2", false),
        (
            TOWER_SCRIPTS,
            "applymovement 2, Steps, MAP_HOLLOW_FEN",
            true,
        ),
        (TOWER_SCRIPTS, "applymovement 2 Steps MAP_HOLLOW_FEN", true),
        (
            TOWER_SCRIPTS,
            "applymovement 1, Steps, MAP_HOLLOW_FEN",
            false,
        ),
        (
            TOWER_SCRIPTS,
            "applymovement 2, Steps, MAP_TIDAL_TOWER",
            false,
        ),
        // Set twice, so it could be either.
        (
            SCRIPTS,
            ".set WHO, 1\n\tremoveobject WHO\n\t.set WHO, 2",
            true,
        ),
    ] {
        let mut folder = emerald();
        folder.put(path, format!("Fen_Script::\n\t{line}\n"));
        let found = notes(folder.stage(&last));
        assert_eq!(found == ["PERSON_USED_BY_NUMBER"], warned, "{path} {line}");
    }
    let mut folder = emerald();
    let pory = "script Fen_Script { removeobject_at(2, 5, 5) }\n";
    folder.put("data/maps/HollowFen/scripts.pory", pory);
    assert_eq!(notes(folder.stage(&last)), ["PERSON_USED_BY_NUMBER"]);
}

#[test]
fn a_name_the_map_tool_ignores_means_the_number_a_header_gives_it() {
    let last = delete("map_events", "MAP_HOLLOW_FEN:1");
    for (tool, warned) in [("", true), ("person[\"local_id\"];\n", false)] {
        let mut folder = emerald();
        folder.put(MAP_TOOL, tool);
        folder.edit(
            TOWER,
            "\"object_events\": []",
            "\"object_events\": [{\"local_id\": \"LOCALID_UPSTAIRS\"}]",
        );
        folder.put(
            "include/constants/made_up_ids.h",
            "#define LOCALID_UPSTAIRS 2\n",
        );
        folder.edit(SCRIPTS, "\tlock\n", "\tremoveobject LOCALID_UPSTAIRS\n");
        let found = notes(folder.stage(&last));
        assert_eq!(found == ["PERSON_USED_BY_NUMBER"], warned, "{tool}");
    }
}

#[test]
fn only_doors_and_warps_that_lead_to_a_door_keep_it() {
    let last = delete("map_warps", "MAP_TIDAL_TOWER:1");
    // Nothing leads to the tower's last door until each line below.
    let mut folder = emerald();
    folder.edit(HOLLOW, "\"dest_warp_id\": \"1\"", "\"dest_warp_id\": \"0\"");
    folder.edit(TOWER, "\"dest_warp_id\": \"0\"", "\"dest_warp_id\": \"5\"");
    assert_eq!(refused(&folder, &last), None);
    for (line, used) in [
        ("warp MAP_TIDAL_TOWER, 1", true),
        ("warp MAP_TIDAL_TOWER 1", true),
        ("warp MAP_HOLLOW_FEN, 1", false),
        ("setvar MAP_TIDAL_TOWER, 1", false),
    ] {
        let mut folder = folder.clone();
        folder.edit(SCRIPTS, "\tlock\n", &format!("\t{line}\n"));
        let code = used.then_some("DOOR_STILL_USED");
        assert_eq!(refused(&folder, &last).as_deref(), code, "{line}");
    }
    let to_tower = "\"dest_map\": \"MAP_TIDAL_TOWER\",\n      \"dest_warp_id\": \"1\"";
    let to_fen = "\"dest_map\": \"MAP_HOLLOW_FEN\",\n      \"dest_warp_id\": \"0\"";
    let mut itself = folder.clone();
    let at = itself.text(TOWER).rfind(to_fen).expect("the last door");
    let (before, after) = itself.text(TOWER).split_at(at);
    let looped = format!("{before}{}", after.replacen(to_fen, to_tower, 1));
    itself.put(TOWER, looped);
    assert_eq!(refused(&itself, &last), None, "only the door itself");
    let mut beside = folder;
    let to_five = to_fen.replace("\"0\"", "\"5\"");
    beside.edit(TOWER, &to_five, to_tower);
    assert_eq!(
        refused(&beside, &last).as_deref(),
        Some("DOOR_STILL_USED"),
        "the door beside it"
    );
}

#[test]
fn c_code_that_cannot_be_followed_counts_only_when_it_has_the_name() {
    let rename = on_person("local_id", text("LOCALID_GUARD"));
    let mut folder = emerald();
    name_people(&mut folder);
    folder.put("src/read me.txt", "LOCALID_KEEPER");
    folder.put("src/broken.c", "/* never closed");
    assert_eq!(notes(folder.clone().stage(&rename)), [""; 0]);
    folder.put("src/broken.c", "/* LOCALID_KEEPER");
    assert_eq!(notes(folder.clone().stage(&rename)), ["PERSON_USED_IN_C"]);
    folder.put(
        "src/broken.c",
        "#error don't build without LOCALID_KEEPER\n",
    );
    assert_eq!(notes(folder.stage(&rename)), ["PERSON_USED_IN_C"]);
}

#[test]
fn a_search_of_too_many_c_folders_says_so() {
    let rename = on_person("local_id", text("LOCALID_GUARD"));
    let mut folder = emerald();
    name_people(&mut folder);
    for n in 0..=MOST_FOLDERS {
        folder.put(&format!("src/made_up_{n}/a.c"), "");
    }
    assert_eq!(notes(folder.stage(&rename)), ["C_SEARCH_INCOMPLETE"; 2]);
}

#[test]
fn only_the_door_a_door_leads_to_links_to_doors() {
    let schemas = DecompGen3Adapter.schemas(&emerald()).expect("schemas");
    let all = schemas.iter().flat_map(|s| &s.fields);
    let to_doors = all.filter(|f| f.display.link_schema.as_deref() == Some("map_warps"));
    let names: Vec<_> = to_doors.map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["dest_warp"]);
}
