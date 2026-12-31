//! What a script, its labels and its steps may be, and which of the folder's files decide it.

use super::scripts::*;
use super::*;

const KEEPER: &str = "HollowFen_EventScript_Keeper";
const NEW: &str = "MAP_HOLLOW_FEN:Fen_New";
const MACROS: &str = "asm/macros/event.inc";

/// One step, then the end.
fn only(op: ScriptOp) -> ScriptProgram {
    program(vec![op, ScriptOp::End])
}

fn walk(actor: &str, counts: &[u16]) -> ScriptOp {
    let step = |count: &u16| MovementStep {
        direction: Direction::Down,
        count: *count,
    };
    ScriptOp::MoveActor {
        actor: actor.into(),
        steps: counts.iter().map(step).collect(),
    }
}

fn warp(direction: Option<Direction>, x: u16) -> ScriptOp {
    ScriptOp::Warp {
        map_ref: "MAP_TIDAL_TOWER".into(),
        x,
        y: 1,
        direction,
    }
}

fn refused(folder: &Folder, id: &str, script: &ScriptProgram) -> Option<String> {
    codes(stage(&mut folder.clone(), id, script))
        .into_iter()
        .next()
}

/// A script of a jump to its own second part.
fn two_parts() -> ScriptProgram {
    let target = "Done".into();
    let mut two = program(vec![ScriptOp::Jump { target }]);
    two.blocks.push(ScriptBlock {
        label: "Done".into(),
        ops: vec![ScriptOp::End],
    });
    two
}

#[test]
fn scripts_can_be_made_and_changed_only_in_a_complete_folder() {
    use SchemaOperation::*;
    let mut read_only = emerald();
    read_only.files.remove("include/constants/flags.h");
    for (folder, can_edit) in [(emerald(), true), (read_only, false)] {
        let schemas = DecompGen3Adapter.schemas(&folder).expect("schemas");
        let scripts = schemas.iter().find(|s| s.id == "map_scripts");
        let all: &[_] = if can_edit {
            &[Read, Create, Update]
        } else {
            &[Read]
        };
        assert_eq!(scripts.expect("schema").operations, all);
        let all = DecompGen3Adapter.capabilities(&folder);
        let edit = all.iter().find(|c| c.kind == CapabilityKind::ScriptEdit);
        assert_eq!(edit.expect("listed").available, can_edit);
    }
}

#[test]
fn a_label_must_be_a_new_name_the_assembler_can_read() {
    let folder = emerald();
    let longest = "F".repeat(100);
    for (label, code) in [
        ("Fen_2", None),
        (longest.as_str(), None),
        (&"F".repeat(101), Some("INVALID_SCRIPT_LABEL")),
        ("2_Fen", Some("INVALID_SCRIPT_LABEL")),
        ("Fen New", Some("INVALID_SCRIPT_LABEL")),
        ("Fen:\n\tend\nX", Some("INVALID_SCRIPT_LABEL")),
        ("", Some("INVALID_SCRIPT_LABEL")),
    ] {
        let id = format!("MAP_HOLLOW_FEN:{label}");
        let found = refused(&folder, &id, &program(vec![ScriptOp::End]));
        assert_eq!(found.as_deref(), code, "{label:?}");
    }
    let mut spaced = two_parts();
    spaced.blocks[1].label = "All Done".into();
    spaced.blocks[0].ops = vec![ScriptOp::End];
    let problems = stage(&mut folder.clone(), NEW, &spaced).expect_err("refused");
    assert_eq!(problems[0].code, "INVALID_SCRIPT_LABEL");
    assert_eq!(problems[0].field_path.as_deref(), Some("/blocks/1/label"));

    // The message is written under a label of its own, which this block already has.
    let mut same = say("Hi.");
    same.blocks.push(ScriptBlock {
        label: "Text1".into(),
        ops: vec![ScriptOp::End],
    });
    let problems = stage(&mut folder.clone(), NEW, &same).expect_err("refused");
    assert_eq!(problems[0].code, "INVALID_SCRIPT_LABEL");
    assert_eq!(problems[0].field_path.as_deref(), Some("/blocks"));
}

