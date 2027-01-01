use super::*;
use crate::adapters::decomp_gen3::c_uses::MOST_FILES;

const SCRIPTS: &str = "data/maps/HollowFen/scripts.inc";
const PORY: &str = "data/maps/HollowFen/scripts.pory";

/// Echo uses everything on the tower.
fn with_borrower() -> Folder {
    let mut folder = emerald();
    let groups = "data/maps/map_groups.json";
    folder.edit(groups, "\"TidalTower\"", "\"TidalTower\", \"Echo\"");
    folder.put("data/maps/Echo/map.json", "{\"id\": \"MAP_ECHO\", \"layout\": \"LAYOUT_TIDAL_TOWER\", \"shared_events_map\": \"TidalTower\"}");
    folder
}

fn door(to_map: &str, to: FieldValue) -> AuthoringMutation {
    let lead = [("dest_map", text(to_map)), ("dest_warp", to)];
    update("map_warps", "MAP_HOLLOW_FEN:0", lead)
}

#[test]
fn a_door_on_another_map_is_not_taken_for_one_on_the_map_it_leads_to() {
    let mut folder = with_borrower();
    let to = |id: &str| FieldValue::EntityRef(id.into());
    let wrong = door("MAP_TIDAL_TOWER", to("MAP_HOLLOW_FEN:0"));
    assert_eq!(codes(folder.stage(&wrong)), ["WARP_ON_ANOTHER_MAP"]);
    let own = door("MAP_TIDAL_TOWER", to("MAP_TIDAL_TOWER:0"));
    folder.stage(&own).expect("its own door");
    let owners = door("MAP_ECHO", to("MAP_TIDAL_TOWER:1"));
    folder.stage(&owners).expect("the owner's door");
    assert!(folder.text(HOLLOW).contains("\"dest_warp_id\": \"1\""));
}

#[test]
fn a_changed_value_stays_a_number_or_a_string_as_the_file_has_it() {
    let mut folder = emerald();
    folder.edit(HOLLOW, "\"x\": 3,", "\"x\": \"3\",");
    folder.edit(
        HOLLOW,
        "\"trainer_sight_or_berry_tree_id\": \"0\"",
        "\"trainer_sight_or_berry_tree_id\": 0",
    );
    let edit = [("x", FieldValue::I16(5)), ("trainer_range", text("4"))];
    folder
        .stage(&update("map_events", "MAP_HOLLOW_FEN:0", edit))
        .expect("stage");
    assert!(folder.text(HOLLOW).contains("\"x\": \"5\","));
    assert!(folder
        .text(HOLLOW)
        .contains("\"trainer_sight_or_berry_tree_id\": 4"));
}

#[test]
fn a_borrowing_maps_doors_are_its_owners() {
    let mut folder = with_borrower();
    folder
        .stage(&door("MAP_ECHO", text("1")))
        .expect("the owner has two");
    assert_eq!(
        codes(folder.stage(&door("MAP_ECHO", text("2")))),
        ["WARP_NOT_FOUND"]
    );
}

#[test]
fn a_door_used_through_a_borrowing_map_is_not_deleted() {
    let mut folder = with_borrower();
    folder.stage(&door("MAP_ECHO", text("1"))).expect("door");
    let last = delete("map_warps", "MAP_TIDAL_TOWER:1");
    assert_eq!(codes(folder.stage(&last)), ["DOOR_STILL_USED"]);
    folder
        .stage(&door("MAP_TIDAL_TOWER", text("0")))
        .expect("door");
    let mut by_script = folder.clone();
    folder.stage(&last).expect("nobody goes there");
    by_script.edit(SCRIPTS, "\tlock\n", "\twarp MAP_ECHO, 1, 3, 3\n");
    assert_eq!(codes(by_script.stage(&last)), ["DOOR_STILL_USED"]);
}

