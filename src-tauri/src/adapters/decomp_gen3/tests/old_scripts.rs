//! Replacing a script that is already in a file.

use super::scripts::*;
use super::*;

const KEEPER: &str = "HollowFen_EventScript_Keeper";

fn message(text: &str) -> ScriptOp {
    ScriptOp::Message { text: text.into() }
}

fn walk(count: u16) -> ScriptOp {
    ScriptOp::MoveActor {
        actor: "player".into(),
        steps: vec![MovementStep {
            direction: Direction::Down,
            count,
        }],
    }
}

fn raw(opcode: u32, args: &[u8]) -> ScriptOp {
    ScriptOp::RawOp {
        opcode,
        args: args.to_vec(),
    }
}

/// Programs that jump, call, branch and loop between up to three blocks, with and without
/// text, movement and a raw first step.
fn shapes() -> Vec<ScriptProgram> {
    let jump = |target: &str| ScriptOp::Jump {
        target: target.into(),
    };
    let call = |target: &str| ScriptOp::Call {
        target: target.into(),
    };
    let branch = |target: &str| ScriptOp::BranchIf {
        condition: BranchCondition::FlagSet {
            flag: "FLAG_FEN_DRAINED".into(),
        },
        target: target.into(),
    };
    let mut all = Vec::new();
    for first in [
        None,
        Some(raw(0, &[])),
        Some(message("One.")),
        Some(walk(1)),
    ] {
        for links in [
            vec![],
            vec![("main", branch("A"))],
            vec![("main", call("A")), ("A", call("B"))],
            vec![("main", branch("A")), ("A", branch("B")), ("B", jump("A"))],
            vec![("main", branch("B")), ("A", jump("main")), ("B", jump("A"))],
            vec![("A", branch("A")), ("main", jump("A"))],
        ] {
            for last in [None, Some(message("Two.")), Some(walk(2))] {
                let ops_of = |label: &str| {
                    let lead = if label == "main" { &first } else { &last };
                    let own = links.iter().filter(|(from, _)| *from == label);
                    let mut ops: Vec<_> = lead.iter().cloned().collect();
                    ops.extend(own.map(|(_, op)| op.clone()));
                    ops.push(ScriptOp::End);
                    ops
                };
                let mut made = program(ops_of("main"));
                let others = ["A", "B"].iter().filter(|_| !links.is_empty());
                made.blocks.extend(others.map(|label| ScriptBlock {
                    label: (*label).into(),
                    ops: ops_of(label),
                }));
                all.push(made);
            }
        }
    }
    all
}

fn sources(folder: &Folder) -> BTreeMap<String, FieldValue> {
    let all = DecompGen3Adapter.list_entities(folder, "map_scripts");
    let ids = all.expect("list").into_iter().map(|e| e.id.0);
    let source = |id: &str| read(folder, "map_scripts", id)["source"].clone();
    ids.map(|id| (id.clone(), source(&id))).collect()
}

#[test]
fn a_written_script_can_be_staged_again_and_changed() {
    let shapes = shapes();
    let mut windows = emerald();
    let text = windows.text(SCRIPTS).replace('\n', "\r\n");
    windows.put(SCRIPTS, text);
    for (start, path) in [
        (emerald(), SCRIPTS),
        (windows, SCRIPTS),
        (with_poryscript(), PORY),
    ] {
        for (n, first) in shapes.iter().enumerate() {
            let mut folder = start.clone();
            for next in [first, &shapes[(n + 7) % shapes.len()], first] {
                stage(&mut folder, KEEPER, next).unwrap_or_else(|e| {
                    panic!("{e:?}\n{next:?}\n{}", folder.text(path));
                });
                let again = stage(&mut folder, KEEPER, next).expect("the same again");
                assert!(again.patches.is_empty(), "{next:?}\n{}", folder.text(path));
            }
            // What a fresh folder gets is in this one, whatever was there before.
            let mut fresh = start.clone();
            stage(&mut fresh, KEEPER, first).expect("fresh");
            let now = sources(&folder);
            for (id, source) in sources(&fresh) {
                assert_eq!(now.get(&id), Some(&source), "{id}");
            }
        }
    }
}

