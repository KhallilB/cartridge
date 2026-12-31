//! What a move or an animation may be, and what its change writes or says.

use super::moves::*;
use super::*;

const SLAP: &str = "MOVE_FEN_SLAP";
const ANIM: &str = "gBattleAnimMove_FenDart";
const REFUSED: [&str; 1] = ["UNSUPPORTED_SOURCE_LAYOUT"];

fn change<const N: usize>(id: &str, fields: [(&str, FieldValue); N]) -> AuthoringMutation {
    update("moves", id, fields)
}

/// The changed file with only this move's lines.
fn entry(folder: &Folder, path: &str, id: &str) -> String {
    let text = folder.text(path);
    let from = text.find(&format!("[{id}] =")).expect("entry");
    let end = text[from..].find("\n    },").expect("end");
    text[from..from + end].to_string()
}

fn only(name: &str, args: &[&str]) -> ScriptProgram {
    scripts::program(vec![verb(name, args), ScriptOp::End])
}

fn sprite(template: &str, value: &str) -> ScriptProgram {
    let args = [template, "ANIM_TARGET", "=2", "0", "0", value];
    only("createsprite", &args)
}

#[test]
fn an_animation_step_is_offered_when_the_folder_has_its_command() {
    let all = DecompGen3Adapter.script_verbs(&expansion_with_moves());
    let find = |name: &str| all.iter().find(|v| v.name == name).expect("step");
    assert!(find("delay").available && find("call_shared").available);
    assert!(!find("blendoff").available);
    let params = |name: &str| find(name).params.iter().map(|p| p.name.as_str());
    assert_eq!(params("delay").collect::<Vec<_>>(), ["frames"]);
    assert_eq!(params("createsprite").next_back(), Some("value8"));
}

#[test]
fn moves_and_animations_can_be_changed_only_in_a_folder_that_can_be_edited() {
    let mut folder = expansion_with_moves();
    let schema = |folder: &Folder, id: &str| {
        let all = DecompGen3Adapter.schemas(folder).expect("schemas");
        all.into_iter().find(|s| s.id == id).expect("schema")
    };
    let kinds = ["moves", "battle_anims"];
    for kind in kinds {
        let can = schema(&folder, kind).operations;
        assert!(can.contains(&SchemaOperation::Update), "{kind}");
        assert!(can.contains(&SchemaOperation::Create), "{kind}");
    }
    let fields = schema(&folder, "moves").fields;
    let kind = |name: &str| fields.iter().find(|f| f.name == name).expect("field");
    assert_eq!(kind("priority").field_type, FieldType::I8);
    assert_eq!(kind("power").field_type, FieldType::U8);
    folder.files.remove("include/constants/flags.h");
    for kind in kinds {
        assert_eq!(schema(&folder, kind).operations, [SchemaOperation::Read]);
    }
}

#[test]
fn moves_and_animations_are_listed_once_by_their_own_names() {
    let mut old = emerald_with_moves();
    old.edit(ANIMS, ".4byte Move_FEN_SLAP", ".4byte Move_MIST_GLOW");
    let want = ["Move_NONE", "Move_MIST_GLOW", "Move_COUNT"];
    assert_eq!(ids(&old, "battle_anims"), want);
    let moves = DecompGen3Adapter.list_entities(&old, "moves");
    assert_eq!(moves.expect("list")[1].label, "MIST GLOW");

    let new = expansion_with_moves();
    let want = ["gBattleAnimMove_MistGlow", "gBattleAnimMove_FenSlap"];
    assert_eq!(ids(&new, "battle_anims"), want);
    let FieldValue::Text(script) = &read(&new, "battle_anims", want[1])["source"] else {
        panic!("no script");
    };
    assert!(script.starts_with("gBattleAnimMove_FenSlap::"), "{script}");
}

#[test]
fn a_label_right_above_a_list_is_not_an_animation() {
    let mut folder = emerald_with_moves();
    let list = "gBattleAnims_General::";
    folder.edit(ANIMS, list, &format!("Move_ODD:\n{list}"));
    let use_it = change(SLAP, [("animation", text("Move_ODD"))]);
    assert_eq!(codes(folder.stage(&use_it)), ["NOT_AN_ANIMATION"]);
}