const NAME_KEEPER: [&str; 2] = [
    "\"graphics_id\"",
    "\"local_id\": \"LOCALID_KEEPER\",\n      \"graphics_id\"",
];
const NAME_GIRL: [&str; 2] = [
    "\"graphics_id\": \"OBJ_EVENT_GFX_LAMP_GIRL\"",
    "\"local_id\": \"LOCALID_GIRL\",\n      \"graphics_id\": \"OBJ_EVENT_GFX_LAMP_GIRL\"",
];

/// The keeper has a name, and their script uses it.
fn with_named_keeper() -> Folder {
    let mut folder = emerald();
    let [from, to] = NAME_KEEPER;
    folder.edit(HOLLOW, from, to);
    folder.edit(
        SCRIPTS,
        "\tlock\n",
        "\tlock\n\tturnobject LOCALID_KEEPER, 1\n",
    );
    folder
}

#[test]
fn a_name_scripts_use_is_not_changed() {
    let mut folder = with_named_keeper();
    let name = |to| update("map_events", "MAP_HOLLOW_FEN:0", [("local_id", text(to))]);
    assert_eq!(
        codes(folder.stage(&name("LOCALID_GUARD"))),
        ["PERSON_IN_USE"]
    );
    let same = folder.stage(&name("LOCALID_KEEPER")).expect("no change");
    assert_eq!(same.patches, []);
    folder.edit(SCRIPTS, "\tturnobject LOCALID_KEEPER, 1\n", "");
    folder
        .stage(&name("LOCALID_GUARD"))
        .expect("nothing uses it now");
}

#[test]
fn deleting_someone_scripts_use_by_number_is_pointed_out() {
    let last = delete("map_events", "MAP_HOLLOW_FEN:1");
    for (lines, warned) in [
        ("\tapplymovement 2, Steps\n", true),
        (
            "\t.set LOCALID_GIRL, 2\n\tremoveobject LOCALID_GIRL\n",
            true,
        ),
        ("LOCALID_GIRL = 2\n\tremoveobject LOCALID_GIRL\n", true),
        (
            "\tapplymovement 1, Steps\n\tdelay 2\n\twaitmovement 0\n",
            false,
        ),
        ("\t.set UNUSED, 2\n", false),
    ] {
        let mut folder = emerald();
        folder.edit(SCRIPTS, "\tlock\n", lines);
        let staged = folder.stage(&last).expect("the last one");
        let found = staged.diagnostics.iter().any(|d| {
            d.code == "PERSON_USED_BY_NUMBER" && d.severity == DiagnosticSeverity::Warning
        });
        assert_eq!(found, warned, "{lines}");
    }
    // Those after the one deleted have names, but a script still counts to them.
    let mut folder = with_named_keeper();
    let [from, to] = NAME_GIRL;
    folder.edit(HOLLOW, from, to);
    folder.edit(
        SCRIPTS,
        "\tturnobject LOCALID_KEEPER, 1\n",
        "\tremoveobject 2\n",
    );
    let first = delete("map_events", "MAP_HOLLOW_FEN:0");
    assert_eq!(codes(folder.stage(&first)), ["PERSON_IN_USE"]);
}

#[test]
fn a_name_is_refused_when_the_folders_map_tool_would_ignore_it() {
    let name = update(
        "map_events",
        "MAP_HOLLOW_FEN:0",
        [("local_id", text("LOCALID_NEW"))],
    );
    let first = delete("map_events", "MAP_HOLLOW_FEN:0");
    for (tool, name_code, delete_code) in [
        ("person[\"local_id\"];\n", None, None),
        (
            "int main() {}\n",
            Some("LOCAL_ID_UNSUPPORTED"),
            Some("LOCAL_IDS_WOULD_CHANGE"),
        ),
    ] {
        let mut folder = emerald();
        folder.put(MAP_TOOL, tool);
        assert_eq!(
            codes(folder.stage(&name)).first().map(String::as_str),
            name_code
        );
        let mut folder = emerald();
        folder.put(MAP_TOOL, tool);
        let [from, to] = NAME_GIRL;
        folder.edit(HOLLOW, from, to);
        assert_eq!(
            codes(folder.stage(&first)).first().map(String::as_str),
            delete_code
        );
    }
}

