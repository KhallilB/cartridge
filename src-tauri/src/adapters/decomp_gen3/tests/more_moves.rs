use super::moves::*;
use super::*;

#[test]
fn an_animation_with_parts_can_be_staged_again_and_changed() {
    let part = |label: &str, ops: Vec<ScriptOp>| ScriptBlock {
        label: label.into(),
        ops,
    };
    let call = |target: &str| ScriptOp::Call {
        target: target.into(),
    };
    let chain = |frames: &str| {
        let mut all = scripts::program(vec![call("A"), ScriptOp::End]);
        let wait = verb("delay", &[frames]);
        all.blocks.extend([
            part("A", vec![call("B"), ScriptOp::Return]),
            part("B", vec![wait, ScriptOp::Return]),
        ]);
        all
    };
    for (mut folder, id) in [
        (expansion_with_moves(), "gBattleAnimMove_FenSlap"),
        (emerald_with_moves(), "Move_FEN_SLAP"),
    ] {
        for frames in ["=3", "=4"] {
            animate(&mut folder, id, &chain(frames)).expect("change");
            let again = animate(&mut folder, id, &chain(frames)).expect("again");
            assert!(again.patches.is_empty(), "{}", folder.text(ANIMS));
        }
        let use_it = format!("\tcall {id}_B\n\tdelay 6\n\tend\n\n{id}:");
        folder.edit(ANIMS, &format!("\tend\n\n{id}:"), &use_it);
        assert_eq!(
            codes(animate(&mut folder, id, &chain("=5"))),
            ["SCRIPT_LABEL_IN_USE"]
        );
    }
}

#[test]
fn a_new_move_says_its_contest_values_are_missing() {
    for (mut folder, extra) in [
        (
            emerald_with_moves(),
            vec![("animation", text("Move_FEN_SLAP"))],
        ),
        (
            expansion_with_moves(),
            vec![
                ("animation", text("gBattleAnimMove_FenSlap")),
                ("category", text("DAMAGE_CATEGORY_BODY")),
            ],
        ),
    ] {
        let staged = folder
            .stage(&new_move("MOVE_FEN_DART", &extra))
            .expect("move");
        assert_eq!(staged.diagnostics[0].code, "CONTEST_DATA_NOT_SET");
        assert_eq!(staged.diagnostics[0].severity, DiagnosticSeverity::Info);
    }
}

#[test]
fn a_move_name_is_as_long_as_the_folder_allows() {
    let rename = |name: &str| update("moves", "MOVE_FEN_SLAP", [("name", text(name))]);
    let mut folder = expansion_with_moves();
    folder.stage(&rename("Fen Slap Fen")).expect("12 letters");
    assert_eq!(
        codes(folder.stage(&rename("Fen Slap Fens"))),
        ["NAME_LENGTH"]
    );
    folder.put(
        "include/constants/global.h",
        "#define MOVE_NAME_LENGTH 16\n",
    );
    folder
        .stage(&rename("Fen Slap Fens"))
        .expect("13 of 16 letters");
    assert_eq!(
        codes(folder.stage(&rename("Fen Slap Fen Slap"))),
        ["NAME_LENGTH"]
    );
}

#[test]
fn descriptions_listed_by_the_move_itself_are_followed() {
    let mut folder = emerald_with_moves();
    let texts = folder.text(TEXTS).replace(" - 1]", "]");
    folder.put(TEXTS, texts);
    let extra = [("animation", text("Move_FEN_SLAP"))];
    folder
        .stage(&new_move("MOVE_FEN_DART", &extra))
        .expect("move");
    let row = "    [MOVE_FEN_DART] = sFenDartDescription,\n};\n";
    assert!(folder.text(TEXTS).ends_with(row), "{}", folder.text(TEXTS));
    assert_eq!(
        read(&folder, "moves", "MOVE_MIST_GLOW")["description"],
        text("Glows in the\nmist.")
    );
}

#[test]
fn windows_line_endings_are_kept_in_every_older_table() {
    let mut folder = emerald_with_moves();
    for path in [NUMBERS, STATS, NAMES, TEXTS, ANIMS] {
        let text = folder.text(path).replace('\n', "\r\n");
        folder.put(path, text);
    }
    let extra = [("animation", text("Move_FEN_SLAP"))];
    folder
        .stage(&new_move("MOVE_FEN_DART", &extra))
        .expect("move");
    let new = [("description", text("Slams\nagain."))];
    folder
        .stage(&update("moves", "MOVE_FEN_SLAP", new))
        .expect("change");
    for path in [NUMBERS, STATS, NAMES, TEXTS, ANIMS] {
        let text = folder.text(path);
        assert_eq!(
            text.matches("\r\n").count(),
            text.matches('\n').count(),
            "{path}"
        );
        assert!(!text.contains("\r\r"), "{path}");
    }
}