#[test]
fn the_list_of_animations_is_counted_only_when_every_line_is_plain() {
    let use_it = change(SLAP, [("animation", text("Move_NONE"))]);
    let row = "\t.4byte Move_MIST_GLOW\n";
    for (to, plain) in [
        (format!("\n{row}"), true),
        (format!("\t@ the first real one\n{row}"), true),
        (format!("#if 1\n{row}#endif\n"), false),
        (format!("{row}\t(Move_NONE)\n"), false),
        ("\t.4byte\n".to_string(), false),
    ] {
        let mut folder = emerald_with_moves();
        folder.edit(ANIMS, row, &to);
        let refused = codes(folder.stage(&use_it));
        assert_eq!(refused.is_empty(), plain, "{to}: {refused:?}");
    }
    // The last row stands for no move, and a folder may do without it.
    let mut folder = emerald_with_moves();
    folder.edit(ANIMS, "\t.4byte Move_COUNT @ never used\n", "");
    folder.stage(&use_it).expect("one row for each move");
    let after = folder.text(ANIMS);
    assert!(after.contains(&format!("{row}\t.4byte Move_NONE\n\n")));
}

#[test]
fn an_animations_label_is_checked_and_stays_as_public_as_it_was() {
    let mut folder = expansion_with_moves();
    let bad = animate(&mut folder, "gBattleAnimMove_Fen Dart", &dart());
    let [problem] = &bad.expect_err("a space")[..] else {
        panic!("more than one problem");
    };
    assert_eq!(problem.code, "INVALID_SCRIPT_LABEL");
    assert_eq!(problem.field_path.as_deref(), Some("/id"));

    let mut folder = emerald_with_moves();
    folder.edit(ANIMS, "\nMove_FEN_SLAP:\n", "\nMove_FEN_SLAP::\n");
    for id in ["Move_MIST_GLOW", "Move_FEN_SLAP", "Move_FEN_DART"] {
        animate(&mut folder, id, &dart()).expect("stage");
    }
    for start in ["Move_MIST_GLOW:", "Move_FEN_SLAP::", "Move_FEN_DART:"] {
        let whole = format!("\n{start}\n\tloadspritegfx");
        assert!(folder.text(ANIMS).contains(&whole), "{start}");
    }
}

#[test]
fn an_animations_own_labels_and_parts_are_not_others_that_share_it() {
    let message = |folder: &mut Folder, id: &str, program: &ScriptProgram| {
        let staged = animate(folder, id, program).expect("stage");
        let found = staged.diagnostics.into_iter().map(|d| d.message);
        found.collect::<String>()
    };
    let mut old = emerald_with_moves();
    old.edit(ANIMS, ".4byte Move_NONE", ".4byte Move_STILL");
    let slap = "\nMove_FEN_SLAP:\n";
    old.edit(ANIMS, slap, "\nMove_STILL:\nMove_FEN_SLAP:\n");
    let said = message(&mut old, "Move_FEN_SLAP", &dart());
    let want = "2 moves and 0 other animations run Move_FEN_SLAP,";
    assert!(said.starts_with(want), "{said}");

    let mut new = expansion_with_moves();
    let slap = "gBattleAnimMove_FenSlap";
    let start = "DimTheLights:\n";
    new.edit(ANIMS, start, &format!("{start}\tcall {slap}\n"));
    let said = message(&mut new, slap, &dart());
    let want = format!("1 move and 1 other animation run {slap},");
    assert!(said.starts_with(&want), "{said}");

    let mut round = scripts::program(vec![ScriptOp::Jump { target: "A".into() }]);
    let main = round.blocks[0].label.clone();
    round.blocks.push(ScriptBlock {
        label: "A".into(),
        ops: vec![verb("delay", &["=3"]), ScriptOp::Jump { target: main }],
    });
    let mut new = expansion_with_moves();
    for _ in 0..2 {
        assert_eq!(message(&mut new, slap, &round), "");
    }
}

#[test]
fn an_animation_is_declared_only_after_one_declared_the_usual_way() {
    let mut folder = expansion_with_moves();
    folder.edit(EXTERNS, "_FenSlap[];", "_FenSlap[8];");
    assert_eq!(codes(animate(&mut folder, ANIM, &dart())), REFUSED);
}