#[test]
fn a_script_belongs_to_the_map_whose_file_it_is_in() {
    let mut folder = emerald();
    folder.put("data/scripts/shared.inc", "Shared_One::\n\tend\n");
    let tower = read(&folder, "map_scripts", "TidalTower_MapScripts");
    let map = FieldValue::EntityRef("MAP_TIDAL_TOWER".into());
    assert_eq!(tower["map_id"], map);
    assert!(!read(&folder, "map_scripts", "Shared_One").contains_key("map_id"));
    let script = program(vec![ScriptOp::End]);
    for (id, code) in [
        ("Shared_One", "SHARED_SCRIPT"),
        ("MAP_NOWHERE:Fen_New", "UNKNOWN_DECOMP_SYMBOL"),
        ("Fen_Unheard_Of", "MISSING_SCRIPT_MAP"),
    ] {
        assert_eq!(refused(&folder, id, &script).as_deref(), Some(code), "{id}");
    }
    let taken = stage(&mut folder, "MAP_HOLLOW_FEN:Shared_One", &script);
    let problems = taken.expect_err("taken");
    assert_eq!(problems[0].code, "SCRIPT_LABEL_IN_USE");
    assert_eq!(problems[0].constraints["file"], "data/scripts/shared.inc");
}

#[test]
fn a_file_is_taken_as_generated_only_when_it_says_so() {
    let script = say("Hi.");
    for (line, code) in [
        ("# 1 \"scripts.pory\"\n", Some("UNSUPPORTED_SOURCE_LAYOUT")),
        ("# see scripts.pory\n", None),
        ("@ was \"scripts.pory\"\n", None),
    ] {
        let mut folder = emerald();
        folder.put(SCRIPTS, line.to_string() + folder.text(SCRIPTS));
        assert_eq!(refused(&folder, KEEPER, &script).as_deref(), code, "{line}");
    }
    let mut folder = with_poryscript();
    folder.put(PORY, "# 1 \"old.pory\"\n".to_string() + folder.text(PORY));
    assert_eq!(refused(&folder, KEEPER, &script), None);
    folder.files.remove("tools/poryscript/README.md");
    folder.put("Makefile", "%.inc: %.pory\n\ttools/bin/poryscript\n");
    assert_eq!(
        refused(&folder, KEEPER, &script),
        None,
        "its Makefile runs it"
    );
}

#[test]
fn a_new_script_starts_on_a_line_of_its_own() {
    let script = program(vec![ScriptOp::End]);
    for (before, after) in [
        ("", "\nFen_New::\n\tend\n"),
        ("Top::\n\tend", "Top::\n\tend\n\nFen_New::\n\tend\n"),
        ("Top::\n\tend\n", "Top::\n\tend\n\nFen_New::\n\tend\n"),
    ] {
        let mut folder = emerald();
        folder.put(SCRIPTS, before);
        stage(&mut folder, NEW, &script).expect("stage");
        assert_eq!(folder.text(SCRIPTS), after);
    }
}

#[test]
fn text_with_nothing_in_it_or_nothing_after_a_line_break_is_still_whole() {
    let battle = only(ScriptOp::StartTrainerBattle {
        trainer_ref: "trainers:TRAINER_WREN".into(),
    });
    let line = "Hello.\n";
    let mut asm = emerald();
    stage(&mut asm, NEW, &battle).expect("stage");
    let want = "\ttrainerbattle_no_intro TRAINER_WREN, Fen_New_Text1\n\tend\n\nFen_New_Text1:\n\t.string \"$\"\n";
    assert!(asm.text(SCRIPTS).ends_with(want), "{}", asm.text(SCRIPTS));
    let mut pory = with_poryscript();
    stage(&mut pory, NEW, &battle).expect("stage");
    let want = "text Fen_New_Text1 {\n    \"\"\n}\n";
    assert!(pory.text(PORY).ends_with(want), "{}", pory.text(PORY));
    stage(&mut pory, "MAP_HOLLOW_FEN:Fen_More", &say(line)).expect("stage");
    let want = "text Fen_More_Text1 {\n    \"Hello.\\n\"\n}\n";
    assert!(pory.text(PORY).ends_with(want), "{}", pory.text(PORY));
}

#[test]
fn each_step_is_offered_only_with_the_commands_it_is_written_with() {
    let offered = |folder: &Folder, name: &str| {
        let all = DecompGen3Adapter.script_verbs(folder);
        all.iter().any(|v| v.name == name && v.available)
    };
    let without = |macros: &[&str]| {
        let mut folder = emerald();
        for name in macros {
            folder.edit(MACROS, &format!(".macro {name} "), ".macro other ");
        }
        folder
    };
    for (macros, step, want) in [
        (&["applymovement"][..], "move_actor", false),
        (&["waitmovement"], "move_actor", false),
        (&["goto_if_set"], "branch_if", true),
        (&["goto_if_eq"], "branch_if", true),
        (&["goto_if_set", "goto_if_eq"], "branch_if", false),
        (&["setflag"], "set_flag", false),
        (&["warp"], "warp", false),
    ] {
        assert_eq!(offered(&without(macros), step), want, "{macros:?}");
    }
    let mut folder = emerald();
    assert!(offered(&folder, "move_actor"));
    folder.put("asm/macros/movement.inc", "\tother_thing walk_down\n");
    assert!(!offered(&folder, "move_actor"), "it makes no movements");
    let script = only(walk("1", &[1]));
    assert_eq!(
        refused(&folder, NEW, &script).as_deref(),
        Some("SCRIPT_COMMAND_MISSING")
    );
}

