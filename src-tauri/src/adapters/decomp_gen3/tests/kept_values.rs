//! What a move or animation edit must not lose or get wrong in files that say more than usual.

use super::moves::*;
use super::*;
use crate::adapters::decomp_gen3::c_uses::MOST_FILES;

const POINTER: &str = "[MOVE_FEN_SLAP - 1] = sSlapsDescription,";

fn describe() -> AuthoringMutation {
    update("moves", "MOVE_FEN_SLAP", [("description", text("Slams."))])
}

#[test]
fn a_description_a_build_setting_picks_is_not_replaced() {
    for entry in [
        "[MOVE_FEN_SLAP - 1] =\n#if LONG\n        sSlapsDescription,\n#else\n        sMistGlowDescription,\n#endif",
        "[MOVE_FEN_SLAP - 1] =\n#if LONG\n        sSlapsDescription\n#else\n        sMistGlowDescription\n#endif\n        ,",
        "[MOVE_FEN_SLAP - 1] = LONG ? sSlapsDescription : sMistGlowDescription,",
        "[MOVE_FEN_SLAP - 1] = sSlapsDescription + 1,",
    ] {
        let mut folder = emerald_with_moves();
        folder.edit(TEXTS, POINTER, entry);
        let before = folder.text(TEXTS).to_string();
        let staged = folder.stage(&describe());
        assert_eq!(codes(staged), ["UNSUPPORTED_SOURCE_LAYOUT"], "{entry}");
        assert_eq!(folder.text(TEXTS), before);
    }
    let mut folder = emerald_with_moves();
    let noted = "[MOVE_FEN_SLAP - 1] = /* kept */ sSlapsDescription,";
    folder.edit(TEXTS, POINTER, noted);
    folder.stage(&describe()).expect("one plain name");
    assert!(folder.text(TEXTS).contains(noted));
}

#[test]
fn a_name_a_build_setting_picks_is_not_replaced() {
    let mut folder = emerald_with_moves();
    let row = "[MOVE_FEN_SLAP] = _(\"FEN SLA\"),";
    let split =
        "[MOVE_FEN_SLAP] =\n#if LONG\n    _(\"FEN SLAP\"),\n#else\n    _(\"FEN SLA\"),\n#endif";
    folder.edit(NAMES, row, split);
    let rename = update("moves", "MOVE_FEN_SLAP", [("name", text("Slam"))]);
    assert_eq!(codes(folder.stage(&rename)), ["UNSUPPORTED_SOURCE_LAYOUT"]);
}

#[test]
fn an_animation_that_gives_a_name_a_value_is_not_replaced() {
    let mut folder = expansion_with_moves();
    let line = "\tloadspritegfx ANIM_TAG_LAMP\n";
    folder.edit(ANIMS, line, &format!("{line}GLOW_TIME = 4\n"));
    let before = folder.text(ANIMS).to_string();
    let staged = animate(&mut folder, "gBattleAnimMove_MistGlow", &dart());
    assert_eq!(codes(staged), ["UNSUPPORTED_SOURCE_LAYOUT"]);
    assert_eq!(folder.text(ANIMS), before);
}

#[test]
fn an_animation_counts_as_declared_only_where_the_build_declares_it() {
    let use_it = update(
        "moves",
        "MOVE_FEN_SLAP",
        [("animation", text("DimTheLights"))],
    );
    let line = "extern const u8 DimTheLights[];\n";
    for (more, code) in [
        (format!("// {line}"), Err("ANIMATION_NOT_DECLARED")),
        (
            format!("#if 0\n{line}#endif\n"),
            Err("ANIMATION_NOT_DECLARED"),
        ),
        (format!("#ifdef EXTRA\n{line}#endif\n"), Ok(true)),
        (line.to_string(), Ok(false)),
    ] {
        let mut folder = expansion_with_moves();
        let first = "extern const u8 gBattleAnimMove_MistGlow[];\n";
        folder.edit(EXTERNS, first, &format!("{first}{more}"));
        match (folder.stage(&use_it), code) {
            (Ok(staged), Ok(warned)) => {
                let mut found = staged.diagnostics.iter();
                let found = found.any(|d| d.code == "NAME_DEPENDS_ON_BUILD");
                assert_eq!(found, warned, "{more}");
            }
            (Err(problems), Err(code)) => assert_eq!(problems[0].code, code, "{more}"),
            (other, _) => panic!("{more}: {other:?}"),
        }
    }
}

#[test]
fn an_animation_declared_only_in_unbuilt_code_is_declared_for_real() {
    let mut folder = expansion_with_moves();
    let name = "gBattleAnimMove_FenDart";
    let rain = "extern const u8 gBattleAnimGeneral_Rain[];\n";
    let unbuilt = format!("{rain}#if 0\nextern const u8 {name}[];\n#endif\n");
    folder.edit(EXTERNS, rain, &unbuilt);
    animate(&mut folder, name, &dart()).expect("stage");
    let line = format!("extern const u8 {name}[];");
    assert_eq!(folder.text(EXTERNS).matches(&line).count(), 2);
}

