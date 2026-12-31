//! Moves and animations used through a macro, or beside something that can't be read to its end.

use super::moves::*;
use super::*;

const UNCLEAR: &str = "UNSUPPORTED_SOURCE_LAYOUT";
const DART: &str = "MOVE_FEN_DART";

fn new_expansion_move(folder: &Folder) -> WorkspaceResult<StagedFiles> {
    let extra = [
        ("category", text("DAMAGE_CATEGORY_BODY")),
        ("animation", text("gBattleAnimMove_FenSlap")),
    ];
    folder.clone().stage(&new_move(DART, &extra))
}

fn new_old_move(folder: &mut Folder) -> WorkspaceResult<StagedFiles> {
    folder.stage(&new_move(DART, &[("animation", text("Move_FEN_SLAP"))]))
}

#[test]
fn a_move_named_in_a_header_that_cannot_be_read_is_taken() {
    let mut folder = expansion_with_moves();
    let odd = "#define MOVE_FEN_DART 77\n#if 0\ndon't\n#endif\n";
    folder.put("include/constants/odd.h", odd);
    assert_eq!(codes(new_expansion_move(&folder)), ["MOVE_NAME_TAKEN"]);
}

#[test]
fn a_move_is_not_added_after_a_macro_that_ends_a_list() {
    let mut folder = expansion_with_moves();
    let info = folder.text(INFO).to_string();
    let start = info.strip_suffix("};\n").expect("the list's end");
    folder.put(INFO, format!("{start}    MORE_MOVES\n}};\n"));
    assert_eq!(codes(new_expansion_move(&folder)), [UNCLEAR]);

    for (path, last) in [
        (NAMES, "_(\"FEN SLA\"),\n"),
        (STATS, "        .flags = 0,\n    },\n"),
        (TEXTS, "= sSlapsDescription,\n"),
    ] {
        let mut folder = emerald_with_moves();
        folder.edit(path, last, &format!("{last}    MORE(1),\n"));
        assert_eq!(codes(new_old_move(&mut folder)), [UNCLEAR], "{path}");
    }

    let mut folder = expansion_with_moves();
    let last = "        .battleAnimScript = gBattleAnimMove_FenSlap,\n";
    folder.edit(INFO, last, "        SLAP_REST\n");
    let glow = [("animation", text("gBattleAnimMove_MistGlow"))];
    let change = update("moves", "MOVE_FEN_SLAP", glow);
    assert_eq!(codes(folder.stage(&change)), [UNCLEAR]);
}

#[test]
fn a_description_an_if_cuts_in_two_is_not_the_pattern_for_a_new_one() {
    let mut folder = emerald_with_moves();
    let split = "#if WIDE\nstatic const u16\n#else\nstatic const u8\n#endif\nsSlapsDescription[]";
    folder.edit(TEXTS, "static const u8 sSlapsDescription[]", split);
    new_old_move(&mut folder).expect("like the one before");
    let text = folder.text(TEXTS);
    let new = "\n\nstatic const u8 sFenDartDescription[] = _(";
    assert!(text.contains(new), "{text}");
}

#[test]
fn a_description_a_macro_also_names_is_kept_for_the_others() {
    let mut folder = emerald_with_moves();
    folder.edit(TEXTS, "= sMistGlowDescription", "= SAME");
    let before = folder.text(TEXTS).to_string();
    folder.put(TEXTS, format!("#define SAME sSlapsDescription\n{before}"));
    let change = [("description", text("Slams."))];
    folder
        .stage(&update("moves", "MOVE_FEN_SLAP", change))
        .expect("a text of its own");
    let text = folder.text(TEXTS);
    assert!(text.contains("\"Slaps.\""), "{text}");
    assert!(text.contains("[MOVE_FEN_SLAP - 1] = sFenSlapDescription"));
}

#[test]
fn an_animation_used_through_a_macro_is_shared() {
    let slap = "gBattleAnimMove_FenSlap";
    let alone = notes(animate(&mut expansion_with_moves(), slap, &dart()));
    assert_eq!(alone, [""; 0]);
    let through = |defines: &str, name: &str| {
        let mut folder = expansion_with_moves();
        let info = folder.text(INFO).replace(slap, name);
        let info = info.replace("gBattleAnimMove_MistGlow", name);
        folder.put(INFO, format!("{defines}\n{info}"));
        notes(animate(&mut folder, slap, &dart()))
    };
    for (defines, name) in [
        (format!("#define SLAP {slap}"), "SLAP"),
        (format!("#define SLAP {slap}\n#define HIT SLAP"), "HIT"),
        (format!("#define SLAP(x) {slap}"), "SLAP(1)"),
    ] {
        assert_eq!(through(&defines, name), ["SHARED_ANIMATION"], "{defines}");
    }
    let mut folder = expansion_with_moves();
    let anims = folder.text(ANIMS).to_string();
    let other = "\nOther:\n\tcall SLAP\n\tend\n";
    folder.put(ANIMS, format!("#define SLAP {slap}\n{anims}{other}"));
    let found = notes(animate(&mut folder, slap, &dart()));
    assert_eq!(found, ["SHARED_ANIMATION"]);
}

#[test]
fn an_animation_file_with_no_clear_end_is_not_added_to() {
    for (end, code) in [
        ("\nLast:\n\tdelay 1\n", "SCRIPT_RUNS_ON"),
        ("\n/* oops\nLast:\n\tcall DimTheLights\n\tend\n", UNCLEAR),
    ] {
        let mut folder = expansion_with_moves();
        let anims = folder.text(ANIMS).to_string() + end;
        folder.put(ANIMS, anims.clone());
        let added = animate(&mut folder, "gBattleAnimMove_FenDart", &dart());
        assert_eq!(codes(added), [code]);
        assert_eq!(folder.text(ANIMS), anims);
        let changed = codes(animate(&mut folder, "gBattleAnimMove_FenSlap", &dart()));
        assert_eq!(changed == [code], code == UNCLEAR, "{changed:?}");
    }
}

#[test]
fn a_move_that_something_below_may_set_again_is_not_changed() {
    let end = "    },\n};\n";
    let field = "        .pp = 20,\n";
    let all = "    ALL_MOVES\n};\n";
    let power = ("power", FieldValue::I32(70));
    let name = ("name", text("Reeds"));
    for (path, from, to, change) in [
        (INFO, end, format!("    }},\n{all}"), power.clone()),
        (
            INFO,
            field,
            format!("{field}        MORE,\n"),
            power.clone(),
        ),
        (STATS, end, format!("    }},\n{all}"), power.clone()),
        (STATS, field, format!("{field}        MORE,\n"), power),
        (NAMES, "};\n", all.into(), name),
        (TEXTS, "};\n", all.into(), ("description", text("Reeds."))),
    ] {
        let mut folder = if path == INFO {
            expansion_with_moves()
        } else {
            emerald_with_moves()
        };
        let change = update("moves", "MOVE_FEN_SLAP", [change]);
        folder.clone().stage(&change).expect("nothing below");
        let whole = folder.text(path).to_string();
        let at = whole.rfind(from).expect("there");
        let (head, tail) = whole.split_at(at);
        folder.put(path, head.to_string() + &tail.replacen(from, &to, 1));
        let found = codes(folder.stage(&change));
        assert_eq!(found, [UNCLEAR], "{path} {to}");
        read(&folder, "moves", "MOVE_FEN_SLAP");
    }
}
