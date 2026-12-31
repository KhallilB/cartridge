//! One row for each way a project can use a script's part, or already have a new script's name.

use super::every_use::{self, Added, ORDINARY};
use super::scripts::*;
use super::*;

const MACROS: &str = "asm/macros/event.inc";
const EXTRA: &str = "data/extra.s";
const KEEPER: &str = "HollowFen_EventScript_Keeper";
const NEW: &str = "MAP_HOLLOW_FEN:HollowFen_EventScript_New";

/// The keeper's script has a part of its own.
fn folder(added: Added<'_>) -> Folder {
    let mut folder = emerald();
    let script = format!("{KEEPER}::\n\tgoto {KEEPER}_Done\n\n{KEEPER}_Done::\n\tend\n");
    folder.put(SCRIPTS, script);
    for (path, text) in added {
        let old = folder.files.get(*path).cloned().unwrap_or_default();
        folder.put(path, String::from_utf8(old).expect("text") + text);
    }
    folder
}

fn two_parts() -> ScriptProgram {
    let target = "Done".into();
    let mut two = program(vec![ScriptOp::Jump { target }]);
    two.blocks.push(ScriptBlock {
        label: "Done".into(),
        ops: vec![ScriptOp::ReleasePlayer, ScriptOp::End],
    });
    two
}

/// Runs every row before failing, so one run shows each form that is missed.
fn check(id: &str, rows: &[(&str, Added<'_>, &[&str])]) {
    let wrong = rows.iter().filter_map(|(what, added, want)| {
        let got = match stage(&mut folder(added), id, &two_parts()) {
            Ok(staged) => notes(Ok(staged)),
            Err(problems) => codes::<()>(Err(problems)),
        };
        (got != *want).then(|| format!("{what}: {got:?}, not {want:?}"))
    });
    let wrong: Vec<_> = wrong.collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

const INCLUDE: &str = "\t.include \"data/more/a.inc\"\n";
const MORE: &str = "data/more/a.inc";

#[test]
fn every_way_to_use_a_part_of_a_script_counts() {
    let used: &[&str] = &["SCRIPT_LABEL_IN_USE"];
    let joined: &[&str] = &["NAME_MAY_BE_JOINED"];
    let goto = "Extra::\n\tgoto HollowFen_EventScript_Keeper_Done\n\tend\n";
    let finish = "\t.macro finish what:req\n\tgoto \\what\\()_Done\n\t.endm\n";
    let offset: &[&str] = &["SCRIPT_USED_BY_OFFSET"];
    check(
        KEEPER,
        &[
            ("nothing", &[], &[]),
            ("the script itself", &[(EXTRA, "\t.4byte HollowFen_EventScript_Keeper\n")], &[]),
            ("in another built file", &[(EXTRA, goto)], used),
            ("in a file another built file includes", &[(EXTRA, INCLUDE), (MORE, goto)], used),
            ("in asm", &[("asm/extra.s", goto)], used),
            ("deeper in asm", &[("asm/a/b/extra.inc", goto)], used),
            ("in C", &[("src/a.c", "extern const u8 HollowFen_EventScript_Keeper_Done[];\n")], used),
            ("in a script beside C code", &[("src/a.inc", goto)], used),
            ("joined by a macro", &[(MACROS, finish), ("data/maps/TidalTower/scripts.inc", "Tower::\n\tfinish HollowFen_EventScript_Keeper\n\tend\n")], joined),
            ("something else joined by a macro", &[(MACROS, finish), (EXTRA, "Tower::\n\tfinish Tower_Far\n\tend\n")], &[]),
            ("joined in C", &[("src/a.c", "#define DONE(x) x ## _Done\nconst u8 *a = DONE(HollowFen_EventScript_Keeper);\n")], joined),
            ("a place in the script", &[(EXTRA, "\t.4byte HollowFen_EventScript_Keeper + 5\n")], offset),
            ("a place in the script, in C", &[("src/a.c", "const u8 *a = &HollowFen_EventScript_Keeper[5];\n")], offset),
            ("a number and the script", &[(EXTRA, "\t.4byte 5 + HollowFen_EventScript_Keeper\n")], offset),
            ("the script as an array in C", &[("src/a.c", "extern const u8 HollowFen_EventScript_Keeper[];\n")], &[]),
            ("a file that isn't there", &[(EXTRA, INCLUDE)], &["C_SEARCH_INCOMPLETE"]),
        ],
    );
}

#[test]
fn every_way_a_new_scripts_name_can_be_taken_counts() {
    let taken: &[&str] = &["SCRIPT_LABEL_IN_USE"];
    let joined: &[&str] = &["NAME_MAY_BE_JOINED"];
    let label = "HollowFen_EventScript_New::\n\tend\n";
    let start = "\t.macro start name:req\n\\name\\()_New::\n\t.endm\n";
    check(
        NEW,
        &[
            ("nothing", &[], &[]),
            ("in another built file", &[(EXTRA, label)], taken),
            (
                "in a file another built file includes",
                &[(EXTRA, INCLUDE), (MORE, label)],
                taken,
            ),
            ("in asm", &[("asm/extra.s", label)], taken),
            (
                "a second label on a line",
                &[(EXTRA, "A:: HollowFen_EventScript_New:: end\n")],
                taken,
            ),
            (
                "a part's name in C",
                &[(
                    "src/a.c",
                    "const u8 HollowFen_EventScript_New_Done[] = {0};\n",
                )],
                taken,
            ),
            (
                "made in C",
                &[(
                    "src/a.c",
                    "#define NEW(x) const u8 x ## _New[]\nNEW(HollowFen_EventScript);\n",
                )],
                joined,
            ),
            (
                "made by a macro",
                &[
                    (MACROS, start),
                    (
                        "data/maps/TidalTower/scripts.inc",
                        "\tstart HollowFen_EventScript\n",
                    ),
                ],
                joined,
            ),
        ],
    );
}

#[test]
fn an_ordinary_project_takes_scripts_without_a_warning() {
    for id in [KEEPER, NEW] {
        let staged = stage(&mut every_use::folder(ORDINARY), id, &two_parts());
        assert_eq!(notes(staged), [""; 0], "{id}");
    }
}