#[test]
fn a_value_in_an_animation_some_builds_lack_is_pointed_out() {
    let mut folder = expansion_with_moves();
    folder.put(
        "include/constants/pans.h",
        "#ifdef EXTRA\n#define PAN_LEFT 5\n#endif\n",
    );
    let play = scripts::program(vec![
        verb("playsewithpan", &["SE_CHIRP", "PAN_LEFT"]),
        ScriptOp::End,
    ]);
    let staged = animate(&mut folder, "gBattleAnimMove_FenDart", &play).expect("stage");
    let codes: Vec<_> = staged.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["NAME_DEPENDS_ON_BUILD"]);
}

#[test]
fn a_new_move_does_not_share_a_number_another_move_has() {
    let extra = [("animation", text("Move_FEN_SLAP"))];
    let make = new_move("MOVE_FEN_DART", &extra);
    let mut folder = emerald_with_moves();
    let count = "#define MOVES_COUNT 3\n";
    folder.edit(NUMBERS, count, &format!("#define MOVE_HIDDEN 3\n{count}"));
    let problems = folder.stage(&make).expect_err("3 is taken");
    assert_eq!(problems[0].code, "UNSUPPORTED_SOURCE_LAYOUT");
    assert!(
        problems[0].message.contains("MOVE_HIDDEN"),
        "{}",
        problems[0].message
    );

    let mut folder = emerald_with_moves();
    folder.put("include/constants/other.h", "#define MOVE_TARGET_FAR 3\n");
    folder.stage(&make).expect("not a move's number");
}

#[test]
fn a_move_names_limit_is_the_folders_own() {
    let longest = |folder: &Folder| {
        let all = DecompGen3Adapter.schemas(folder).expect("schemas");
        let moves = all.into_iter().find(|s| s.id == "moves").expect("moves");
        let name = moves.fields.into_iter().find(|f| f.name == "name");
        name.expect("name").field_type
    };
    let mut folder = expansion_with_moves();
    assert_eq!(longest(&folder), FieldType::Text { max_len: 12 });
    folder.put(
        "include/constants/global.h",
        "#define MOVE_NAME_LENGTH 16\n",
    );
    assert_eq!(longest(&folder), FieldType::Text { max_len: 16 });
}

#[test]
fn an_animation_c_code_also_runs_is_pointed_out() {
    for (mut folder, id) in [
        (emerald_with_moves(), "Move_FEN_SLAP"),
        (expansion_with_moves(), "gBattleAnimMove_FenSlap"),
    ] {
        let mut large = folder.clone();
        let table = format!("const u8 *const sLampShow[] = {{ {id} }};\n");
        folder.put("src/lamp_show.c", format!("// {id}\n"));
        let staged = animate(&mut folder.clone(), id, &dart()).expect("stage");
        assert_eq!(staged.diagnostics, [], "only a comment");
        folder.put("src/lamp_show.c", table);
        let staged = animate(&mut folder, id, &dart()).expect("stage");
        let [note] = staged.diagnostics.as_slice() else {
            panic!("{:?}", staged.diagnostics);
        };
        assert_eq!(note.code, "SHARED_ANIMATION");
        assert!(note.message.contains("src/lamp_show.c"), "{}", note.message);

        for n in 0..=MOST_FILES {
            large.put(&format!("src/made_up_{n}.c"), "");
        }
        let staged = animate(&mut large, id, &dart()).expect("stage");
        let codes: Vec<_> = staged.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, ["C_SEARCH_INCOMPLETE"]);
    }
}

#[test]
fn a_new_move_can_follow_one_only_some_builds_have() {
    let mut folder = expansion_with_moves();
    let slap = "    MOVE_FEN_SLAP = 2,\n";
    let extra = format!("{slap}#ifdef EXTRA\n    MOVE_EXTRA,\n#endif\n");
    folder.edit(NUMBERS, slap, &extra);
    let extra = [
        ("animation", text("gBattleAnimMove_FenSlap")),
        ("category", text("DAMAGE_CATEGORY_BODY")),
    ];
    folder
        .stage(&new_move("MOVE_FEN_DART", &extra))
        .expect("stage");
    let after = "#endif\n    MOVE_FEN_DART,\n    MOVES_COUNT_FIRST_SET,\n";
    assert!(folder.text(NUMBERS).contains(after));
}

#[test]
fn an_animation_the_one_above_runs_on_into_is_shared() {
    let mut folder = expansion_with_moves();
    let above = "\twaitforvisualfinish\n\tend\n\ngBattleAnimMove_FenSlap::\n";
    let runs_on = above.replace("\tend\n", "");
    folder.edit(ANIMS, above, &runs_on);
    let staged = animate(&mut folder, "gBattleAnimMove_FenSlap", &dart()).expect("stage");
    let [note] = staged.diagnostics.as_slice() else {
        panic!("{:?}", staged.diagnostics);
    };
    assert_eq!(note.code, "SHARED_ANIMATION");
    assert!(
        note.message.contains("1 other animation"),
        "{}",
        note.message
    );
}
