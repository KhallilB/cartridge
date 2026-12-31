//! Uses in every script the game builds from, and what a delete says it didn't check.

use super::*;

const MAIN: &str = "data/event_scripts.s";
const SCRIPTS: &str = "data/maps/HollowFen/scripts.inc";
const TOWER_SCRIPTS: &str = "data/maps/TidalTower/scripts.inc";
const MACROS: &str = "asm/macros/event.inc";

/// Nothing uses the tower's last door, and both people on the fen have names.
fn folder() -> Folder {
    let mut folder = emerald();
    let to_last = "\"dest_warp_id\": \"1\"";
    folder.edit(HOLLOW, to_last, "\"dest_warp_id\": \"0\"");
    for (who, name) in [("MOTH_KEEPER", "KEEPER"), ("LAMP_GIRL", "GIRL")] {
        let look = format!("\"graphics_id\": \"OBJ_EVENT_GFX_{who}\"");
        let named = format!("\"local_id\": \"LOCALID_{name}\", {look}");
        folder.edit(HOLLOW, &look, &named);
    }
    folder
}

fn script(lines: &str) -> Folder {
    let mut folder = folder();
    folder.edit(SCRIPTS, "\tlock\n", lines);
    folder
}

fn door() -> AuthoringMutation {
    delete("map_warps", "MAP_TIDAL_TOWER:1")
}

fn first() -> AuthoringMutation {
    delete("map_events", "MAP_HOLLOW_FEN:0")
}

fn last() -> AuthoringMutation {
    delete("map_events", "MAP_HOLLOW_FEN:1")
}

/// The code a change is refused with, or each one it warns with.
fn answer(folder: &Folder, change: &AuthoringMutation) -> Vec<String> {
    match folder.clone().stage(change) {
        Ok(staged) => notes(Ok(staged)),
        Err(problems) => codes::<()>(Err(problems)),
    }
}

/// The one warning with this code.
fn warning(folder: &Folder, change: &AuthoringMutation, code: &str) -> AuthoringDiagnostic {
    let staged = folder.clone().stage(change).expect("stage");
    let mut found = staged.diagnostics.into_iter().filter(|d| d.code == code);
    let one = found.next().unwrap_or_else(|| panic!("no {code}"));
    assert_eq!(found.next(), None);
    assert_eq!(one.severity, DiagnosticSeverity::Warning);
    one
}

#[test]
fn a_use_counts_in_every_file_the_game_includes() {
    assert_eq!(answer(&folder(), &door()), [""; 0]);
    assert_eq!(answer(&folder(), &last()), [""; 0]);
    let rename = [("local_id", text("LOCALID_GUARD"))];
    let rename = update("map_events", "MAP_HOLLOW_FEN:1", rename);
    let uses = "Mill::\n\twarp MAP_TIDAL_TOWER, 1, 3, 3\n\tremoveobject LOCALID_GIRL\n\tend\n";
    for path in [
        "data/scripts/mill.inc",
        "data/custom/mill.inc",
        "data/scripts/north/mill.inc",
        "data/maps/HollowFen/more.inc",
        "data/custom/mill.s",
    ] {
        let include = format!("\t.include \"{path}\"\n");
        let mut direct = folder();
        direct.put(MAIN, include.clone());
        direct.put(path, uses);
        let mut deeper = folder();
        deeper.put(MAIN, "#include \"data/custom/all.inc\"\n");
        deeper.put("data/custom/all.inc", format!("{include}{include}"));
        deeper.put(path, uses);
        let mut pory = direct.clone();
        if let Some(stem) = path.strip_suffix(".inc") {
            pory.files.remove(path);
            pory.put(&format!("{stem}.pory"), format!("raw `\n{uses}`\n"));
        }
        for folder in [direct, deeper, pory] {
            assert_eq!(answer(&folder, &door()), ["DOOR_STILL_USED"], "{path}");
            assert_eq!(answer(&folder, &last()), ["PERSON_IN_USE"], "{path}");
            assert_eq!(answer(&folder, &rename), ["PERSON_IN_USE"], "{path}");
        }
    }
}