#[test]
fn a_value_is_a_number_or_a_name_that_an_animation_here_already_uses() {
    let unknown = ["UNKNOWN_DECOMP_SYMBOL"];
    let mut folder = emerald_with_moves();
    let last = "Move_FEN_SLAP:\n";
    let more =
        format!("{last}\tcreatevisualtask AnimTask_Tint, 2, RGB(1, 2, 3), 70000, TINT_SLOW\n");
    folder.edit(ANIMS, last, &more);
    let mut stage = |value: &str| {
        let program = sprite("gReedSpriteTemplate", value);
        codes(animate(&mut folder, "Move_FEN_DART", &program))
    };
    assert_eq!(stage("TINT_SLOW"), [""; 0]);
    for wrong in ["RGB(1, 2, 3)", "70000", "General_Rain"] {
        assert_eq!(stage(wrong), unknown, "{wrong}");
    }
}

#[test]
fn a_part_of_an_animation_is_one_the_same_step_is_given_elsewhere() {
    let mut folder = expansion_with_moves();
    for name in ["AnimTask_Fade", "gReedSpriteTemplat"] {
        let problems = animate(&mut folder, ANIM, &sprite(name, "0")).expect_err("refused");
        assert_eq!(problems[0].code, "UNKNOWN_ANIM_PART", "{name}");
        let near = &problems[0].constraints["nearest"];
        assert_eq!(near, "gReedSpriteTemplate", "{name}");
    }
    let problems = animate(&mut folder, ANIM, &only("delay", &["=1", "=2"]));
    assert_eq!(codes(problems), ["INVALID_VERB_ARITY"]);
}

#[test]
fn reading_a_move_says_only_what_a_build_setting_decides() {
    let mut folder = expansion_with_moves();
    let slap = read(&folder, "moves", SLAP);
    let decided = "echoes = B_NEW_NUMBERS >= SET_2";
    assert_eq!(slap["set_by_config"], text(decided));
    let on = "        .touches = TRUE,\n";
    folder.edit(INFO, on, &format!("#if B_NEW_NUMBERS\n{on}#endif\n"));
    let slap = read(&folder, "moves", SLAP);
    assert_eq!(slap["flags"], flags(&[]));
    let decided = format!("touches = TRUE\n{decided}");
    assert_eq!(slap["set_by_config"], text(&decided));
    let old = read(&emerald_with_moves(), "moves", SLAP);
    assert!(!old.contains_key("set_by_config"));
}

#[test]
fn a_story_flag_is_not_a_move_flag_whatever_else_a_move_holds() {
    let story = "include/constants/flags.h";
    let set = change(SLAP, [("flags", flags(&["FLAG_FEN_DRAINED"]))]);
    for (from, to) in [
        (".power = 60", ".power = FLAG_FEN_DRAINED"),
        (".flags = 0,", ".flags = NOTHING_YET,"),
    ] {
        let mut folder = emerald_with_moves();
        let more = format!("{}#define NOTHING_YET 0\n", folder.text(story));
        folder.put(story, more);
        folder.edit(STATS, from, to);
        assert_eq!(codes(folder.stage(&set)), ["UNKNOWN_MOVE_FLAG"], "{to}");
    }
}

#[test]
fn a_description_has_one_to_two_hundred_letters() {
    for (length, fits) in [(0, false), (1, true), (200, true), (201, false)] {
        let mut folder = expansion_with_moves();
        let long = change(SLAP, [("description", text(&"a".repeat(length)))]);
        let want: &[&str] = if fits { &[] } else { &["CONSTRAINT_VIOLATION"] };
        assert_eq!(codes(folder.stage(&long)), want, "{length}");
    }
}