#[test]
fn a_door_a_script_leads_to_is_kept_however_the_line_is_written() {
    let last = delete("map_warps", "MAP_TIDAL_TOWER:1");
    let used = |lines: &str, pory: bool| {
        let mut folder = emerald();
        folder.edit(HOLLOW, "\"dest_warp_id\": \"1\"", "\"dest_warp_id\": \"0\"");
        if pory {
            folder.put(PORY, lines);
        } else {
            folder.edit(SCRIPTS, "\tlock\n", lines);
        }
        codes(folder.stage(&last)) == ["DOOR_STILL_USED"]
    };
    for (lines, want) in [
        ("\tlock; warp MAP_TIDAL_TOWER, 1\n", true),
        ("Inner: warp MAP_TIDAL_TOWER, 1\n", true),
        (
            "\t.set BACK_DOOR, 1\n\twarp MAP_TIDAL_TOWER, BACK_DOOR\n",
            true,
        ),
        (
            "\t.set BACK_DOOR, 0\n\twarp MAP_TIDAL_TOWER, BACK_DOOR\n",
            false,
        ),
        ("\twarp MAP_TIDAL_TOWER, SOME_DOOR\n", true),
        ("\twarp MAP_TIDAL_TOWER, SOME_DOOR, 3, 3\n", true),
        ("\twarp MAP_TIDAL_TOWER, 3, 3\n", false),
        ("\twarp MAP_TIDAL_TOWER, 255, 3, 3\n", false),
        ("\twarp MAP_TIDAL_TOWER, 0\n", false),
        ("\tlock @ ; warp MAP_TIDAL_TOWER, 1\n", false),
        ("\t.string \"; warp MAP_TIDAL_TOWER, 1$\"\n", false),
    ] {
        assert_eq!(used(lines, false), want, "{lines}");
    }
    for (lines, want) in [
        ("script A { lock warp(MAP_TIDAL_TOWER, 1) end }\n", true),
        (
            "script A { if (flag(FLAG_X)) { warp(MAP_TIDAL_TOWER, 1) } }\n",
            true,
        ),
        (
            "const BACK = 1\nscript A {\n    warp(MAP_TIDAL_TOWER,\n        BACK)\n}\n",
            true,
        ),
        ("raw `\nA::\n\tlock; warp MAP_TIDAL_TOWER, 1\n`\n", true),
        ("script A { warp(MAP_TIDAL_TOWER, 0) end }\n", false),
        ("script A { msgbox(\"warp(MAP_TIDAL_TOWER, 1)\") }\n", false),
    ] {
        assert_eq!(used(lines, true), want, "{lines}");
    }
}

#[test]
fn a_person_a_script_uses_by_number_is_noticed_however_the_line_is_written() {
    let last = delete("map_events", "MAP_HOLLOW_FEN:1");
    let warned = |folder: &mut Folder| {
        let staged = folder.stage(&last).expect("the last one");
        staged
            .diagnostics
            .iter()
            .any(|d| d.code == "PERSON_USED_BY_NUMBER")
    };
    for (lines, want) in [
        ("\tlock; removeobject 2\n", true),
        ("\tremoveobject SOMEONE\n", true),
        ("\t.set A, 1; .set GIRL, 2\n\tremoveobject GIRL\n", true),
        ("\tlock; removeobject 1\n", false),
    ] {
        let mut folder = emerald();
        folder.edit(SCRIPTS, "\tlock\n", lines);
        assert_eq!(warned(&mut folder), want, "{lines}");
    }
    for (body, want) in [
        ("lock removeobject(2) end", true),
        ("lock removeobject(1) end", false),
    ] {
        let mut folder = emerald();
        folder.put(PORY, format!("script A {{ {body} }}\n"));
        assert_eq!(warned(&mut folder), want, "{body}");
    }
}

