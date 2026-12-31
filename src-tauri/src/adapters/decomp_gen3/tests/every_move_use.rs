//! One row for each way a move's value, number or animation can be decided or used elsewhere.

use super::every_use::{self, Added, ORDINARY};
use super::moves::*;
use super::sprites::{picture, with_pictures};
use super::*;

const UNCLEAR: &str = "UNSUPPORTED_SOURCE_LAYOUT";
const CONTEST: &str = "CONTEST_DATA_NOT_SET";
const UNKNOWN: &str = "MOVE_NUMBER_UNKNOWN";
const SHARED: &str = "SHARED_ANIMATION";
const MACROS: &str = "asm/macros/battle_anim_script.inc";
const EXTRA: &str = "data/extra.s";
const SLAP: &str = "gBattleAnimMove_FenSlap";

fn with(mut folder: Folder, added: Added<'_>) -> Folder {
    for (path, text) in added {
        let old = folder.files.get(*path).cloned().unwrap_or_default();
        folder.put(path, String::from_utf8(old).expect("text") + text);
    }
    folder
}

fn said(result: WorkspaceResult<StagedFiles>) -> Vec<String> {
    match result {
        Ok(staged) => notes(Ok(staged)),
        Err(problems) => codes::<()>(Err(problems)),
    }
}