#[test]
fn flags_are_written_exactly_as_asked() {
    let mut old = emerald_with_moves();
    old.stage(&change("MOVE_MIST_GLOW", [("flags", flags(&[]))]))
        .expect("none");
    assert!(entry(&old, STATS, "MOVE_MIST_GLOW").contains(".flags = 0,"));

    let set = change(SLAP, [("flags", flags(&["echoes"]))]);
    let mut new = expansion_with_moves();
    let staged = new.stage(&set).expect("change");
    let [note] = &staged.diagnostics[..] else {
        panic!("{:?}", staged.diagnostics);
    };
    assert!(note
        .message
        .starts_with("echoes was B_NEW_NUMBERS >= SET_2"));
    let after = entry(&new, INFO, SLAP);
    assert!(after.contains(".touches = FALSE,") && after.contains(".echoes = TRUE,"));

    let mut new = expansion_with_moves();
    let none = change("MOVE_MIST_GLOW", [("flags", flags(&[]))]);
    assert_eq!(notes(new.stage(&none)), [""; 0]);
    let after = entry(&new, INFO, "MOVE_MIST_GLOW");
    assert!(after.contains(".echoes = FALSE,") && !after.contains("touches"));

    let mut noted = expansion_with_moves();
    noted.edit(
        INFO,
        "= B_NEW_NUMBERS >= SET_2,",
        "= B_NEW_NUMBERS /* set 2 */ >= 2,",
    );
    assert_eq!(codes(noted.stage(&set)), REFUSED);
}

#[test]
fn a_plain_change_says_nothing_and_a_missing_value_is_added() {
    let mut folder = expansion_with_moves();
    folder.edit(INFO, "COMPOUND_STRING(\"Slaps.\")", "sSharedSlapText");
    folder.put("include/slap.h", "extern const u8 sSharedSlapText[];\n");
    let new = [
        ("power", FieldValue::U8(65)),
        ("description", text("Slams.")),
    ];
    assert_eq!(notes(folder.stage(&change(SLAP, new))), [""; 0]);
    let power = change("MOVE_NONE", [("power", FieldValue::U8(5))]);
    folder.stage(&power).expect("it had none");
    let after = entry(&folder, INFO, "MOVE_NONE");
    assert!(after.ends_with("\n        .power = 5,"), "{after}");
}

#[test]
fn a_text_kept_somewhere_unknown_is_not_replaced() {
    for (from, to, field) in [
        ("COMPOUND_STRING(\"Fen Slap\")", "sSlapName", "name"),
        ("COMPOUND_STRING(\"Slaps.\")", "0", "description"),
    ] {
        let mut folder = expansion_with_moves();
        folder.edit(INFO, from, to);
        let edit = change(SLAP, [(field, text("Slam"))]);
        assert_eq!(codes(folder.stage(&edit)), REFUSED, "{field}");
    }
}

#[test]
fn a_new_move_needs_a_folder_whose_moves_show_how_they_are_written() {
    let make = |id: &str| {
        let extra = [
            ("animation", text("gBattleAnimMove_FenSlap")),
            ("category", text("DAMAGE_CATEGORY_BODY")),
        ];
        new_move(id, &extra)
    };
    let mut no_names = expansion_with_moves();
    let info = no_names
        .text(INFO)
        .replace(".name = COMPOUND_STRING(", ".name = NAMED(1, ");
    no_names.put(INFO, info);
    // Its name and its description.
    let both = codes(no_names.stage(&make("MOVE_FEN_DART")));
    assert_eq!(both, [REFUSED[0]; 2]);

    let mut elsewhere = expansion_with_moves();
    let info = elsewhere.text(INFO).replace(".battleAnimScript", ".other");
    elsewhere.put(INFO, info);
    assert_eq!(codes(elsewhere.stage(&make("MOVE_FEN_DART"))), REFUSED);
    let power = change(SLAP, [("power", FieldValue::U8(65))]);
    elsewhere.stage(&power).expect("not about its animation");

    let long = |letters: usize| format!("MOVE_{}", "A".repeat(letters));
    for (id, fits) in [
        ("MOVE_FEN_2".to_string(), true),
        (long(40), true),
        (long(41), false),
    ] {
        let want: &[&str] = if fits { &[] } else { &["INVALID_MOVE_ID"] };
        let mut folder = expansion_with_moves();
        assert_eq!(codes(folder.stage(&make(&id))), want, "{id}");
    }
}

#[test]
fn a_description_does_not_take_a_name_already_in_its_file() {
    let mut folder = emerald_with_moves();
    let first = "static const u8 sNullDescription[]";
    let taken = "static const u8 sFenDartDescription[] = _(\"\");\n";
    folder.edit(TEXTS, first, &format!("{taken}{first}"));
    let extra = [("animation", text("Move_FEN_SLAP"))];
    let make = new_move("MOVE_FEN_DART", &extra);
    assert_eq!(codes(folder.stage(&make)), REFUSED);
}