#[test]
fn nobody_goes_while_a_script_file_cannot_be_read() {
    let rename = [("local_id", text("LOCALID_GUARD"))];
    let rename = update("map_events", "MAP_HOLLOW_FEN:1", rename);
    let here = "data/custom/mill.inc";
    let include = format!("\n\t.include \"{here}\"\n");
    let loops: String = (0..40).map(|n| format!("{n}/")).collect();
    for (main, text, at) in [
        (include.as_str(), None, (MAIN, "2")),
        (
            "\t.set A, 1; .include \"data/gone.inc\"\n",
            None,
            (MAIN, "1"),
        ),
        ("\t.include WHERE\n", None, (MAIN, "1")),
        (include.as_str(), Some("\n/* oops\n"), (here, "2")),
    ] {
        let mut folder = folder();
        folder.put(MAIN, main);
        if let Some(text) = text {
            folder.put(here, text);
        }
        for change in [door(), last(), first(), rename.clone()] {
            let found = folder.clone().stage(&change).expect_err(main);
            assert_eq!(found[0].code, "UNSUPPORTED_SOURCE_LAYOUT", "{main}");
            let place = (
                &*found[0].constraints["file"],
                &*found[0].constraints["line"],
            );
            assert_eq!(place, at, "{main}");
        }
        // Moving someone needs no answer about scripts.
        let step = update(
            "map_events",
            "MAP_HOLLOW_FEN:1",
            [("x", FieldValue::I16(2))],
        );
        folder.stage(&step).expect("moved");
    }
    let mut odd = folder();
    odd.put(MAIN, include.clone());
    odd.files.insert(here.into(), vec![0xff, 0xfe]);
    assert_eq!(answer(&odd, &door()), ["UNSUPPORTED_SOURCE_LAYOUT"]);
    // Files that include each other end somewhere, and C headers are looked at with the C code.
    let mut round = folder();
    round.put(MAIN, format!("#include \"constants/gone.h\"\n{include}"));
    round.put(here, format!("\t.include \"{MAIN}\"\n{include}@ {loops}\n"));
    assert_eq!(answer(&round, &door()), [""; 0]);
    let mut none = folder();
    none.files.remove(MAIN);
    assert!(none.stage(&door()).is_err());
}

#[test]
fn a_use_inside_a_macro_counts_where_the_macro_is_used() {
    let own = "\t.macro go_in map:req, door:req\n\twarp \\map, \\door\n\t.endm\n\t.macro go_tower\n\tgo_in MAP_TIDAL_TOWER, 1\n\t.endm\n\t.macro go_back door=0\n\twarp MAP_TIDAL_TOWER, \\door\n\t.endm\n\t.macro bye who:req, how\n\tlock\n\tremoveobject \\who\n\t.endm\n\t.macro bye_girl\n\tremoveobject LOCALID_GIRL\n\t.endm\n\t.macro meet localIdA:req, trainer, localIdB\n\t.byte \\localIdA\n\t.endm\n\t.macro round\n\tround\n\t.endm\n";
    let named = "\t.macro formatwarp map:req, a, b, c\n\tmap \\map\n\t.byte \\a, \\b, \\c\n\t.endm\n\t.macro warphole map:req, a, b, c\n\tformatwarp \\map, \\a, \\b, \\c\n\t.endm\n";
    for (line, used) in [
        ("go_in MAP_TIDAL_TOWER, 1", true),
        ("go_in MAP_TIDAL_TOWER, 0", false),
        ("go_in MAP_HOLLOW_FEN, 1", false),
        ("go_in door=1, map=MAP_TIDAL_TOWER", true),
        ("go_tower", true),
        ("go_back", false),
        ("go_back 1", true),
        ("warp map=MAP_TIDAL_TOWER, a=1", true),
        ("warp a=1, map=MAP_TIDAL_TOWER", true),
        ("warp map=MAP_TIDAL_TOWER, a=3, b=3", false),
        ("warphole MAP_TIDAL_TOWER, 3, 3", false),
        ("warphole MAP_TIDAL_TOWER", false),
        ("warphole MAP_TIDAL_TOWER, 1", true),
        (".byte '@'; warp MAP_TIDAL_TOWER, 1", true),
        (".byte '\"'; warp MAP_TIDAL_TOWER, 1", true),
    ] {
        let mut folder = script(&format!("\t{line}\n"));
        let before = folder.text(MACROS).to_string();
        folder.put(MACROS, before + own + named);
        let want: &[&str] = if used { &["DOOR_STILL_USED"] } else { &[] };
        assert_eq!(answer(&folder, &door()), want, "{line}");
    }
    for (line, for_last, for_first) in [
        (
            "bye 2",
            vec!["PERSON_USED_BY_NUMBER"],
            vec!["PERSON_IN_USE"],
        ),
        ("bye 1", vec![], vec!["PERSON_IN_USE"]),
        ("bye_girl", vec!["PERSON_IN_USE"], vec!["IDS_MOVED"]),
        (
            "meet 0, 1, 2",
            vec!["PERSON_USED_BY_NUMBER"],
            vec!["PERSON_IN_USE"],
        ),
        (
            "trainerbattle 0, TRAINER_WREN, 2, A, B",
            vec!["PERSON_USED_BY_NUMBER"],
            vec!["PERSON_IN_USE"],
        ),
        (
            "trainerbattle 0, TRAINER_WREN, 0, A, B",
            vec![],
            vec!["IDS_MOVED"],
        ),
        (
            "round",
            vec!["SCRIPT_USE_NOT_CHECKED"],
            vec!["IDS_MOVED", "SCRIPT_USE_NOT_CHECKED"],
        ),
    ] {
        let mut folder = script(&format!("\t{line}\n"));
        let before = folder.text(MACROS).to_string();
        // The name inside a macro counts even where nothing uses the macro.
        let own = own.replace(
            if line == "bye_girl" {
                "-"
            } else {
                "LOCALID_GIRL"
            },
            "9",
        );
        folder.put(MACROS, before + &own);
        assert_eq!(answer(&folder, &last()), for_last, "{line}");
        let mut found = answer(&folder, &first());
        found.sort();
        assert_eq!(found, for_first, "{line}");
    }
}

