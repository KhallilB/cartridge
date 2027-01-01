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
const HEADER: &str = "include/a.h";
const CATS: &str = "#define CAT(a, b) a##b\n#define XCAT(a, b) CAT(a, b)\n#define CAT3(a, b, c) XCAT(XCAT(a, b), c)\n";
const MORE: &str = "data/more/a.inc";

#[test]
fn every_way_to_use_a_part_of_a_script_counts() {
    let used: &[&str] = &["SCRIPT_LABEL_IN_USE"];
    let joined: &[&str] = &["NAME_MAY_BE_JOINED"];
    let goto = "Extra::\n\tgoto HollowFen_EventScript_Keeper_Done\n\tend\n";
    let finish = "\t.macro finish what:req\n\tgoto \\what\\()_Done\n\t.endm\n";
    let offset: &[&str] = &["SCRIPT_USED_BY_OFFSET"];
    // Six settings with two values each can be put together in 64 ways.
    let two = |n: usize| {
        format!("#if NEW\n#define ODD_{n}(x) (x)\n#else\n#define ODD_{n}(x) 0\n#endif\n")
    };
    let settings: String = (0..6).map(two).collect();
    let odd: String = (0..6).map(|n| format!(".f{n} = ODD_{n}({n}), ")).collect();
    let beside =
        format!("struct A all[] = {{ {{ {odd}.script = HollowFen_EventScript_Keeper, }}, }};\n");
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
            ("joined twice", &[(HEADER, CATS), ("src/a.c", "extern u8 CAT3(HollowFen_EventScript, _Keeper, _Done)[];\n")], joined),
            ("in a list the assembler writes out", &[(EXTRA, "\t.irp n, One, Done\n\t.4byte HollowFen_EventScript_Keeper_\\n\n\t.endr\n")], joined),
            ("in each of what a macro is given", &[(MACROS, "\t.macro all what:vararg\n\t.irp n, \\what\n\t.4byte HollowFen_EventScript_Keeper_\\n\n\t.endr\n\t.endm\n"), (EXTRA, "\tall One, Done\n")], joined),
            ("joined with a default", &[(MACROS, "\t.macro last who, part=Done\n\t.4byte \\who\\()_\\part\n\t.endm\n"), (EXTRA, "\tlast HollowFen_EventScript_Keeper\n")], joined),
            ("in a list in C", &[(HEADER, "#define ALL(F) F(One) F(Done)\n#define ONE(n) extern u8 HollowFen_EventScript_Keeper_##n[];\n"), ("src/a.c", "ALL(ONE)\n")], joined),
            ("in assembly in C", &[("src/a.c", "asm(\".4byte HollowFen_EventScript_Keeper_Done\");\n")], used),
            ("in a .S file", &[("data/more.S", "\t.4byte HollowFen_EventScript_Keeper_Done\n")], used),
            ("in a .S file in asm", &[("asm/more.S", "\t.4byte HollowFen_EventScript_Keeper_Done\n")], used),
            ("a place a macro works out", &[(MACROS, "\t.macro far what\n\t.4byte \\what + 5\n\t.endm\n"), (EXTRA, "\tfar HollowFen_EventScript_Keeper\n")], offset),
            ("a place a macro works out, beside another name", &[(MACROS, "\t.macro far what\n\t.4byte \\what + 5\n\t.endm\n"), (EXTRA, "\t.set Far, HollowFen_EventScript_Keeper\n\t.4byte Far\n\tfar HollowFen_EventScript_Keeper\n")], offset),
            ("a place a C macro works out", &[(HEADER, "#define FAR(x) (&(x)[5])\n"), ("src/a.c", "const u8 *a = FAR(HollowFen_EventScript_Keeper);\n")], offset),
            ("a place from another name", &[(EXTRA, "\t.set Far, HollowFen_EventScript_Keeper\n\t.4byte Far + 5\n")], offset),
            ("a macro that uses it as it is", &[(MACROS, "\t.macro near what\n\t.4byte \\what\n\t.endm\n"), (EXTRA, "\tnear HollowFen_EventScript_Keeper\n")], &[]),
            ("beside settings that depend on the build", &[(HEADER, &settings), ("src/a.c", &beside)], &[]),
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