#[test]
fn an_expansion_description_kept_elsewhere_is_not_changed_for_others() {
    let mut folder = expansion_with_moves();
    folder.edit(INFO, "COMPOUND_STRING(\"Slaps.\")", "sSharedSlapText");
    folder.put("include/slap.h", "extern const u8 sSharedSlapText[];\n");
    let new = [("description", text("Slams."))];
    folder
        .stage(&update("moves", "MOVE_FEN_SLAP", new))
        .expect("change");
    let line = "        .description = COMPOUND_STRING(\"Slams.\"),\n";
    assert!(folder.text(INFO).contains(line), "{}", folder.text(INFO));
}

#[test]
fn a_new_move_targets_whatever_this_folder_calls_the_usual_target() {
    let mut folder = expansion_with_moves();
    folder.edit(
        "include/constants/battle.h",
        "MOVE_TARGET_SELECTED",
        "TARGET_SELECTED",
    );
    let extra = [
        ("animation", text("gBattleAnimMove_FenSlap")),
        ("category", text("DAMAGE_CATEGORY_BODY")),
    ];
    folder
        .stage(&new_move("MOVE_FEN_DART", &extra))
        .expect("move");
    let made = read(&folder, "moves", "MOVE_FEN_DART");
    assert_eq!(made["target"], text("TARGET_SELECTED"));
}

#[test]
fn a_comma_inside_brackets_does_not_start_another_value() {
    let mut folder = expansion_with_moves();
    let colour = "\tcreatevisualtask AnimTask_Tint, 2, RGB(1, 2, 3), 4\n";
    folder.edit(
        ANIMS,
        "\tcall DimTheLights\n",
        &format!("{colour}\tcall DimTheLights\n"),
    );
    let tint = |values: &[&str]| {
        let args = [&["AnimTask_Tint", "=2"], values].concat();
        scripts::program(vec![verb("createvisualtask", &args), ScriptOp::End])
    };
    let id = "gBattleAnimMove_FenDart";
    animate(&mut folder, id, &tint(&["0", "4"])).expect("a colour is one value");
    assert_eq!(
        codes(animate(&mut folder, id, &tint(&["1", "2", "3", "4"]))),
        ["ANIM_VALUE_COUNT"]
    );
}

#[test]
fn a_move_can_use_only_an_animation_the_game_can_run() {
    let use_it = |label: &str| update("moves", "MOVE_FEN_SLAP", [("animation", text(label))]);
    let mut old = emerald_with_moves();
    assert_eq!(
        codes(old.stage(&use_it("gBattleAnims_General"))),
        ["NOT_AN_ANIMATION"]
    );
    old.stage(&use_it("Move_NONE"))
        .expect("two labels on one animation");

    let mut new = expansion_with_moves();
    new.edit(
        ANIMS,
        "DimTheLights:\n",
        "Lamps:\n\t.4byte 1\n\nDimTheLights:\n",
    );
    assert_eq!(codes(new.stage(&use_it("Lamps"))), ["NOT_AN_ANIMATION"]);
    assert_eq!(
        codes(new.stage(&use_it("DimTheLights"))),
        ["ANIMATION_NOT_DECLARED"]
    );
    new.stage(&use_it("gBattleAnimMove_MistGlow"))
        .expect("declared");
    let shared = scripts::program(vec![verb("call_shared", &["Lamps"]), ScriptOp::End]);
    assert_eq!(
        codes(animate(&mut new, "gBattleAnimMove_FenDart", &shared)),
        ["NOT_AN_ANIMATION"]
    );
    // An older expansion keeps them in a list of their own, which isn't followed.
    let info = new.text(INFO).replace(
        "        .battleAnimScript = gBattleAnimMove_MistGlow,\n",
        "",
    );
    new.put(INFO, info);
    assert_eq!(
        codes(new.stage(&use_it("gBattleAnimMove_FenSlap"))),
        ["UNSUPPORTED_SOURCE_LAYOUT"]
    );
}

