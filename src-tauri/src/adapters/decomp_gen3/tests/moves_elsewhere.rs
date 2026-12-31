//! What decides a move's values, name and animation from another line or another file.

use super::moves::*;
use super::*;

const UNCLEAR: &str = "UNSUPPORTED_SOURCE_LAYOUT";
const SLAP: &str = "gBattleAnimMove_FenSlap";
const REEDS: &str = "data/anims/reeds.inc";

fn edit(field: &str, value: FieldValue) -> AuthoringMutation {
    update("moves", "MOVE_FEN_SLAP", [(field, value)])
}

fn answer(folder: &Folder, change: &AuthoringMutation) -> Vec<String> {
    match folder.clone().stage(change) {
        Ok(staged) => notes(Ok(staged)),
        Err(problems) => codes::<()>(Err(problems)),
    }
}

/// Each list a move is in, with a change to it and what an entry there looks like.
fn lists() -> Vec<(Folder, &'static str, AuthoringMutation, &'static str)> {
    let power = || edit("power", FieldValue::U8(70));
    vec![
        (expansion_with_moves(), INFO, power(), "{ .power = 60 }"),
        (emerald_with_moves(), STATS, power(), "{ .power = 60 }"),
        (
            emerald_with_moves(),
            NAMES,
            edit("name", text("Slap")),
            "_(\"OLD\")",
        ),
        (
            emerald_with_moves(),
            TEXTS,
            edit("description", text("New.")),
            "sMistGlowDescription",
        ),
    ]
}

#[test]
fn an_entry_below_with_the_same_number_wins() {
    for (mut folder, path, change, entry) in lists() {
        folder.put(
            "include/constants/more_moves.h",
            "#define MOVE_OLD_SLAP MOVE_FEN_SLAP\n#define MOVE_FAR 90\n#define MOVE_ODD (1 << 1)\n",
        );
        let less = if path == TEXTS { " - 1" } else { "" };
        for (key, same) in [
            ("MOVE_OLD_SLAP", true),
            ("MOVE_MIST_GLOW + 1", true),
            ("MOVE_NOBODY_KNOWS", true),
            ("MOVE_ODD", true),
            ("MOVE_FAR", false),
        ] {
            let line = format!("    [{key}{less}] = {entry},\n");
            let mut below = folder.clone();
            below.edit(path, "\n};\n", &format!("\n{line}}};\n"));
            let want: &[&str] = if same { &[UNCLEAR] } else { &[] };
            assert_eq!(answer(&below, &change), want, "{path} {key}");
            let mut above = folder.clone();
            above.edit(path, "\n{\n", &format!("\n{{\n{line}"));
            assert_eq!(answer(&above, &change), [""; 0], "{path} {key} above");
        }
    }
    let mut number = emerald_with_moves();
    number.edit(TEXTS, "\n};\n", "\n    [1] = sMistGlowDescription,\n};\n");
    let change = edit("description", text("New."));
    assert_eq!(answer(&number, &change), [UNCLEAR]);
}

#[test]
fn a_macro_that_goes_on_past_a_comma_can_set_a_value_again() {
    let define = "#define PLAIN TYPE_PLAIN, .power = 60\n";
    let lists = lists();
    for (folder, path, power, _) in &lists[..2] {
        for home in [*path, "include/constants/plain.h"] {
            let mut folder = folder.clone();
            let text = folder.files.get(home).cloned().unwrap_or_default();
            let text = String::from_utf8(text).expect("text");
            folder.put(home, format!("{define}{text}"));
            folder.edit(path, ".type = TYPE_PLAIN", ".type = PLAIN");
            assert_eq!(answer(&folder, power), [UNCLEAR], "{home}");
            let marsh = edit("move_type", super::text("TYPE_MARSH"));
            assert_eq!(answer(&folder, &marsh), [UNCLEAR], "{home}");
            let pp = edit("pp", FieldValue::U8(5));
            assert_eq!(answer(&folder, &pp), [""; 0], "{home}");
        }
    }
}

#[test]
fn a_new_moves_names_must_be_free_everywhere() {
    let new = |animation: &str, extra: &[(&str, FieldValue)]| {
        let mut all = extra.to_vec();
        all.push(("animation", text(animation)));
        new_move("MOVE_FEN_DART", &all)
    };
    let body = [("category", text("DAMAGE_CATEGORY_BODY"))];
    for (folder, change) in [
        (expansion_with_moves(), new(SLAP, &body)),
        (emerald_with_moves(), new("Move_FEN_SLAP", &[])),
    ] {
        let with = |text: &str| {
            let mut folder = folder.clone();
            folder.put("src/fen.c", text);
            answer(&folder, &change)
        };
        assert_eq!(with("// MOVE_FEN_DART\n"), ["CONTEST_DATA_NOT_SET"]);
        let used = with("#define MOVE_FEN_DART 9\n");
        assert_eq!(used, ["MOVE_NAME_TAKEN"]);
        let mut odd = folder.clone();
        let numbers = odd.text(NUMBERS).to_string();
        odd.put(NUMBERS, format!("{numbers}#define MOVE_ODD sizeof(int)\n"));
        let found = answer(&odd, &change);
        assert_eq!(found, ["MOVE_NUMBER_UNKNOWN", "CONTEST_DATA_NOT_SET"]);
    }
    let mut described = emerald_with_moves();
    described.put("src/fen.c", "const u8 sFenDartDescription[] = {0};\n");
    let found = answer(&described, &new("Move_FEN_SLAP", &[]));
    assert_eq!(found, [UNCLEAR]);
}