#[test]
fn the_scripts_a_map_runs_are_more_than_its_own_file() {
    let steps = "TidalTower_Script::\n\tremoveobject 2\n\tend\n";
    let borrowed = |owner: &str| {
        let mut folder = folder();
        let borrow = format!("\"shared_scripts_map\": \"{owner}\",\n  \"layout\"");
        folder.edit(HOLLOW, "\"layout\"", &borrow);
        folder.put(TOWER_SCRIPTS, steps);
        folder
    };
    for owner in ["TidalTower", "MAP_TIDAL_TOWER"] {
        let folder = borrowed(owner);
        assert_eq!(answer(&folder, &first()), ["PERSON_IN_USE"]);
        assert_eq!(answer(&folder, &last()), ["PERSON_USED_BY_NUMBER"]);
    }
    let common = "Far::\n\tremoveobject 2\n\tend\nCommon::\n\tlock\n\tcall Deep\n\tend\nDeep::\n\tremoveobject 2\n\treturn\n";
    for (line, used) in [
        ("\tcall Common\n", true),
        ("\tcall Far\n", true),
        ("\tlock\n", false),
    ] {
        let mut folder = script(line);
        folder.put("data/scripts/common.inc", common);
        folder.put(TOWER_SCRIPTS, steps);
        let want = if used { "PERSON_IN_USE" } else { "IDS_MOVED" };
        assert_eq!(answer(&folder, &first()), [want], "{line}");
    }
    // Someone here runs a script from another map's file, which goes on into the next one.
    let mut talks = folder();
    talks.put(TOWER_SCRIPTS, format!("Other::\n\tlock\n{steps}"));
    let own = "\"script\": \"HollowFen_EventScript_Keeper\"";
    talks.edit(HOLLOW, own, "\"script\": \"Other\"");
    assert_eq!(answer(&talks, &first()), ["PERSON_IN_USE"]);
}

#[test]
fn a_clone_counts_whatever_its_number_is_called() {
    for (target, for_first, for_last) in [
        ("2", "PERSON_IN_USE", Some("PERSON_IN_USE")),
        ("OTHER", "PERSON_IN_USE", Some("PERSON_IN_USE")),
        ("ONE", "PERSON_IN_USE", None),
        ("NOBODY_KNOWS", "PERSON_IN_USE", Some("PERSON_IN_USE")),
        ("LOCALID_KEEPER", "PERSON_IN_USE", None),
    ] {
        let mut folder = folder();
        folder.put("include/constants/o.h", "#define OTHER 2\n#define ONE 1\n");
        let clone = format!("\"object_events\": [{{\"type\": \"clone\", \"graphics_id\": \"OBJ_EVENT_GFX_LAMP_GIRL\", \"x\": 1, \"y\": 1, \"target_local_id\": \"{target}\", \"target_map\": \"MAP_HOLLOW_FEN\"}}]");
        folder.edit(TOWER, "\"object_events\": []", &clone);
        assert_eq!(answer(&folder, &first()), [for_first], "{target}");
        let want: Vec<_> = for_last.into_iter().collect();
        assert_eq!(answer(&folder, &last()), want, "{target}");
    }
}