#[test]
fn a_name_c_code_uses_is_pointed_out_when_it_goes() {
    let rename = update(
        "map_events",
        "MAP_HOLLOW_FEN:0",
        [("local_id", text("LOCALID_GUARD"))],
    );
    let notes = |c: &str, change: &AuthoringMutation| {
        let mut folder = emerald();
        let [from, to] = NAME_KEEPER;
        folder.edit(HOLLOW, from, to);
        let [from, to] = NAME_GIRL;
        folder.edit(HOLLOW, from, to);
        folder.put("src/field/fen.c", c);
        let staged = folder.stage(change).expect("stage");
        let named = staged
            .diagnostics
            .into_iter()
            .filter(|d| d.code == "PERSON_USED_IN_C");
        named
            .map(|d| d.constraints["used_by"].clone())
            .collect::<Vec<_>>()
    };
    let used = "void Fen(void) { Move(LOCALID_KEEPER); }\n";
    let first = delete("map_events", "MAP_HOLLOW_FEN:0");
    assert_eq!(notes(used, &rename), ["src/field/fen.c"]);
    assert_eq!(notes(used, &first), ["src/field/fen.c"]);
    assert_eq!(
        notes("// LOCALID_KEEPER\nint LOCALID_KEEPERS;\n", &rename),
        [""; 0]
    );
}

#[test]
fn a_search_of_c_code_that_cannot_finish_says_so() {
    let mut folder = emerald();
    let [from, to] = NAME_KEEPER;
    folder.edit(HOLLOW, from, to);
    for n in 0..=MOST_FILES {
        folder.put(&format!("src/made_up_{n}.c"), "");
    }
    let rename = update(
        "map_events",
        "MAP_HOLLOW_FEN:0",
        [("local_id", text("LOCALID_GUARD"))],
    );
    let staged = folder.stage(&rename).expect("stage");
    assert_eq!(staged.diagnostics[0].code, "C_SEARCH_INCOMPLETE");
    assert_eq!(staged.diagnostics[0].severity, DiagnosticSeverity::Warning);
}

#[test]
fn a_map_tool_that_only_mentions_names_in_a_comment_ignores_them() {
    let mut folder = emerald();
    folder.put(MAP_TOOL, "// \"local_id\" isn't read yet\nint main() {}\n");
    let name = update(
        "map_events",
        "MAP_HOLLOW_FEN:0",
        [("local_id", text("LOCALID_NEW"))],
    );
    assert_eq!(codes(folder.stage(&name)), ["LOCAL_ID_UNSUPPORTED"]);
}

#[test]
fn an_unchanged_place_outside_the_map_is_left_as_it_is() {
    let mut folder = emerald();
    folder.edit(HOLLOW, "\"x\": 3,", "\"x\": -3,");
    let edit = [("x", FieldValue::I16(-3)), ("y", FieldValue::I16(5))];
    folder
        .stage(&update("map_events", "MAP_HOLLOW_FEN:0", edit))
        .expect("stage");
    assert!(
        folder.text(HOLLOW).contains("\"x\": -3,"),
        "{}",
        folder.text(HOLLOW)
    );
}