#[test]
fn a_part_used_by_a_part_others_use_is_not_replaced() {
    let mut folder = emerald();
    stage(&mut folder, KEEPER, &shapes()[9]).expect("main goes to A, and A to B");
    folder.edit(SCRIPTS, "\t.byte 0\n", &format!("\tgoto {KEEPER}_A\n"));
    let before = folder.text(SCRIPTS).to_string();
    let changed = stage(&mut folder, KEEPER, &shapes()[10]);
    assert_eq!(
        codes(changed),
        ["SCRIPT_LABEL_IN_USE", "SCRIPT_LABEL_IN_USE"]
    );
    assert_eq!(folder.text(SCRIPTS), before);
}

#[test]
fn only_a_block_of_commands_is_replaced_by_a_script() {
    for (block, why) in [
        ("::\n\tmap_script 1, Fen_OnLoad\n\t.byte 0\n", "map_script"),
        ("::\n\t.byte 0\n", ".byte 0"),
        ("::\n\t.2byte ITEM_LAMP_OIL\n\t.2byte 0\n", ".2byte"),
        ("::\n\t.string \"Hi$\"\n", "other than"),
        ("::\n\twalk_down\n\tstep_end\n", "other than"),
        ("::\n\tlock\n\tend\n\t.2byte 5\n", ".2byte 5"),
        ("::\n\tmake_shop 1\n", "make_shop"),
        ("::\n\tlock\n\t+ 5\n\tend\n", "+ 5"),
        (
            "::\n\tlock\n\tmap_script 1, Fen_OnLoad\n\tend\n",
            "map_script",
        ),
        ("::\n\tlock\n\t.string \"Hi$\"\n", "among other things"),
        ("::\n\nFen_Next::\n\tlock\n\tend\n", "nothing under it"),
        ("::\n\tlock\n\tend\nFen_Bar :\n\tend\n", "Fen_Bar"),
        ("::\n\tlock; Fen_Bar: end\n", "Fen_Bar"),
        (":: lock; Fen_Bar: end\n", "Fen_Bar"),
        ("::\n\tlock\n.Lagain:\n\tend\n", ".Lagain"),
    ] {
        let mut folder = emerald();
        folder.put(SCRIPTS, format!("Top::\n\tend\n\n{KEEPER}{block}"));
        let problems = stage(&mut folder, KEEPER, &say("Hi.")).expect_err(block);
        assert_eq!(problems[0].code, "UNSUPPORTED_SOURCE_LAYOUT", "{block}");
        assert!(format!("{problems:?}").contains(why), "{why}: {problems:?}");
    }
    let mut folder = emerald();
    folder.put(SCRIPTS, format!("{KEEPER}:: lock; faceplayer\n\tend\n"));
    stage(&mut folder, KEEPER, &say("Hi.")).expect("more than one command on a line");
    folder.put(
        SCRIPTS,
        format!("{KEEPER}::\n\tlock\n\tmade_elsewhere 1\n\tend\n"),
    );
    stage(&mut folder, KEEPER, &say("Hi.")).expect("a command from another file");
}

#[test]
fn only_a_poryscript_script_is_replaced_by_a_script() {
    let keeper = |head: &str, body: &str| format!("{head} {KEEPER} {{\n    {body}\n}}\n");
    for block in [
        keeper("mapscripts", "MAP_SCRIPT_ON_LOAD: Fen_OnLoad"),
        keeper("mart", "ITEM_LAMP_OIL"),
        keeper("text", "\"Hi\""),
        keeper("movement", "walk_down"),
        keeper("script", "lock\nFen_Inner:\n    end"),
        keeper("script", "lock\nFen_Inner(global):\n    end"),
        keeper("script", "poryswitch(GAME) { A { lock } _ { end } }"),
        format!("raw `\n{KEEPER}::\n\tlock\n\tend\n`\n"),
    ] {
        let mut folder = with_poryscript();
        folder.put(PORY, block.clone());
        assert_eq!(
            codes(stage(&mut folder, KEEPER, &say("Hi."))),
            ["UNSUPPORTED_SOURCE_LAYOUT"],
            "{block}"
        );
        assert_eq!(folder.text(PORY), block);
    }
    let mut folder = with_poryscript();
    let body = "switch (var(VAR_FEN_STATE)) {\n    case 1: lock\n    default: release\n    }";
    folder.put(PORY, keeper("script(local)", body));
    stage(&mut folder, KEEPER, &say("Hi.")).expect("a switch's cases aren't labels");
}

#[test]
fn a_poryscript_block_is_found_whatever_its_name_holds() {
    let mut folder = with_poryscript();
    let block = "script Fen_Description_script {\n    end\n}";
    folder.put(PORY, format!("{block}\n"));
    let shown = read(&folder, "map_scripts", "Fen_Description_script");
    assert_eq!(shown["source"], text(block));
}

