//! One row for each way a project can use a door, a person or a name. None may be accepted silently.

use super::*;

const MAIN: &str = "data/event_scripts.s";
const SCRIPTS: &str = "data/maps/HollowFen/scripts.inc";
const MACROS: &str = "asm/macros/event.inc";
const EXTRA: &str = "data/extra.s";
const UNSURE: &str = "SCRIPT_USE_NOT_CHECKED";
const JOINED: &str = "NAME_MAY_BE_JOINED";

/// What is added to files, by path. `HERE` stands for the script the fen's keeper runs.
type Added<'a> = &'a [(&'a str, &'a str)];
const HERE: &str = "here";

/// Nothing uses the tower's last door, and both people on the fen have names.
fn folder(added: Added<'_>) -> Folder {
    let mut folder = emerald();
    let to_last = "\"dest_warp_id\": \"1\"";
    folder.edit(HOLLOW, to_last, "\"dest_warp_id\": \"0\"");
    for (who, name) in [("MOTH_KEEPER", "KEEPER"), ("LAMP_GIRL", "GIRL")] {
        let look = format!("\"graphics_id\": \"OBJ_EVENT_GFX_{who}\"");
        let named = format!("\"local_id\": \"LOCALID_{name}\", {look}");
        folder.edit(HOLLOW, &look, &named);
    }
    for (path, text) in added {
        if *path == HERE {
            folder.edit(SCRIPTS, "\tlock\n", text);
            continue;
        }
        let old = folder.files.get(*path).cloned().unwrap_or_default();
        folder.put(path, String::from_utf8(old).expect("text") + text);
    }
    folder
}

fn answer(added: Added<'_>, change: &AuthoringMutation) -> Vec<String> {
    match folder(added).stage(change) {
        Ok(staged) => notes(Ok(staged)),
        Err(problems) => codes::<()>(Err(problems)),
    }
}