#[test]
fn a_delete_says_what_was_not_checked() {
    let code = "C_CODE_NOT_CHECKED";
    for change in [door(), first(), last()] {
        let message = warning(&folder(), &change, code).message;
        assert!(message.contains("C code"), "{message}");
    }
    for text in [
        "void Go(void) { Leave(MAP_GROUP(MAP_TIDAL_TOWER), MAP_NUM(MAP_TIDAL_TOWER), 1); }\n",
        "void Go(void) { Leave(MAP_GROUP(TIDAL_TOWER), MAP_NUM(TIDAL_TOWER), 1); }\n",
    ] {
        let mut folder = folder();
        folder.put("src/fen.c", text);
        folder.put(
            "include/constants/map_groups.h",
            "enum { MAP_TIDAL_TOWER = 1 };\n",
        );
        let found = warning(&folder, &door(), code);
        assert_eq!(found.constraints["used_by"], "src/fen.c");
        assert!(found.message.contains("src/fen.c"), "{}", found.message);
        let other = warning(&folder, &last(), code);
        assert!(!other.constraints.contains_key("used_by"));
    }
    let mut unread = folder();
    unread.put(&format!("src{}/fen.c", "/a".repeat(40)), "");
    let message = warning(&unread, &door(), code).message;
    assert!(message.contains("every"), "{message}");

    let code = "SCRIPT_PERSON_UNKNOWN";
    let uses = "\tsetvar VAR_FEN_STATE, 2\n\tapplymovement VAR_FEN_STATE, Steps\n";
    let found = warning(&script(uses), &last(), code);
    assert_eq!(found.constraints["used_by"], SCRIPTS);
    assert!(found.message.contains("VAR_FEN_STATE"), "{}", found.message);
    warning(&script(uses), &first(), code);
    let talked = script("\tapplymovement VAR_LAST_TALKED, Steps\n");
    assert_eq!(answer(&talked, &last()), [""; 0], "whoever runs the script");
}

#[test]
fn a_persons_name_in_a_data_file_is_pointed_out() {
    let mut folder = folder();
    let places = "{\"places\": [{\"map\": \"MAP_HOLLOW_FEN\", \"npc\": \"LOCALID_GIRL\"}]}";
    folder.put("src/data/places.json", places);
    assert_eq!(answer(&folder, &last()), ["PERSON_USED_IN_C"]);
}

#[test]
fn a_new_name_is_free_only_when_nothing_uses_it() {
    let named = update(
        "map_events",
        "MAP_HOLLOW_FEN:1",
        [("local_id", text("LOCALID_NEW"))],
    );
    assert_eq!(answer(&folder(), &named), [""; 0]);
    for (path, before) in [
        (SCRIPTS, "\t.set LOCALID_NEW, 5\n"),
        ("include/other.h", "#define LOCALID_NEW 9\n"),
        ("include/constants/deep/ids.h", "#define LOCALID_NEW 9\n"),
        ("src/fen.c", "enum { LOCALID_NEW };\n"),
    ] {
        let mut folder = folder();
        folder.put(path, before);
        assert_eq!(answer(&folder, &named), ["INVALID_LOCAL_ID"], "{path}");
    }
}

#[test]
fn a_map_that_borrows_people_by_id_counts_too() {
    for owner in ["HollowFen", "MAP_HOLLOW_FEN"] {
        let mut folder = folder();
        let borrow = format!("\"shared_events_map\": \"{owner}\",\n  \"layout\"");
        folder.edit(TOWER, "\"layout\"", &borrow);
        let mut used = folder.clone();
        used.put(
            TOWER_SCRIPTS,
            "TidalTower_Script::\n\tremoveobject 2\n\tend\n",
        );
        assert_eq!(answer(&folder, &last()), ["SHARED_MAP_EVENTS"], "{owner}");
        let both = ["SHARED_MAP_EVENTS", "PERSON_USED_BY_NUMBER"];
        assert_eq!(answer(&used, &last()), both, "{owner}");
        assert_eq!(answer(&used, &first()), ["PERSON_IN_USE"], "{owner}");
    }
}