#[test]
fn a_command_must_take_what_is_written_after_it() {
    let hello = say("Hi.");
    for (args, code) in [
        ("text:req, type=MSGBOX_DEFAULT", None),
        ("text:req, more:vararg", None),
        ("  text:req", Some("SCRIPT_COMMAND_DIFFERS")),
        ("text:req, a:req, b:req", Some("SCRIPT_COMMAND_DIFFERS")),
    ] {
        let mut folder = emerald();
        folder.edit(
            MACROS,
            "msgbox text:req, type=MSGBOX_DEFAULT",
            &format!("msgbox {args}"),
        );
        assert_eq!(refused(&folder, NEW, &hello).as_deref(), code, "{args}");
    }
    let wild = only(ScriptOp::StartWildEncounter {
        species_ref: "SPECIES_MOTHLING".into(),
        level: 7,
    });
    let mut folder = emerald();
    stage(&mut folder, NEW, &wild).expect("stage");
    let line = "\tsetwildbattle SPECIES_MOTHLING, 7\n";
    assert!(
        folder.text(SCRIPTS).contains(line),
        "the item can be left out"
    );

    let mut folder = emerald();
    let three = "warp map:req, warpX:req, warpY:req";
    folder.edit(MACROS, "warp map:req, a, b, c", three);
    stage(&mut folder, NEW, &only(warp(None, 5))).expect("stage");
    let line = "\twarp MAP_TIDAL_TOWER, 5, 1\n";
    assert!(folder.text(SCRIPTS).contains(line), "no door is asked for");
}

#[test]
fn a_step_out_of_range_is_refused_with_the_range() {
    let equals = |value| {
        only(ScriptOp::BranchIf {
            condition: BranchCondition::VarEquals {
                var: "vars:VAR_FEN_STATE".into(),
                value,
            },
            target: "main".into(),
        })
    };
    let folder = emerald();
    for (script, code) in [
        (equals(0), None),
        (equals(0xFFFF), None),
        (equals(0x1_0000), Some("CONSTRAINT_VIOLATION")),
        (equals(-1), Some("CONSTRAINT_VIOLATION")),
        (only(walk("1", &[1, 255])), None),
        (only(walk("1", &[1, 256])), Some("CONSTRAINT_VIOLATION")),
        (only(walk("1", &[1, 0])), Some("CONSTRAINT_VIOLATION")),
        (only(walk("1", &[])), Some("CONSTRAINT_VIOLATION")),
        (only(warp(None, 5)), None),
        (
            only(warp(Some(Direction::Up), 5)),
            Some("UNSUPPORTED_OPERAND"),
        ),
        (
            program(vec![ScriptOp::RawOp {
                opcode: 0,
                args: vec![],
            }]),
            Some("UNTERMINATED_SCRIPT_BLOCK"),
        ),
    ] {
        let found = refused(&folder, NEW, &script);
        assert_eq!(found.as_deref(), code, "{script:?}");
    }
    let mut folder = folder;
    let problems = stage(&mut folder, NEW, &only(warp(None, 6))).expect_err("outside");
    assert_eq!(problems[0].constraints["max"], "5");
    stage(&mut folder, NEW, &equals(3)).expect("stage");
    let line = "\tgoto_if_eq VAR_FEN_STATE, 3, Fen_New\n";
    assert!(folder.text(SCRIPTS).contains(line));
}