#[test]
fn a_poryscript_block_is_not_taken_for_a_command() {
    let last = delete("map_events", "MAP_HOLLOW_FEN:1");
    let first = delete("map_events", "MAP_HOLLOW_FEN:0");
    let [from, to] = NAME_GIRL;
    for head in [
        "movement Fen_Steps",
        "movement(local) Fen_Steps",
        "movement (global) Fen_Steps",
        "movement\nFen_Steps",
    ] {
        let mut folder = emerald();
        folder.put(PORY, format!("{head} {{\n    walk_down\n}}\n"));
        assert_eq!(notes(folder.clone().stage(&last)), [""; 0], "{head}");
        folder.edit(HOLLOW, from, to);
        assert_eq!(notes(folder.stage(&first)), ["IDS_MOVED"], "{head}");
    }
    for block in [
        "script movement_a { removeobject(2) }\n",
        "script(local) A { lock applymovement(2, Fen_Steps) end }\n",
        "mapscripts A { MAP_SCRIPT_ON_LOAD { removeobject(2) } }\n",
        "raw `\nA::\n\tremoveobject 2\n`\n",
    ] {
        let mut folder = emerald();
        folder.put(PORY, block);
        let found = notes(folder.stage(&last));
        assert_eq!(found, ["PERSON_USED_BY_NUMBER"], "{block}");
    }
}

#[test]
fn a_script_file_of_unclosed_brackets_does_not_take_long() {
    let last = delete("map_events", "MAP_HOLLOW_FEN:1");
    let named: String = (0..8_000)
        .map(|n| format!("const A{n} = 1\nremoveobject(A{n})\n"))
        .collect();
    for (what, text) in [
        (
            "brackets",
            format!("script A {{ {} }}", "a(,".repeat(40_000)),
        ),
        (
            "nested",
            format!(
                "script A {{ {}{} }}",
                "a(".repeat(15_000),
                ")".repeat(15_000)
            ),
        ),
        ("names", named),
    ] {
        let mut folder = emerald();
        folder.put(PORY, text);
        let started = std::time::Instant::now();
        assert_eq!(notes(folder.stage(&last)), [""; 0], "{what}");
        let took = started.elapsed();
        // Far more than it takes, as other tests keep the computer busy.
        assert!(
            took < std::time::Duration::from_secs(15),
            "{what}: {took:?}"
        );
    }
}

#[test]
fn a_named_persons_generated_number_does_not_block_deleting_an_earlier_one() {
    let [from, to] = NAME_GIRL;
    let first = delete("map_events", "MAP_HOLLOW_FEN:0");
    for (lines, header, used) in [
        ("\tremoveobject LOCALID_GIRL\n", true, false),
        ("\tremoveobject 2\n", true, true),
        ("\tremoveobject OTHER\n", true, true),
        (
            "\t.set LOCALID_GIRL, 2\n\tremoveobject LOCALID_GIRL\n",
            false,
            true,
        ),
    ] {
        let mut folder = emerald();
        folder.edit(HOLLOW, from, to);
        folder.edit(SCRIPTS, "\tlock\n", lines);
        if header {
            let ids = "#define LOCALID_GIRL 2\n#define OTHER 2\n";
            folder.put("include/constants/map_event_ids.h", ids);
        }
        let found = codes(folder.stage(&first));
        assert_eq!(found == ["PERSON_IN_USE"], used, "{lines}");
    }
}

#[test]
fn a_name_headers_use_is_pointed_out_but_not_the_header_that_defines_it() {
    let rename = update(
        "map_events",
        "MAP_HOLLOW_FEN:0",
        [("local_id", text("LOCALID_GUARD"))],
    );
    let found = |path: &str, c: &str| {
        let mut folder = emerald();
        let [from, to] = NAME_KEEPER;
        folder.edit(HOLLOW, from, to);
        folder.put(path, c);
        notes(folder.stage(&rename))
    };
    let used = "#define WHO LOCALID_KEEPER\n";
    assert_eq!(found("include/fen.h", used), ["PERSON_USED_IN_C"]);
    assert_eq!(found("src/v1.2/fen.h", used), ["PERSON_USED_IN_C"]);
    let made = "// made by the map tool\n#define LOCALID_KEEPER 1\n";
    let made_in = "include/constants/made_up_ids.h";
    assert_eq!(found(made_in, made), [""; 0]);
    let deep = format!("src{}/fen.c", "/a".repeat(40));
    // The old name may be in use, and the new one taken.
    assert_eq!(found(&deep, ""), ["C_SEARCH_INCOMPLETE"; 2]);
}