/// Runs every row before failing, so one run shows each form that is missed.
fn check(change: &AuthoringMutation, rows: &[(&str, Added<'_>, &[&str])]) {
    let wrong = rows.iter().filter_map(|(what, added, want)| {
        let got = answer(added, change);
        (got != *want).then(|| format!("{what}: {got:?}, not {want:?}"))
    });
    let wrong: Vec<_> = wrong.collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn rename(to: &str) -> AuthoringMutation {
    let change = [("local_id", text(to))];
    update("map_events", "MAP_HOLLOW_FEN:1", change)
}

#[test]
fn every_way_to_lead_to_a_door_counts() {
    let used: &[&str] = &["DOOR_STILL_USED"];
    let unsure: &[&str] = &[UNSURE];
    let tower = "include/fen.h";
    let include = "\t.include \"data/more/a.inc\"\n";
    let own = "\t.macro travel where:req, which:req\n\t.byte 0x39\n\tmap \\where\n\t.byte \\which\n\t.endm\n\t.macro warpfade how:req, where:req, which:req\n\t.byte \\how\n\twarp \\where, \\which\n\t.endm\n";
    check(
        &delete("map_warps", "MAP_TIDAL_TOWER:1"),
        &[
            ("nothing", &[], &[]),
            ("another map", &[(HERE, "\twarp MAP_HOLLOW_FEN, 1\n")], &[]),
            ("another door", &[(HERE, "\twarp MAP_TIDAL_TOWER, 0\n")], &[]),
            ("a place", &[(HERE, "\twarp MAP_TIDAL_TOWER, 3, 3\n")], &[]),
            ("a map's other name in a header", &[(tower, "#define TOWER MAP_TIDAL_TOWER\n"), (HERE, "\twarp TOWER, 1\n")], used),
            ("in brackets", &[(tower, "#define TOWER (MAP_TIDAL_TOWER)\n"), (HERE, "\twarp TOWER, 1\n")], used),
            ("through two names", &[(tower, "#define TALL MAP_TIDAL_TOWER\n"), ("include/constants/deep/b.h", "#define TOWER TALL\n"), (HERE, "\twarp TOWER, 1\n")], used),
            (".set in another script", &[("data/scripts/a.inc", "\t.set TOWER, MAP_TIDAL_TOWER\n"), (HERE, "\twarp TOWER, 1\n")], used),
            ("another name for another map", &[(tower, "#define TOWER MAP_HOLLOW_FEN\n"), (HERE, "\twarp TOWER, 1\n")], &[]),
            ("a name nobody defines", &[(HERE, "\twarp SOMEWHERE, 1\n")], unsure),
            ("a plain number", &[(HERE, "\twarp 1, 1\n")], used),
            ("a plain number for another map", &[(HERE, "\twarp 0, 1\n")], &[]),
            ("a group and a number", &[(HERE, "\twarp MAP_GROUP(TIDAL_TOWER), MAP_NUM(TIDAL_TOWER), 1\n")], used),
            ("a group and a number of another name", &[(tower, "#define TOWER MAP_TIDAL_TOWER\n"), (HERE, "\twarp MAP_GROUP(TOWER), MAP_NUM(TOWER), 1, 3, 3\n")], used),
            ("three arguments, not known", &[(HERE, "\twarpfade 1, MAP_TIDAL_TOWER, 1\n")], used),
            ("three arguments, written out", &[(MACROS, own), (HERE, "\twarpfade 1, MAP_TIDAL_TOWER, 1\n")], used),
            ("three arguments, another door", &[(MACROS, own), (HERE, "\twarpfade 1, MAP_TIDAL_TOWER, 0\n")], &[]),
            ("the door before the map", &[(HERE, "\twarpto 1, MAP_TIDAL_TOWER\n")], unsure),
            ("a macro with the door later", &[(MACROS, "\t.macro warpslow where:req, how:req, which:req\n\t.byte 0x39, \\how\n\tmap \\where\n\t.byte \\which\n\t.endm\n"), (HERE, "\twarpslow MAP_TIDAL_TOWER, 0, 1\n")], unsure),
            ("a macro that writes bytes", &[(MACROS, own), (HERE, "\ttravel MAP_TIDAL_TOWER, 1\n")], unsure),
            ("a command nobody defines", &[(HERE, "\ttravel MAP_TIDAL_TOWER, 1\n")], unsure),
            ("plain data", &[(HERE, "\t.byte MAP_GROUP(TIDAL_TOWER), MAP_NUM(TIDAL_TOWER), 1\n")], unsure),
            ("a whole command in a header", &[(tower, "#define CLIMB warp MAP_TIDAL_TOWER, 1\n"), (HERE, "\tCLIMB\n")], used),
            ("a command with brackets in a header", &[(tower, "#define CLIMB(to) warp MAP_TIDAL_TOWER, to\n"), (HERE, "\tCLIMB(1)\n")], used),
            ("lines joined", &[(HERE, "\twarp MAP_TIDAL_TOWER, \\\n\t\t1\n")], used),
            ("lines joined, Windows endings", &[(HERE, "\twarp MAP_TIDAL_TOWER, \\\r\n\t\t1\r\n")], used),
            ("upper case", &[(HERE, "\tWARP MAP_TIDAL_TOWER, 1\n")], used),
            ("after a second label", &[(HERE, "A: B: warp MAP_TIDAL_TOWER, 1\n")], used),
            ("in asm", &[("asm/x.s", "\twarp MAP_TIDAL_TOWER, 1\n")], used),
            ("deeper in asm", &[("asm/a/b/x.inc", "\twarp MAP_TIDAL_TOWER, 1\n")], used),
            ("in another built file", &[(EXTRA, "\twarp MAP_TIDAL_TOWER, 1\n")], used),
            ("in a file another built file includes", &[(EXTRA, include), ("data/more/a.inc", "\twarp MAP_TIDAL_TOWER, 1\n")], used),
            ("in what the map tool made", &[(EXTRA, "\t.include \"data/maps/HollowFen/events.inc\"\n\t.include \"data/maps/groups.inc\"\n"), ("data/maps/HollowFen/events.inc", "\twarp_def 1, 1, 0, 1, MAP_TIDAL_TOWER\n")], &[]),
        ],
    );
}

#[test]
fn every_way_to_use_someone_by_number_counts() {
    let used: &[&str] = &["PERSON_USED_BY_NUMBER"];
    let unsure: &[&str] = &[UNSURE];
    let own = "\t.macro shove who:req\n\t.byte 0x99\n\t.2byte \\who\n\t.endm\n\t.macro shove_two\n\t.byte 0x99\n\t.2byte 2\n\t.endm\n\t.macro wait_for time:req\n\t.byte 0x28\n\t.2byte \\time\n\t.endm\n";
    let far = "data/scripts/far.inc";
    let away = "Far::\n\tremoveobject 2\n\tend\n";
    let all = |last: &str| format!("Own_End::\n\tlock\n{last}");
    let falls = |last: &str| all(last) + "\nNext_One::\n\tremoveobject 2\n\tend\n";
    let common = "data/scripts/common.inc";
    let reach = "\tcall Own_End\n\tend\n";
    let near = "\t.include \"data/scripts/common.inc\"\n";
    let after = "\t.include \"data/scripts/common.inc\"\n\t.include \"data/scripts/far.inc\"\n";
    check(
        &delete("map_events", "MAP_HOLLOW_FEN:1"),
        &[
            ("nothing", &[], &[]),
            ("everyday commands", &[(HERE, "\tdelay 2\n\tsetvar VAR_FEN_STATE, 2\n\tmsgbox Hello, 2\n\tgoto_if_eq VAR_FEN_STATE, 2, Hello\n\tgiveitem ITEM_LAMP_OIL, 2\n\twarp MAP_TIDAL_TOWER, 2, 2\n")], &[]),
            ("everyday data", &[(HERE, "\tend\nMart::\n\t.2byte ITEM_LAMP_OIL\n\t.2byte ITEM_NONE\nSteps::\n\twalk_down\n\tstep_end\nTable::\n\tmap_script_2 VAR_FEN_STATE, 2, Hello\n\t.2byte 0\n")], &[]),
            ("a map's other name in a header", &[("include/fen.h", "#define THE_FEN MAP_HOLLOW_FEN\n"), (common, "A::\n\tremoveobject 2, THE_FEN\n")], used),
            ("the map as a number", &[(common, "A::\n\tremoveobject 2, 0\n")], used),
            ("a map nobody defines", &[(common, "A::\n\tremoveobject 2, MAP_SOMEWHERE\n")], unsure),
            ("steps are not a map", &[(common, "A::\n\tapplymovement 2, A_Steps\nA_Steps:\n\tstep_end\n")], &[]),
            ("a number's name in a header", &[("include/fen.h", "#define THE_GIRL 2\n"), (HERE, "\tremoveobject THE_GIRL\n")], used),
            ("a sum in a header", &[("include/fen.h", "#define THE_GIRL (1 + 1)\n"), (HERE, "\tremoveobject THE_GIRL\n")], used),
            ("another number's name in a header", &[("include/fen.h", "#define THE_KEEPER 1\n"), (HERE, "\tremoveobject THE_KEEPER\n")], &[]),
            ("a number set in another script", &[(common, "\t.set THE_GIRL, 2\n"), (HERE, "\tremoveobject THE_GIRL\n")], used),
            ("the same name, set here", &[(common, "\t.set THE_ONE, 2\n"), (HERE, "\t.set THE_ONE, 1\n\tremoveobject THE_ONE\n")], &[]),
            ("a macro that writes bytes", &[(MACROS, own), (HERE, "\tshove 2\n")], unsure),
            ("a macro with someone second", &[(MACROS, "\t.macro nudge_object way:req, who:req\n\t.byte 0x99, \\way\n\t.2byte \\who\n\t.endm\n"), (HERE, "\tnudge_object 1, 2\n")], unsure),
            ("a macro that writes bytes for someone else", &[(MACROS, own), (HERE, "\tshove 1\n")], &[]),
            ("a macro that writes someone's bytes", &[(MACROS, own), (HERE, "\tshove_two\n")], unsure),
            ("a command nobody defines", &[(HERE, "\tshove 2\n")], unsure),
            ("a command nobody defines, on this map", &[(common, "A::\n\tshove 2, MAP_HOLLOW_FEN\n")], unsure),
            ("plain data", &[(HERE, "\t.byte 0x55\n\t.2byte 2\n")], unsure),
            ("a whole command in a header", &[("include/fen.h", "#define BYE removeobject 2\n"), (HERE, "\tBYE\n")], used),
            ("lines joined", &[(HERE, "\tremoveobject \\\n\t\t2\n")], used),
            ("upper case", &[(HERE, "\tREMOVEOBJECT 2\n")], used),
            ("in asm", &[("asm/x.s", "\tremoveobject 2, MAP_HOLLOW_FEN\n")], used),
            ("in a file another built file includes", &[(EXTRA, "\t.include \"data/more/a.inc\"\n"), ("data/more/a.inc", "\tremoveobject 2, MAP_HOLLOW_FEN\n")], used),
            ("called", &[(far, away), (HERE, "\tcall Far\n")], used),
            ("called in asm", &[("asm/x.s", away), (HERE, "\tcall Far\n")], used),
            ("called by another name", &[(far, away), ("include/fen.h", "#define NEXT Far\n"), (HERE, "\tcall NEXT\n")], used),
            ("called by a macro", &[(far, away), (MACROS, "\t.macro finish\n\tgoto Far\n\t.endm\n"), (HERE, "\tfinish\n")], used),
            ("called by a name a macro joins", &[(far, away), (MACROS, "\t.macro finish who:req\n\tgoto F\\who\\()r\n\t.endm\n"), (HERE, "\tfinish a\n")], used),
            ("not called", &[(far, away)], &[]),
            ("called after ;", &[(far, "A::\n\tlock; Far:: removeobject 2\n\tend\n"), (HERE, "\tcall Far\n")], used),
            ("a second label on one line", &[(far, "A::\n\tend\nB:: Far:: removeobject 2\n\tend\n"), (HERE, "\tcall Far\n")], used),
            ("ends", &[(MAIN, near), (common, &falls("\tend\n")), (HERE, reach)], &[]),
            ("runs on", &[(MAIN, near), (common, &falls("")), (HERE, reach)], used),
            ("ends in #if", &[(MAIN, near), (common, &falls("#if X\n\tend\n#endif\n")), (HERE, reach)], used),
            ("ends in .if", &[(MAIN, near), (common, &falls("\t.if X\n\tend\n\t.endif\n")), (HERE, reach)], used),
            (".set last", &[(MAIN, near), (common, &falls("\t.set X, 1\n")), (HERE, reach)], used),
            ("ends, then .set", &[(MAIN, near), (common, &falls("\tend\n\t.set X, 1\n")), (HERE, reach)], &[]),
            ("an unknown last command", &[(MAIN, near), (common, &falls("\tfinish\n")), (HERE, reach)], used),
            ("a last macro that ends", &[(MACROS, "\t.macro finish\n\trelease\n\tend\n\t.endm\n"), (MAIN, near), (common, &falls("\tfinish\n")), (HERE, reach)], &[]),
            ("a last macro that may end", &[(MACROS, "\t.macro finish\n\t.if X\n\tend\n\t.endif\n\t.endm\n"), (MAIN, near), (common, &falls("\tfinish\n")), (HERE, reach)], used),
            ("a last macro that some builds end", &[(MACROS, "\t.macro finish\n#if X\n\tend\n#endif\n\t.endm\n"), (MAIN, near), (common, &falls("\tfinish\n")), (HERE, reach)], used),
            ("runs on into the next file", &[(MAIN, after), (common, &all("")), (far, away), (HERE, reach)], used),
            ("the map's last script runs on", &[(MAIN, "\t.include \"data/scripts/far.inc\"\n"), ("data/maps/TidalTower/scripts.inc", "Tower_Last::\n\tlock\n"), (far, away), (HERE, "\tcall Tower_Last\n\tend\n")], used),
        ],
    );
}

#[test]
fn a_maps_own_last_script_can_run_on_into_the_next_file() {
    let mut folder = folder(&[(SCRIPTS, "Fen_Last::\n\tlock\n")]);
    let next = "Tower_First::\n\tremoveobject 2\n\tend\n";
    folder.put("data/maps/TidalTower/scripts.inc", next);
    let last = delete("map_events", "MAP_HOLLOW_FEN:1");
    assert_eq!(notes(folder.stage(&last)), ["PERSON_USED_BY_NUMBER"]);
}

#[test]
fn an_earlier_person_stays_while_a_later_one_may_be_meant() {
    let first = delete("map_events", "MAP_HOLLOW_FEN:0");
    let moved = "IDS_MOVED";
    check(
        &first,
        &[
            ("nothing", &[], &[moved]),
            (
                "by number",
                &[(HERE, "\tremoveobject 2\n")],
                &["PERSON_IN_USE"],
            ),
            (
                "in a way nobody knows",
                &[(HERE, "\tshove 2\n")],
                &[UNSURE, moved],
            ),
        ],
    );
}

#[test]
fn a_map_that_runs_scripts_nobody_has_cannot_lose_someone() {
    let mut folder = folder(&[]);
    let borrow = "\"shared_scripts_map\": \"Nowhere\",\n  \"layout\"";
    folder.edit(HOLLOW, "\"layout\"", borrow);
    let last = delete("map_events", "MAP_HOLLOW_FEN:1");
    assert_eq!(codes(folder.stage(&last)), ["UNSUPPORTED_SOURCE_LAYOUT"]);
}

#[test]
fn every_way_to_use_a_persons_name_counts() {
    let used: &[&str] = &["PERSON_IN_USE"];
    let in_c: &[&str] = &["PERSON_USED_IN_C"];
    let hide = "\t.macro hide who:req\n\tremoveobject LOCALID_\\who\n\t.endm\n";
    let glue = "#define GLUE(a, b) a##b\n";
    check(
        &rename("LOCALID_LAMP"),
        &[
            ("nothing", &[], &[]),
            (
                "in a script",
                &[(HERE, "\tremoveobject LOCALID_GIRL\n")],
                used,
            ),
            ("in asm", &[("asm/x.s", "\t.byte LOCALID_GIRL\n")], used),
            (
                "in another built file",
                &[(EXTRA, "\t.byte LOCALID_GIRL\n")],
                used,
            ),
            (
                "in a file another built file includes",
                &[
                    (EXTRA, "\t.include \"data/more/a.inc\"\n"),
                    ("data/more/a.inc", "\tremoveobject LOCALID_GIRL\n"),
                ],
                used,
            ),
            ("in C", &[("src/a.c", "int a = LOCALID_GIRL;\n")], in_c),
            (
                "in C that is never built",
                &[("src/a.c", "#if 0\nint a = LOCALID_GIRL;\n#endif\n")],
                &[],
            ),
            (
                "in a header",
                &[("include/deep/a.h", "#define WHO LOCALID_GIRL\n")],
                in_c,
            ),
            (
                "in data",
                &[("src/data/a.json", "[\"LOCALID_GIRL\"]\n")],
                in_c,
            ),
            (
                "joined by a macro",
                &[(MACROS, hide), (HERE, "\thide GIRL\n")],
                &[JOINED],
            ),
            (
                "joined by a macro for someone else",
                &[(MACROS, hide), (HERE, "\thide KEEPER\n")],
                &[],
            ),
            (
                "joined in C",
                &[
                    ("include/a.h", "#define WHO(x) Move(LOCALID_ ## x)\n"),
                    ("src/a.c", "void A(void) { WHO(GIRL); }\n"),
                ],
                &[JOINED],
            ),
            (
                "joined from two parts in C",
                &[
                    ("include/a.h", glue),
                    ("src/a.c", "int a = GLUE(LOCAL, ID_GIRL);\n"),
                ],
                &[JOINED],
            ),
            (
                "something else joined in C",
                &[
                    ("include/a.h", glue),
                    ("src/a.c", "int a = GLUE(LOCAL, ID_KEEPER);\n"),
                ],
                &[],
            ),
            (
                "parts of the name near something else joined",
                &[
                    ("include/a.h", glue),
                    ("src/a.c", "int LOCAL, ID_GIRL, a = GLUE(b, c);\n"),
                ],
                &[],
            ),
            (
                "new name taken in asm",
                &[("asm/x.s", "\t.set LOCALID_LAMP, 9\n")],
                &["INVALID_LOCAL_ID"],
            ),
            (
                "new name taken in a file another built file includes",
                &[
                    (EXTRA, "\t.include \"data/more/a.inc\"\n"),
                    ("data/more/a.inc", "\t.set LOCALID_LAMP, 9\n"),
                ],
                &["INVALID_LOCAL_ID"],
            ),
            (
                "new name joined",
                &[
                    ("include/a.h", "#define WHO(x) enum { LOCALID_##x };\n"),
                    ("src/a.c", "WHO(LAMP)\n"),
                ],
                &[JOINED],
            ),
            (
                "a file that isn't there",
                &[(EXTRA, "\t.include \"data/more/gone.inc\"\n")],
                &["C_SEARCH_INCOMPLETE", "C_SEARCH_INCOMPLETE"],
            ),
        ],
    );
}

#[test]
fn the_note_on_every_delete_is_true() {
    let rows: &[(&str, Added<'_>)] = &[
        (
            "by hand",
            &[(HERE, "\tshove 2\n\ttravel MAP_TIDAL_TOWER, 1\n")],
        ),
        (
            "for C code",
            &[(HERE, "\tsetvar VAR_0x8004, 2\n\tspecial Shove\n")],
        ),
        ("numbers", &[(HERE, "\t.byte 0x39, 0, 1, 1\n")]),
    ];
    for (what, added) in rows {
        for change in [
            delete("map_warps", "MAP_TIDAL_TOWER:1"),
            delete("map_events", "MAP_HOLLOW_FEN:1"),
        ] {
            let staged = folder(added).stage(&change).expect("stage");
            let note = staged.diagnostics.iter();
            let note = note.filter(|d| d.code == "C_CODE_NOT_CHECKED");
            let message: String = note.map(|d| d.message.as_str()).collect();
            assert!(!message.contains("checked the maps and scripts"), "{what}");
            for part in ["C code", "hand", "plain numbers"] {
                assert!(message.contains(part), "{what}: {message}");
            }
        }
    }
}

/// Everyday edits of a project with a bit of everything, as a check on all the rules above.
#[test]
fn an_ordinary_project_gets_no_more_warnings() {
    let ordinary: Added<'_> = &[
        ("include/global.h", "#define CAT(a, b) a##b\n#define MAP_NAME(x) MAP_##x\n#define ARRAY_COUNT(a) (sizeof(a) / sizeof((a)[0]))\n"),
        ("include/constants/map_groups.h", "#define MAP_HOLLOW_FEN (0 | (0 << 8))\n#define MAP_TIDAL_TOWER (1 | (0 << 8))\n#define MAP_DYNAMIC (127 | (127 << 8))\n"),
        ("src/fen.c", "static int CAT(sFen, State);\nvoid Fen(void) { sFenState = 2; }\n"),
        ("asm/macros/battle.inc", "\t.macro delay frames:req\n\t.byte 4\n\t.byte \\frames\n\t.endm\n\t.macro end\n\t.byte 2\n\t.endm\n"),
        (EXTRA, "\t.include \"asm/macros/battle.inc\"\n\t.include \"data/layouts/layouts.inc\"\n\t.include \"data/maps/headers.inc\"\nAnim::\n\tdelay 2\n\tend\n"),
        ("data/scripts/common.inc", "Common_Greet::\n\tlock\n\tapplymovement 2, Common_Steps\n\twaitmovement 0\n\treturn\nCommon_Steps:\n\twalk_down\n\tstep_end\n"),
        (MAIN, "\t.include \"data/scripts/common.inc\"\n"),
        (HERE, "\tlock\n\tfaceplayer\n\tmsgbox Fen_Text, MSGBOX_DEFAULT\n\tgoto_if_set FLAG_FEN_DRAINED, Fen_Dry\n\tsetvar VAR_FEN_STATE, 2\n\tdelay 2\n\tapplymovement 1, Fen_Steps\n\twaitmovement 0\n\twarp MAP_TIDAL_TOWER, 0\n\twarp MAP_DYNAMIC, 1\n\tgiveitem ITEM_LAMP_OIL, 2\n\tmultichoice 2, 2, 2, 2\n\tswitch VAR_FEN_STATE\n\tcase 2, Fen_Dry\n\trelease\n\tend\nFen_Dry::\n\tplayse SE_CHIRP\n\tend\nFen_Steps:\n\twalk_down\n\tstep_end\nFen_Text:\n\t.string \"Hello$\"\nFen_Mart:\n\t.2byte ITEM_LAMP_OIL\n\t.2byte ITEM_NONE\n"),
    ];
    let place = [("x", FieldValue::I16(2))];
    for (change, want) in [
        (delete("map_warps", "MAP_TIDAL_TOWER:1"), &[] as &[&str]),
        (delete("map_events", "MAP_HOLLOW_FEN:1"), &[]),
        (rename("LOCALID_LAMP"), &[]),
        (update("map_events", "MAP_HOLLOW_FEN:1", place), &[]),
        (
            update("maps", "MAP_HOLLOW_FEN", [("music", text("MUS_TOWER"))]),
            &[],
        ),
    ] {
        assert_eq!(answer(ordinary, &change), want, "{change:?}");
    }
}