#[test]
fn everything_an_animation_is_shared_by_is_counted() {
    let note = |folder: &mut Folder, id: &str| {
        let staged = animate(folder, id, &dart()).expect("replace");
        let found: Vec<_> = staged.diagnostics.into_iter().map(|d| d.message).collect();
        found.join("\n")
    };
    let mut old = emerald_with_moves();
    assert_eq!(note(&mut old, "Move_MIST_GLOW"), "");
    // Move 0's label is right above, so it runs the same steps.
    old.edit(ANIMS, "\t.4byte Move_NONE\n", "\t.4byte Move_STILL\n");
    old.edit(
        ANIMS,
        "\nMove_FEN_SLAP:\n",
        "\nMove_STILL:\nMove_FEN_SLAP:\n",
    );
    assert!(note(&mut old, "Move_FEN_SLAP").contains("2 moves"));
    old.edit(
        ANIMS,
        "\t.4byte Move_FEN_SLAP\n",
        "\t.4byte Move_MIST_GLOW\n",
    );
    assert!(note(&mut old, "Move_MIST_GLOW").contains("2 moves"));

    let mut new = expansion_with_moves();
    assert_eq!(note(&mut new, "gBattleAnimMove_FenSlap"), "");
    new.edit(
        ANIMS,
        "DimTheLights:\n",
        "DimTheLights:\n\tcall gBattleAnimMove_FenSlap\n",
    );
    assert!(note(&mut new, "gBattleAnimMove_FenSlap").contains("1 other animation"));
}

#[test]
fn a_new_animation_does_not_take_a_name_the_file_already_uses() {
    let mut folder = expansion_with_moves();
    let before = folder.text(ANIMS).to_string();
    for taken in ["gReedSpriteTemplate", "AnimTask_Fade", "SLAP_SLOW"] {
        assert_eq!(
            codes(animate(&mut folder, taken, &dart())),
            ["SCRIPT_LABEL_IN_USE"],
            "{taken}"
        );
    }
    assert_eq!(folder.text(ANIMS), before);
}

#[test]
fn a_move_flag_is_one_moves_use_or_have_beside_theirs() {
    let mut folder = emerald_with_moves();
    folder.edit(
        "include/constants/pokemon.h",
        "#define FLAG_ECHOES",
        "#define FLAG_RIPPLES (1 << 2)\n#define FLAG_ECHOES",
    );
    let set = |name: &str| update("moves", "MOVE_FEN_SLAP", [("flags", flags(&[name]))]);
    folder
        .stage(&set("FLAG_RIPPLES"))
        .expect("beside the others");
    assert_eq!(
        codes(folder.stage(&set("FLAG_FEN_DRAINED"))),
        ["UNKNOWN_MOVE_FLAG"]
    );
    assert_eq!(
        codes(folder.stage(&set("FLAG_RIPPLE"))),
        ["UNKNOWN_MOVE_FLAG"]
    );
}

#[test]
fn a_value_that_would_lose_part_of_itself_is_left_alone_or_warned_about() {
    let flags_to = |folder: &mut Folder| {
        folder.stage(&update(
            "moves",
            "MOVE_MIST_GLOW",
            [("flags", flags(&["FLAG_ECHOES"]))],
        ))
    };
    let was = "= FLAG_TOUCHES | FLAG_ECHOES";
    for now in [
        "= FLAG_TOUCHES | (1 << 6)",
        "= FLAG_TOUCHES | 0x40",
        "= FLAG_TOUCHES /* why */ | FLAG_ECHOES",
        "= FLAG_TOUCHES & ~FLAG_ECHOES",
    ] {
        let mut folder = emerald_with_moves();
        folder.edit(STATS, was, now);
        assert_eq!(
            codes(flags_to(&mut folder)),
            ["UNSUPPORTED_SOURCE_LAYOUT"],
            "{now}"
        );
    }
    let power = |folder: &mut Folder| {
        folder.stage(&update(
            "moves",
            "MOVE_FEN_SLAP",
            [("power", FieldValue::U8(45))],
        ))
    };
    let mut folder = expansion_with_moves();
    folder.edit(INFO, ".power = 60", ".power = SLAP_POWER");
    folder.put("include/slaps.h", "#define SLAP_POWER 60\n");
    let staged = power(&mut folder).expect("a name stands for a number");
    assert_eq!(staged.diagnostics[0].code, "CONFIG_VALUE_REPLACED");
    let mut folder = expansion_with_moves();
    folder.edit(INFO, ".power = 60", ".power = NEW ? 60 : /* before */ 50");
    assert_eq!(codes(power(&mut folder)), ["UNSUPPORTED_SOURCE_LAYOUT"]);
    let mut folder = expansion_with_moves();
    folder.edit(INFO, "NG(\"Slaps.\")", "NG(\"Sl\" /* a pause */ \"aps.\")");
    let describe = update("moves", "MOVE_FEN_SLAP", [("description", text("Slams."))]);
    assert_eq!(
        codes(folder.stage(&describe)),
        ["UNSUPPORTED_SOURCE_LAYOUT"]
    );
}