#[test]
fn a_raw_step_passes_only_when_every_number_in_it_is_checked() {
    let mut folder = emerald();
    let allowed = program(vec![
        raw(0x00, &[]),
        raw(0x28, &[0x2C, 1]),
        raw(0x2F, &[5, 0]),
        raw(0x33, &[0x5E, 1, 0]),
        raw(0x51, &[0, 0]),
        raw(0x02, &[]),
    ]);
    stage(&mut folder, KEEPER, &allowed).expect("plain commands");
    let body =
        "\tnop\n\tdelay 300\n\tplayse SE_CHIRP\n\tplaybgm MUS_FEN, 0\n\twaitmovement 0\n\tend\n";
    assert!(
        folder.text(SCRIPTS).contains(body),
        "{}",
        folder.text(SCRIPTS)
    );
    for refused in [
        raw(0x2F, &[6, 0]),
        raw(0x2F, &[0x5E, 1]),
        raw(0x33, &[0x5E, 1, 9]),
        raw(0x51, &[3, 0]),
        raw(0x28, &[1]),
        raw(0x39, &[0, 0, 0, 1, 0, 1, 0]),
        raw(0x09, &[4]),
        raw(0xB7, &[]),
        raw(0x29, &[1, 0]),
        raw(0x05, &[0, 0, 0, 8]),
    ] {
        let script = program(vec![refused.clone(), ScriptOp::End]);
        assert_eq!(
            codes(stage(&mut folder, KEEPER, &script)),
            ["UNSUPPORTED_RAW_OP"],
            "{refused:?}"
        );
    }
}

#[test]
fn a_step_written_as_a_verb_is_refused_and_not_dropped() {
    let mut folder = emerald();
    let verb = ScriptOp::Verb {
        name: "lock_player".into(),
        args: vec![],
    };
    let script = program(vec![verb, ScriptOp::End]);
    assert_eq!(
        codes(stage(&mut folder, KEEPER, &script)),
        ["UNKNOWN_SCRIPT_VERB"]
    );
}

#[test]
fn a_step_this_folder_cannot_take_is_not_offered() {
    let offered = |folder: &Folder| -> Vec<String> {
        let all = DecompGen3Adapter.script_verbs(folder);
        assert!(!all.is_empty());
        let can = all.into_iter().filter(|v| v.available);
        can.map(|v| v.name).collect()
    };
    let mut folder = emerald();
    let all = offered(&folder).len();
    folder.edit(
        "asm/macros/event.inc",
        ".macro waitmovement",
        ".macro other",
    );
    folder.edit("asm/macros/event.inc", ".macro msgbox", ".macro box");
    let now = offered(&folder);
    assert_eq!(now.len(), all - 2);
    assert!(!now.iter().any(|v| v == "message" || v == "move_actor"));
    folder.files.remove("charmap.txt");
    assert!(offered(&folder).is_empty());
}

/// The folder has macros of its own that end a script, or look as if they do.
fn with_endings() -> Folder {
    let mut folder = emerald();
    let path = "asm/macros/event.inc";
    let more = "\t.macro finish\n\trelease\n\tend @ done\n\t.endm\n\t.macro finish_twice\n\tfinish\n\t.endm\n\t.macro finish_maybe x\n\t.if \\x\n\tlock\n\t.endif\n\tend\n\t.endm\n\t.macro finish_not\n\tend\n\tlock\n\t.endm\n\t.macro finish_last\n\tend\n\t.endm\n\t.byte 1\n";
    folder.put(path, folder.text(path).to_string() + more);
    folder
}