#[test]
fn someone_is_named_only_the_way_scripts_here_can() {
    let mut folder = emerald();
    let lines = "\t.set LOCALID_LAMP_POST, 2\n@ LOCALID_NOTE\n";
    folder.put(SCRIPTS, lines.to_string() + folder.text(SCRIPTS));
    for (actor, code) in [
        ("LOCALID_LAMP_POST", None),
        ("LOCALID_LAMP", Some("ACTOR_NOT_FOUND")),
        ("LOCALID_NOTE", Some("ACTOR_NOT_FOUND")),
        ("FLAG_FEN_DRAINED", Some("ACTOR_NOT_FOUND")),
        ("HollowFen_MapScripts", Some("ACTOR_NOT_FOUND")),
        ("0", Some("ACTOR_NOT_FOUND")),
        ("MAP_HOLLOW_FEN:2", Some("ACTOR_NOT_FOUND")),
        ("MAP_TIDAL_TOWER:0", Some("ACTOR_NOT_FOUND")),
    ] {
        let found = refused(&folder, NEW, &only(walk(actor, &[1])));
        assert_eq!(found.as_deref(), code, "{actor}");
    }
    for (header, want) in [
        ("", "OBJ_EVENT_ID_PLAYER"),
        ("#define OBJ_EVENT_ID_PLAYER 255\n", "OBJ_EVENT_ID_PLAYER"),
        ("#define LOCALID_PLAYER 255\n", "LOCALID_PLAYER"),
    ] {
        let mut folder = emerald();
        folder.put("include/constants/made_up_ids.h", header);
        stage(&mut folder, NEW, &only(walk("player", &[1]))).expect("stage");
        let line = format!("\tapplymovement {want}, ");
        assert!(folder.text(SCRIPTS).contains(&line), "{want}");
    }
}

#[test]
fn a_part_a_c_macro_stands_for_is_not_replaced() {
    let part = format!("{KEEPER}_Done");
    for (header, code) in [
        (
            format!("#define FEN_DONE {part}\n"),
            Some("SCRIPT_LABEL_IN_USE"),
        ),
        (format!("#ifdef {part}\n#endif\n"), None),
        (format!("#undef {part}\n"), None),
    ] {
        let mut folder = emerald();
        let text = format!("{KEEPER}::\n\tgoto {part}\n\n{part}::\n\tend\n");
        folder.put(SCRIPTS, text);
        folder.put("include/event_scripts.h", header.clone());
        let found = refused(&folder, KEEPER, &two_parts());
        assert_eq!(found.as_deref(), code, "{header}");
    }
}

#[test]
fn a_script_that_runs_on_is_named_only_where_it_matters() {
    let runs = "Far::\n\tlock\nFar_Too::\n\tend\n\n";
    let part = format!("{KEEPER}_Done");
    let mut folder = emerald();
    let text = format!("{runs}Above::\n\tlock\n{part}::\n\tend\n{KEEPER}::\n\tgoto {part}\n");
    folder.put(SCRIPTS, text);
    let problems = stage(&mut folder, KEEPER, &two_parts()).expect_err("refused");
    assert_eq!(problems[0].code, "SCRIPT_RUNS_ON");
    assert_eq!(problems[0].constraints["label"], "Above");

    // Its own first part runs on into it, but the map uses it as well.
    let mut folder = emerald();
    let text = format!("{KEEPER}::\n\tlock\n{part}::\n\tend\n");
    folder.put(SCRIPTS, text);
    folder.edit(HOLLOW, "\"0x0\"", &format!("\"{part}\""));
    assert_eq!(
        refused(&folder, KEEPER, &two_parts()).as_deref(),
        Some("SCRIPT_LABEL_IN_USE")
    );

    let end = program(vec![ScriptOp::End]);
    let mut folder = emerald();
    folder.put(SCRIPTS, format!("{runs}{KEEPER}::\n\tlock\n\tend\n"));
    assert_eq!(notes(stage(&mut folder, KEEPER, &end)), [""; 0], "far away");
    folder.put(
        SCRIPTS,
        format!("Above::\n\tlock\n{KEEPER}::\n\tlock\n\tend\n"),
    );
    assert_eq!(notes(stage(&mut folder, KEEPER, &end)), ["SCRIPT_RUNS_ON"]);
    assert_eq!(
        notes(stage(&mut folder, KEEPER, &end)),
        [""; 0],
        "no change"
    );

    // Poryscript ends each script by itself.
    let mut folder = with_poryscript();
    let text = format!("script Above {{\n    lock\n}}\n\nscript {KEEPER} {{\n    lock\n}}\n");
    folder.put(PORY, text);
    assert_eq!(notes(stage(&mut folder, KEEPER, &end)), [""; 0]);
}

#[test]
fn an_id_in_a_step_has_one_spelling() {
    let folder = emerald();
    assert_eq!(
        refused(&folder, NEW, &only(walk("MAP_HOLLOW_FEN:1", &[1]))),
        None
    );
    for odd in ["01", "+1"] {
        let script = only(walk(&format!("MAP_HOLLOW_FEN:{odd}"), &[1]));
        let problems = stage(&mut folder.clone(), NEW, &script).expect_err(odd);
        assert_eq!(problems[0].code, "ACTOR_NOT_FOUND");
        let fix = problems[0].suggested_fix.as_deref();
        assert_eq!(fix, Some("Write it as MAP_HOLLOW_FEN:1."));
    }
}