/// Runs every row before failing, so one run shows each form that is missed.
fn check(rows: &[(&str, Added<'_>, &[&str])], run: impl Fn(Added<'_>) -> Vec<String>) {
    let wrong = rows.iter().filter_map(|(what, added, want)| {
        let got = run(added);
        (got != *want).then(|| format!("{what}: {got:?}, not {want:?}"))
    });
    let wrong: Vec<_> = wrong.collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
#[rustfmt::skip]
fn every_place_a_value_macro_can_be_defined_counts() {
    let again = "#define PLAIN TYPE_PLAIN, .power = 60\n";
    let plain = "#define PLAIN TYPE_PLAIN\n";
    let refused: &[&str] = &[UNCLEAR];
    for (folder, path) in [(expansion_with_moves(), INFO), (emerald_with_moves(), STATS)] {
        let of_table = format!("#include \"{}\"\n{again}", path.trim_start_matches("src/"));
        let rows: &[(&str, Added<'_>, &[&str])] = &[
            ("only its own value", &[("include/data.h", plain)], &[]),
            ("nowhere", &[], refused),
            ("in a header", &[("include/data.h", again)], refused),
            ("deeper in the constants", &[("include/constants/more/types.h", again)], refused),
            ("in the C file that includes the list", &[("src/battle.c", &of_table)], refused),
            ("in a header beside the C code", &[("src/data/types.h", again)], refused),
        ];
        check(rows, |added| {
            let mut folder = with(folder.clone(), added);
            folder.edit(path, ".type = TYPE_PLAIN", ".type = PLAIN");
            let marsh = [("move_type", text("TYPE_MARSH"))];
            said(folder.stage(&update("moves", "MOVE_FEN_SLAP", marsh)))
        });
    }
}

/// The forms the trainers' list has rows for, in both layouts.
#[test]
#[rustfmt::skip]
fn every_way_a_value_macro_can_set_more_counts() {
    let refused: &[&str] = &[UNCLEAR];
    for (folder, path) in [(expansion_with_moves(), INFO), (emerald_with_moves(), STATS)] {
        let file = path.trim_start_matches("src/");
        let name = path.rsplit('/').next().unwrap_or_default();
        let all = format!("#include \"{name}\"\n");
        let gets = "#define PLAIN TYPE_PLAIN, .power = 60\n#include \"data/all.h\"\n";
        let inc = format!("#include \"data/parts.inc\"\n#include \"{file}\"\n");
        let rows: &[(&str, &str, Added<'_>, &[&str])] = &[
            ("through another header", "PLAIN", &[("src/battle.c", gets), ("src/data/all.h", &all)], refused),
            ("in a .inc", "PLAIN", &[("src/battle.c", &inc), ("src/data/parts.inc", "#define PLAIN TYPE_PLAIN, .power = 60\n")], refused),
            ("in a .inc, one value", "PLAIN", &[("src/battle.c", &inc), ("src/data/parts.inc", "#define PLAIN TYPE_PLAIN\n")], &[]),
            ("nowhere, and used elsewhere", "PLAIN", &[("src/battle.c", "int a[] = {PLAIN};\n")], refused),
            ("a comma from another macro", "PLAIN", &[("include/a.h", "#define COMMA ,\n#define PLAIN TYPE_PLAIN COMMA .power = 60\n")], refused),
            ("a comma it is given", "SAME(TYPE_PLAIN, .power = 60)", &[("include/a.h", "#define SAME(...) __VA_ARGS__\n")], refused),
            ("a joined field", "PLAIN", &[("include/a.h", "#define PLAIN TYPE_PLAIN, .po##wer = 60\n")], refused),
            ("a renamed field", "TYPE_PLAIN", &[("include/a.h", "#define type power\n")], refused),
        ];
        for (what, value, added, want) in rows {
            let mut folder = with(folder.clone(), added);
            folder.edit(path, ".type = TYPE_PLAIN", &format!(".type = {value}"));
            let change = update("moves", "MOVE_FEN_SLAP", [("power", FieldValue::U8(70))]);
            assert_eq!(said(folder.stage(&change)), *want, "{path}: {what}");
        }
    }
}

#[test]
#[rustfmt::skip]
fn every_way_a_moves_number_can_be_used_counts() {
    let (fine, unsure): (&[&str], &[&str]) = (&[CONTEST], &[UNKNOWN, CONTEST]);
    let refused: &[&str] = &[UNCLEAR];
    let body = [("category", text("DAMAGE_CATEGORY_BODY")), ("animation", text(SLAP))];
    let old = [("animation", text("Move_FEN_SLAP"))];
    for (folder, path, change) in [
        (expansion_with_moves(), INFO, new_move("MOVE_FEN_DART", &body)),
        (emerald_with_moves(), STATS, new_move("MOVE_FEN_DART", &old)),
    ] {
        let listed = |key: &str| {
            let mut folder = folder.clone();
            folder.edit(path, "\n{\n", &format!("\n{{\n    [{key}] = {{ .power = 1 }},\n"));
            said(folder.stage(&change))
        };
        assert_eq!(listed("9"), fine, "{path}");
        assert_eq!(listed("3"), refused, "{path}");
        assert_eq!(listed("MOVE_FEN_SLAP + 1"), refused, "{path}");
        assert_eq!(listed("0 ... 2"), fine, "{path}");
        assert_eq!(listed("NOBODY_KNOWS"), unsure, "{path}");
        let rows: &[(&str, Added<'_>, &[&str])] = &[
            ("nothing", &[], fine),
            ("in a header", &[("include/fen.h", "#define MOVE_LAMP 3\n")], unsure),
            ("deeper in the constants", &[("include/constants/more/a.h", "enum { MOVE_LAMP = 3 };\n")], unsure),
            ("another number", &[("include/fen.h", "#define MOVE_LAMP 7\n")], fine),
            ("two bits", &[("include/fen.h", "#define MOVE_LAMP (2 | 1)\n")], unsure),
            ("two bits, one moved up", &[("include/fen.h", "#define MOVE_LAMP (1 << 1 | 1)\n")], unsure),
            ("other bits", &[("include/fen.h", "#define MOVE_LAMP (1 << 3 | 1)\n")], fine),
            ("a macro", &[("include/fen.h", "#define NTH(n) (n)\n#define MOVE_LAMP NTH(3)\n")], unsure),
            ("a macro for another number", &[("include/fen.h", "#define NTH(n) (n)\n#define MOVE_LAMP NTH(4)\n")], fine),
            ("a macro that is nowhere", &[("include/fen.h", "#define MOVE_LAMP NTH(4)\n")], unsure),
            ("a cast", &[("include/fen.h", "#define MOVE_LAMP ((u16)3)\n")], unsure),
            ("a cast nobody knows", &[("include/fen.h", "#define MOVE_LAMP ((MoveNumber)4)\n")], unsure),
            ("a size", &[("include/fen.h", "#define MOVE_LAMP sizeof(int)\n")], unsure),
            ("with a letter after it", &[("include/fen.h", "#define MOVE_LAMP 3u\n")], unsure),
            ("a choice", &[("include/fen.h", "#define MOVE_LAMP (NOBODY ? 3 : 4)\n")], unsure),
            ("a list that starts anywhere", &[("include/fen.h", "enum { FIRST = NOBODY, MOVE_LAMP };\n")], unsure),
            ("a name put together", &[("include/fen.h", "#define NEW(n) MOVE_##n = 3\nenum { NEW(LAMP) };\n")], unsure),
            ("a known name put together", &[("include/fen.h", "#define OF(n) MOVE_##n\nstatic const int sLamp = OF(FEN_SLAP);\n")], fine),
            ("set in assembly", &[(EXTRA, "\t.set MOVE_LAMP, 3\n")], unsure),
            ("set in assembly to another number", &[(EXTRA, "\t.set MOVE_LAMP, 4\n")], fine),
            ("given in assembly", &[("asm/extra.s", "MOVE_LAMP = 2 + 1\n")], unsure),
            ("set in assembly to a name", &[(EXTRA, "\t.equiv MOVE_LAMP, MOVE_FEN_SLAP + 1\n")], unsure),
            ("set in assembly by a macro", &[(MACROS, "\t.macro known name, n\n\t.set \\name, \\n\n\t.endm\n"), (EXTRA, "\tknown MOVE_LAMP, 3\n")], unsure),
            ("a header nobody can read", &[("include/fen.h", "#define MOVE_LAMP 3\n/* open\n")], unsure),
        ];
        check(rows, |added| said(with(folder.clone(), added).stage(&change)));
        let mut both = with(folder.clone(), &[("include/fen.h", "#define MOVE_LAMP 3\n")]);
        both.edit(path, "\n{\n", "\n{\n    [MOVE_LAMP] = { .power = 1 },\n");
        assert_eq!(said(both.stage(&change)), refused, "{path}");
    }
    for (path, entry) in [(NAMES, "[3] = _(\"OLD\")"), (TEXTS, "[2] = sMistGlowDescription")] {
        let mut folder = emerald_with_moves();
        folder.edit(path, "\n{\n", &format!("\n{{\n    {entry},\n"));
        let change = new_move("MOVE_FEN_DART", &old);
        assert_eq!(said(folder.stage(&change)), refused, "{path}");
    }
}

#[test]
#[rustfmt::skip]
fn every_way_an_animation_can_be_used_counts() {
    let (fine, shared): (&[&str], &[&str]) = (&[], &[SHARED]);
    let joined: &[&str] = &["NAME_MAY_BE_JOINED"];
    let include = "\t.include \"data/more/a.inc\"\n";
    let list = "Extra::\n\t.4byte gBattleAnimMove_FenSlap\n";
    let play = "\t.macro play which:req\n\t.4byte gBattleAnimMove_\\which\n\t.endm\n";
    let rows: &[(&str, Added<'_>, &[&str])] = &[
        ("one move", &[], fine),
        ("in another built file", &[(EXTRA, list)], shared),
        ("in a file another built file includes", &[(EXTRA, include), ("data/more/a.inc", list)], shared),
        ("in asm", &[("asm/extra.s", list)], shared),
        ("before any label", &[("asm/extra.s", "\t.4byte gBattleAnimMove_FenSlap\n")], shared),
        ("in C", &[("src/fen.c", "const u8 *a = gBattleAnimMove_FenSlap;\n")], shared),
        ("joined by a macro", &[(MACROS, play), (EXTRA, "Extra::\n\tplay FenSlap\n")], joined),
        ("joined in C", &[("src/fen.c", "#define ANIM(x) gBattleAnimMove_##x\nconst u8 *a = ANIM(FenSlap);\n")], joined),
        ("another one joined", &[(MACROS, play), (EXTRA, "Extra::\n\tplay MistGlow\n")], fine),
        ("a place in it", &[(EXTRA, "Extra::\n\t.4byte gBattleAnimMove_FenSlap + 4\n")], &["SCRIPT_USED_BY_OFFSET", SHARED]),
        ("a file that isn't there", &[(EXTRA, include)], &["C_SEARCH_INCOMPLETE"]),
    ];
    check(rows, |added| said(animate(&mut with(expansion_with_moves(), added), SLAP, &dart())));
}

#[test]
#[rustfmt::skip]
fn every_way_a_new_animations_name_can_be_taken_counts() {
    const NEW: &str = "gBattleAnimMove_FenDart";
    let taken: &[&str] = &["SCRIPT_LABEL_IN_USE"];
    let label = "gBattleAnimMove_FenDart::\n\tend\n";
    let make = "\t.macro make which:req\ngBattleAnimMove_\\which\\()::\n\tend\n\t.endm\n";
    let rows: &[(&str, Added<'_>, &[&str])] = &[
        ("nothing", &[], &[]),
        ("in another built file", &[(EXTRA, label)], taken),
        ("in a file another built file includes", &[(EXTRA, "\t.include \"data/more/a.inc\"\n"), ("data/more/a.inc", label)], taken),
        ("in asm", &[("asm/extra.s", label)], taken),
        ("in C", &[("src/fen.c", "const u8 gBattleAnimMove_FenDart[] = {0};\n")], taken),
        ("made by a macro", &[(MACROS, make), (EXTRA, "\tmake FenDart\n")], &["NAME_MAY_BE_JOINED"]),
    ];
    check(rows, |added| said(animate(&mut with(expansion_with_moves(), added), NEW, &dart())));
}

/// Everyday changes to a project with a bit of everything say no more than they used to.
#[test]
fn an_ordinary_project_takes_moves_and_pictures_as_before() {
    let ordinary = |folder| with(folder, &ORDINARY[..5]);
    let body = [
        ("category", text("DAMAGE_CATEGORY_BODY")),
        ("animation", text(SLAP)),
    ];
    let old = [("animation", text("Move_FEN_SLAP"))];
    for (folder, slap, change) in [
        (
            expansion_with_moves(),
            SLAP,
            new_move("MOVE_FEN_DART", &body),
        ),
        (
            emerald_with_moves(),
            "Move_FEN_SLAP",
            new_move("MOVE_FEN_DART", &old),
        ),
    ] {
        let folder = ordinary(folder);
        assert_eq!(said(folder.clone().stage(&change)), [CONTEST]);
        let power = update("moves", "MOVE_FEN_SLAP", [("power", FieldValue::U8(70))]);
        assert_eq!(said(folder.clone().stage(&power)), [""; 0]);
        assert_eq!(said(animate(&mut folder.clone(), slap, &dart())), [""; 0]);
    }
    let folder = with_pictures(every_use::folder(ORDINARY));
    let id = "OBJ_EVENT_GFX_FEN_WARDEN".into();
    let spec = picture(144, 32);
    let added = DecompGen3Adapter.stage_asset(&folder, "overworld_sprites", Some(&id), &spec);
    assert_eq!(said(added), ["SHARED_PALETTE_SLOT"]);
}