#[test]
fn a_part_the_script_above_runs_on_into_is_not_replaced() {
    let mut two = program(vec![ScriptOp::Jump {
        target: "Done".into(),
    }]);
    two.blocks.push(ScriptBlock {
        label: "Done".into(),
        ops: vec![ScriptOp::End],
    });
    for (above, runs_on) in [
        ("Above::\n\tlock\n", true),
        ("Above::\n\tend\n\tlock\n", true),
        ("Above::\n\tgoto_if_set FLAG_FEN_DRAINED, Top\n", true),
        ("Above::\n\t.if X\n\tend\n\t.endif\n", true),
        ("Above::\n", true),
        ("Above::\n\tlock\n\tend\n", false),
        ("Above::\n\tlock; goto Top\n", false),
        ("Above::\n\treturn\n\t.set DOOR, 1\n", false),
        ("Above::\n\twalk_down\n\tstep_end\n", false),
        ("Above::\n\t.string \"Hi$\"\n", false),
        ("Above::\n\t.2byte 1\n\t.2byte 0\n", false),
        ("Above::\n\tmap_script 1, Top\n\t.byte 0\n", false),
        ("Above::\n\tgotostd 1\n", false),
        ("Above::\n\tgotobeatenscript\n", false),
        ("Above::\n\tgotopostbattlescript\n", false),
        ("Above::\n\tlock\n\tfinish\n", false),
        ("Above::\n\tlock\n\tfinish_twice\n", false),
        ("Above::\n\tfinish_last\n", false),
        ("Above::\n\tend\n\tDOOR = 1\n", false),
        ("Above::\n\tfinish_maybe\n", true),
        ("Above::\n\tfinish_not\n", true),
        (
            "\t.macro finish_here\n\tend\n\t.endm\nAbove::\n\tfinish_here\n",
            false,
        ),
    ] {
        let mut folder = with_endings();
        let part = format!("Top::\n\tend\n\n{above}{KEEPER}_Done::\n\tend\n\n");
        folder.put(SCRIPTS, format!("{part}{KEEPER}::\n\tgoto {KEEPER}_Done\n"));
        let found = codes(stage(&mut folder, KEEPER, &two));
        assert_eq!(found == ["SCRIPT_RUNS_ON"], runs_on, "{above} {found:?}");
        assert_eq!(found.is_empty(), !runs_on, "{above} {found:?}");

        let mut folder = with_endings();
        folder.put(
            SCRIPTS,
            format!("Top::\n\tend\n\n{above}{KEEPER}::\n\tend\n"),
        );
        let staged = stage(&mut folder, KEEPER, &say("Hi.")).expect("the script itself");
        let mut found = staged.diagnostics.iter();
        let found = found.any(|d| {
            d.code == "SCRIPT_RUNS_ON"
                && d.severity == DiagnosticSeverity::Warning
                && d.message.contains("Above")
        });
        assert_eq!(found, runs_on, "{above}");
    }
    let mut folder = emerald();
    let own = format!("{KEEPER}_Done:\n\tlock\n{KEEPER}::\n\tgoto {KEEPER}_Done\n");
    folder.put(SCRIPTS, own);
    let staged = stage(&mut folder, KEEPER, &two).expect("its own part");
    assert_eq!(staged.diagnostics, []);
}

#[test]
fn a_raw_sound_whose_number_depends_on_the_build_is_refused() {
    let mut folder = emerald();
    let songs = "#define MUS_FEN 350\nenum {\n    SE_NONE,\n    SE_ONE,\n#ifdef EXTRA\n    SE_EXTRA,\n#endif\n    SE_CHIRP,\n    SE_DRIP,\n};\n";
    folder.put("include/constants/songs.h", songs);
    let play = |number| program(vec![raw(0x2F, &[number, 0]), raw(0x02, &[])]);
    stage(&mut folder, KEEPER, &play(1)).expect("before the condition");
    for unsure in [3, 4] {
        assert_eq!(
            codes(stage(&mut folder, KEEPER, &play(unsure))),
            ["UNSUPPORTED_RAW_OP"]
        );
    }
}

#[test]
fn a_raw_sound_after_a_macro_call_in_the_list_is_refused() {
    let songs = "#define MUS_FEN 350\n#define PAIR(name) name,\nenum {\n    SE_NONE,\n    PAIR(SE_ONE)\n    SE_CHIRP,\n    SE_DRIP,\n    SE_HUM = 9,\n};\n";
    let play = |number| program(vec![raw(0x2F, &[number, 0]), raw(0x02, &[])]);
    for (number, name) in [
        (0, Some("SE_NONE")),
        (1, None),
        (2, None),
        (3, None),
        (9, Some("SE_HUM")),
    ] {
        let mut folder = emerald();
        folder.put("include/constants/songs.h", songs);
        let found = codes(stage(&mut folder, KEEPER, &play(number)));
        match name {
            Some(name) => assert!(
                folder.text(SCRIPTS).contains(&format!("playse {name}\n")),
                "{number}"
            ),
            None => assert_eq!(found, ["UNSUPPORTED_RAW_OP"], "{number}"),
        }
    }
}