#[test]
fn a_description_other_c_code_shows_keeps_its_text() {
    let mut folder = emerald_with_moves();
    folder.put(
        "src/fen.c",
        "const u8 *Text(void) { return sSlapsDescription; }\n",
    );
    folder
        .stage(&edit("description", text("New.")))
        .expect("stage");
    let texts = folder.text(TEXTS);
    assert!(
        texts.contains("sSlapsDescription[] = _(\n    \"Slaps.\");"),
        "{texts}"
    );
    assert!(
        texts.contains("[MOVE_FEN_SLAP - 1] = sFenSlapDescription"),
        "{texts}"
    );
}

/// The animations end with a file of their own that holds `more`.
fn with_included(mut folder: Folder, more: &str) -> Folder {
    let anims = folder.text(ANIMS).to_string();
    folder.put(ANIMS, format!("{anims}\n\t.include \"{REEDS}\"\n"));
    folder.put(REEDS, more);
    folder
}

fn made(folder: &Folder, id: &str) -> Vec<String> {
    match animate(&mut folder.clone(), id, &dart()) {
        Ok(staged) => notes(Ok(staged)),
        Err(problems) => codes::<()>(Err(problems)),
    }
}

#[test]
fn an_animation_in_an_included_file_is_known() {
    let sway = "gBattleAnimMove_Sway::\n\tcreatesprite gSwayTemplate, ANIM_TARGET, 2\n\tend\n";
    let mut folder = with_included(expansion_with_moves(), sway);
    folder.edit(
        EXTERNS,
        "extern const u8 gBattleAnimGeneral",
        "extern const u8 gBattleAnimMove_Sway[];\nextern const u8 gBattleAnimGeneral",
    );
    let give = edit("animation", text("gBattleAnimMove_Sway"));
    assert_eq!(answer(&folder, &give), [""; 0]);
    let shown = read(&folder, "battle_anims", "gBattleAnimMove_Sway");
    assert!(shown.contains_key("source"));
    assert!(ids(&folder, "battle_anims").contains(&"gBattleAnimMove_Sway".to_string()));
    // Only the main file can be written to.
    assert_eq!(
        made(&folder, "gBattleAnimMove_Sway"),
        ["SCRIPT_LABEL_IN_USE"]
    );
    let sprite = verb("createsprite", &["gSwayTemplate", "ANIM_TARGET", "=2"]);
    let uses = scripts::program(vec![sprite, ScriptOp::End]);
    animate(&mut folder, "gBattleAnimMove_New", &uses).expect("a template used there");
}

#[test]
fn what_an_included_file_or_c_code_uses_is_not_replaced() {
    let dart_part = |label: &str| {
        let mut two = scripts::program(vec![ScriptOp::Jump {
            target: "Done".into(),
        }]);
        two.blocks.push(ScriptBlock {
            label: "Done".into(),
            ops: vec![ScriptOp::End],
        });
        (label.to_string(), two)
    };
    for (folder, id) in [
        (expansion_with_moves(), SLAP),
        (emerald_with_moves(), "Move_FEN_SLAP"),
    ] {
        let (id, two) = dart_part(id);
        let again = |folder: &Folder| match animate(&mut folder.clone(), &id, &two) {
            Ok(staged) => notes(Ok(staged)),
            Err(problems) => codes::<()>(Err(problems)),
        };
        let mut start = with_included(folder, "");
        animate(&mut start, &id, &two).expect("two parts");
        assert_eq!(again(&start), [""; 0]);
        let mut used = start.clone();
        used.put(REEDS, format!("Sway::\n\tgoto {id}_Done\n"));
        assert_eq!(again(&used), ["SCRIPT_LABEL_IN_USE"]);
        let mut whole = start.clone();
        whole.put(REEDS, format!("Sway::\n\tgoto {id}\n"));
        assert_eq!(again(&whole), ["SHARED_ANIMATION"]);
        let mut in_c = start.clone();
        in_c.put("src/fen.c", format!("extern const u8 {id}_Done[];\n"));
        assert_eq!(again(&in_c), ["SCRIPT_LABEL_IN_USE"]);
        for text in ["Fen_New_Done:\n\tend\n", "\tdelay Fen_New_Done\n"] {
            let mut taken = start.clone();
            taken.put(REEDS, text);
            let new = animate(&mut taken, "Fen_New", &two);
            assert_eq!(codes(new), ["SCRIPT_LABEL_IN_USE"], "{text}");
        }
        let mut gone = start.clone();
        gone.files.remove(REEDS);
        assert_eq!(again(&gone), [UNCLEAR]);
        assert!(ids(&gone, "battle_anims").contains(&id));
    }
}

#[test]
fn an_included_file_that_does_not_end_runs_on() {
    let mut folder = expansion_with_moves();
    let anims = folder.text(ANIMS).to_string();
    let slap = format!("\n{SLAP}::");
    let include = format!("\n\t.include \"{REEDS}\"\n{slap}");
    folder.put(ANIMS, anims.replacen(&slap, &include, 1));
    folder.put(REEDS, "Sway::\n\tdelay 2\n");
    assert_eq!(made(&folder, SLAP), ["SHARED_ANIMATION"]);
    folder.put(REEDS, "Sway::\n\tdelay 2\n\tend\n");
    assert_eq!(made(&folder, SLAP), [""; 0]);
}
