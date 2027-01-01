use super::*;
use crate::adapters::decomp_gen3::DecompGen3Adapter;

pub(super) const SCRIPTS: &str = "data/maps/HollowFen/scripts.inc";
pub(super) const PORY: &str = "data/maps/HollowFen/scripts.pory";

pub(crate) fn program(ops: Vec<ScriptOp>) -> ScriptProgram {
    ScriptProgram {
        entry: "main".into(),
        blocks: vec![ScriptBlock {
            label: "main".into(),
            ops,
        }],
        metadata: BTreeMap::new(),
    }
}

pub(super) fn say(text: &str) -> ScriptProgram {
    program(vec![
        ScriptOp::LockPlayer,
        ScriptOp::Message { text: text.into() },
        ScriptOp::End,
    ])
}

pub(super) fn stage(
    folder: &mut Folder,
    id: &str,
    program: &ScriptProgram,
) -> WorkspaceResult<StagedFiles> {
    let staged =
        DecompGen3Adapter.stage_script(folder, "map_scripts", Some(&id.into()), program)?;
    folder.apply(&staged);
    Ok(staged)
}

/// The folder keeps HollowFen's scripts in Poryscript.
pub(super) fn with_poryscript() -> Folder {
    let mut folder = emerald();
    folder.put("tools/poryscript/README.md", "");
    folder.put(PORY, "// { a brace\nmapscripts HollowFen_MapScripts {}\n\nscript HollowFen_EventScript_Keeper {\n    lock\n    msgbox(\"} not the end\")\n    end\n}\n\nraw `\nHollowFen_Raw::\n\t.byte 1 @ {\n`\n");
    folder
}

#[test]
fn a_new_script_is_added_after_everything_else() {
    for newline in ["\n", "\r\n"] {
        let mut folder = emerald();
        let before = folder.text(SCRIPTS).replace('\n', newline);
        folder.put(SCRIPTS, before.clone());
        let mut script = program(vec![
            ScriptOp::LockPlayer,
            ScriptOp::FacePlayer,
            ScriptOp::BranchIf {
                condition: BranchCondition::FlagSet {
                    flag: "FLAG_FEN_DRAINED".into(),
                },
                target: "dry".into(),
            },
            ScriptOp::Message {
                text: "The fen is \"deep\".\nMind the edge!".into(),
            },
            ScriptOp::MoveActor {
                actor: "MAP_HOLLOW_FEN:1".into(),
                steps: vec![MovementStep {
                    direction: Direction::Down,
                    count: 2,
                }],
            },
            ScriptOp::RawOp {
                opcode: 0x00,
                args: vec![],
            },
            ScriptOp::ReleasePlayer,
            ScriptOp::End,
        ]);
        script.blocks.push(ScriptBlock {
            label: "dry".into(),
            ops: vec![
                ScriptOp::Warp {
                    map_ref: "maps:MAP_TIDAL_TOWER".into(),
                    x: 2,
                    y: 3,
                    direction: None,
                },
                ScriptOp::End,
            ],
        });
        let staged = stage(
            &mut folder,
            "MAP_HOLLOW_FEN:HollowFen_EventScript_Warden",
            &script,
        )
        .expect("stage");
        assert_eq!(staged.resolved_id, "HollowFen_EventScript_Warden");
        let added = "\nHollowFen_EventScript_Warden::\n\tlock\n\tfaceplayer\n\tgoto_if_set FLAG_FEN_DRAINED, HollowFen_EventScript_Warden_dry\n\tmsgbox HollowFen_EventScript_Warden_Text1, MSGBOX_DEFAULT\n\tapplymovement 2, HollowFen_EventScript_Warden_Movement2\n\twaitmovement 0\n\tnop\n\trelease\n\tend\n\nHollowFen_EventScript_Warden_dry:\n\twarp MAP_TIDAL_TOWER, 2, 3\n\twaitstate\n\tend\n\nHollowFen_EventScript_Warden_Text1:\n\t.string \"The fen is \u{201c}deep\u{201d}.\\n\"\n\t.string \"Mind the edge!$\"\n\nHollowFen_EventScript_Warden_Movement2:\n\twalk_down\n\twalk_down\n\tstep_end\n";
        assert_eq!(folder.text(SCRIPTS), before + &added.replace('\n', newline));
    }
}

#[test]
fn replacing_a_script_leaves_every_other_line_alone() {
    let mut folder = emerald();
    let around = |body: &str| {
        format!("Top::\n\t.byte 0\n\nHollowFen_EventScript_Keeper:: @ old\n{body}\n@ about the next one\nHollowFen_EventScript_KeeperToo::\n\tcustom_thing 1,   2 @ kept\n\tend")
    };
    folder.put(SCRIPTS, around("\tlock\n\tend\n"));
    stage(
        &mut folder,
        "HollowFen_EventScript_Keeper",
        &program(vec![ScriptOp::FacePlayer, ScriptOp::End]),
    )
    .expect("stage");
    let want = around("\tfaceplayer\n\tend\n").replace(" @ old", "");
    assert_eq!(folder.text(SCRIPTS), want);

    // The same script again changes nothing, and one with text can be replaced over and over.
    let again = stage(
        &mut folder,
        "HollowFen_EventScript_Keeper",
        &program(vec![ScriptOp::FacePlayer, ScriptOp::End]),
    )
    .expect("stage");
    assert!(again.patches.is_empty());
    stage(&mut folder, "HollowFen_EventScript_Keeper", &say("Hello.")).expect("stage");
    let once = folder.text(SCRIPTS).to_string();
    stage(&mut folder, "HollowFen_EventScript_Keeper", &say("Hello.")).expect("stage");
    assert_eq!(folder.text(SCRIPTS), once);
}

#[test]
fn a_label_someone_else_has_is_refused() {
    let mut folder = emerald();
    let before = folder.files.clone();
    for id in [
        "MAP_HOLLOW_FEN:TidalTower_MapScripts",
        "MAP_TIDAL_TOWER:HollowFen_EventScript_Keeper",
    ] {
        assert_eq!(
            codes(stage(&mut folder, id, &say("Hi."))),
            ["SCRIPT_LABEL_IN_USE"],
            "{id}"
        );
    }
    // Without an id, a label that exists isn't the caller's to replace.
    folder.edit(
        SCRIPTS,
        "HollowFen_EventScript_Keeper",
        "HollowFen_EventScript_main",
    );
    let mut script = say("Hi.");
    script
        .metadata
        .insert("map".into(), "MAP_HOLLOW_FEN".into());
    assert_eq!(
        codes(DecompGen3Adapter.stage_script(&folder, "map_scripts", None, &script)),
        ["SCRIPT_LABEL_IN_USE"]
    );
    folder.edit(
        SCRIPTS,
        "HollowFen_EventScript_main",
        "HollowFen_EventScript_Keeper",
    );
    assert_eq!(folder.files, before);
}

#[test]
fn dialogue_cannot_leave_its_quotes() {
    for hostile in [
        "a\\",
        "a\\\"\n\tend",
        "a$b",
        "{",
        "{NOPE}",
        "a\u{0}",
        "a\r\nb",
        "a\tb",
        "caf\u{e9}",
        "}",
        "`",
    ] {
        for mut folder in [emerald(), with_poryscript()] {
            let problems =
                stage(&mut folder, "MAP_HOLLOW_FEN:Fen_New", &say(hostile)).expect_err(hostile);
            assert_eq!(problems[0].code, "UNENCODABLE_TEXT_CHAR", "{hostile:?}");
            assert_eq!(
                problems[0].field_path.as_deref(),
                Some("/blocks/0/ops/1/text")
            );
        }
    }
    let mut folder = emerald();
    stage(
        &mut folder,
        "MAP_HOLLOW_FEN:Fen_New",
        &say("\"\n.end\n\" {PLAYER}\\p@"),
    )
    .expect_err("@ isn't in the charmap");
    stage(
        &mut folder,
        "MAP_HOLLOW_FEN:Fen_New",
        &say("\"\n\" {PLAYER}\\pend"),
    )
    .expect("safe text");
    let tail =
        "\t.string \"\u{201c}\\n\"\n\t.string \"\u{201d} {PLAYER}\\p\"\n\t.string \"end$\"\n";
    assert!(
        folder.text(SCRIPTS).ends_with(tail),
        "{}",
        folder.text(SCRIPTS)
    );
}

#[test]
fn every_mistake_in_a_script_is_reported_at_once() {
    let mut folder = emerald();
    let script = program(vec![
        ScriptOp::SetFlag {
            flag: "FLAG_FEN_DRAINDE".into(),
        },
        ScriptOp::ClearFlag {
            flag: "FLAG_FEN_DRAINED".into(),
        },
        ScriptOp::StartTrainerBattle {
            trainer_ref: "TRAINER_CLASS".into(),
        },
        ScriptOp::StartWildEncounter {
            species_ref: "SPECIES_MOTHLING".into(),
            level: 101,
        },
        ScriptOp::Warp {
            map_ref: "MAP_TIDAL_TOWER".into(),
            x: 6,
            y: 0,
            direction: None,
        },
        ScriptOp::RawOp {
            opcode: 0x05,
            args: vec![0, 0, 0, 8],
        },
        ScriptOp::RawOp {
            opcode: 0x29,
            args: vec![1, 0],
        },
        ScriptOp::RawOp {
            opcode: 0x1FF,
            args: vec![],
        },
        ScriptOp::MoveActor {
            actor: "3".into(),
            steps: vec![MovementStep {
                direction: Direction::Down,
                count: 1,
            }],
        },
        ScriptOp::MoveActor {
            actor: "1".into(),
            steps: vec![MovementStep {
                direction: Direction::Up,
                count: 1,
            }],
        },
        ScriptOp::MoveActor {
            actor: "1".into(),
            steps: vec![MovementStep {
                direction: Direction::Down,
                count: 9999,
            }],
        },
        ScriptOp::Verb {
            name: "explode".into(),
            args: vec![],
        },
    ]);
    let found = codes(stage(&mut folder, "MAP_HOLLOW_FEN:Fen_New", &script));
    let mut want = vec![
        "UNKNOWN_SCRIPT_VERB",
        "UNKNOWN_DECOMP_SYMBOL",
        "SCRIPT_COMMAND_MISSING",
        "UNKNOWN_DECOMP_SYMBOL",
        "CONSTRAINT_VIOLATION",
        "CONSTRAINT_VIOLATION",
        "UNSUPPORTED_RAW_OP",
        "UNSUPPORTED_RAW_OP",
        "UNSUPPORTED_RAW_OP",
        "ACTOR_NOT_FOUND",
        "SCRIPT_COMMAND_MISSING",
        "CONSTRAINT_VIOLATION",
        "UNTERMINATED_SCRIPT_BLOCK",
    ];
    let mut sorted = found.clone();
    sorted.sort();
    want.sort_unstable();
    assert_eq!(sorted, want);
}

#[test]
fn commands_follow_the_folders_own_macros() {
    let mut folder = emerald();
    folder.edit(
        "asm/macros/event.inc",
        "warp map:req, a, b, c",
        "warp map:req, warpId:req, x:req, y:req",
    );
    folder.edit("asm/macros/event.inc", "item=ITEM_NONE", "item:req");
    let script = program(vec![
        ScriptOp::StartWildEncounter {
            species_ref: "species:SPECIES_MOTHLING".into(),
            level: 7,
        },
        ScriptOp::Warp {
            map_ref: "MAP_TIDAL_TOWER".into(),
            x: 1,
            y: 2,
            direction: None,
        },
        ScriptOp::End,
    ]);
    stage(&mut folder, "MAP_HOLLOW_FEN:Fen_New", &script).expect("stage");
    assert!(folder
        .text(SCRIPTS)
        .contains("\tsetwildbattle SPECIES_MOTHLING, 7, ITEM_NONE\n"));
    assert!(folder
        .text(SCRIPTS)
        .contains("\twarp MAP_TIDAL_TOWER, 255, 1, 2\n"));
    folder.edit("asm/macros/event.inc", "warpId:req", "kind:req");
    assert_eq!(
        codes(stage(&mut folder, "MAP_HOLLOW_FEN:Fen_More", &script)),
        ["SCRIPT_COMMAND_DIFFERS"]
    );
}

#[test]
fn poryscript_is_written_when_the_map_uses_it_and_its_inc_never_is() {
    let mut folder = with_poryscript();
    let inc = folder.text(SCRIPTS).to_string();
    let before = folder.text(PORY).to_string();
    stage(
        &mut folder,
        "HollowFen_EventScript_Keeper",
        &say("Hello.\nWe meet."),
    )
    .expect("replace");
    let new = "script HollowFen_EventScript_Keeper {\n    lock\n    msgbox(HollowFen_EventScript_Keeper_Text1, MSGBOX_DEFAULT)\n    end\n}";
    let old = "script HollowFen_EventScript_Keeper {\n    lock\n    msgbox(\"} not the end\")\n    end\n}";
    let text =
        "\ntext HollowFen_EventScript_Keeper_Text1 {\n    \"Hello.\\n\"\n    \"We meet.\"\n}\n";
    assert_eq!(folder.text(PORY), before.replace(old, new) + text);
    assert_eq!(folder.text(SCRIPTS), inc);
    assert_eq!(
        codes(stage(&mut folder, "HollowFen_Raw", &say("Hi."))),
        ["UNSUPPORTED_SOURCE_LAYOUT"]
    );

    folder.files.remove("tools/poryscript/README.md");
    assert_eq!(
        codes(stage(
            &mut folder,
            "HollowFen_EventScript_Keeper",
            &say("Hi.")
        )),
        ["UNSUPPORTED_SOURCE_LAYOUT"]
    );
    folder.files.remove(PORY);
    folder.put(SCRIPTS, format!("# 1 \"{PORY}\"\n{inc}"));
    assert_eq!(
        codes(stage(
            &mut folder,
            "HollowFen_EventScript_Keeper",
            &say("Hi.")
        )),
        ["UNSUPPORTED_SOURCE_LAYOUT"]
    );
}

#[test]
fn a_script_file_that_cannot_be_followed_is_left_alone() {
    for text in [
        "HollowFen_EventScript_Keeper::\n\tend\n/* never closed\n",
        "HollowFen_EventScript_Keeper::\n#ifdef BIG\n\tlock\n#endif\n\tend\n",
        "HollowFen_EventScript_Keeper::\n\t.if BIG\n\tlock\n\t.endif\n\tend\n",
        "HollowFen_EventScript_Keeper::\n\tend\nHollowFen_EventScript_Keeper::\n\tend\n",
    ] {
        let mut folder = emerald();
        folder.put(SCRIPTS, text);
        // The text makes a new block at the end, so both edits are needed.
        let result = stage(&mut folder, "HollowFen_EventScript_Keeper", &say("Hi."));
        assert!(result.is_err(), "{text}");
        assert_eq!(folder.text(SCRIPTS), text);
    }
}

#[test]
fn a_part_other_scripts_use_is_not_replaced() {
    let jump = || {
        let mut two = program(vec![ScriptOp::Jump {
            target: "Home".into(),
        }]);
        two.blocks.push(ScriptBlock {
            label: "Home".into(),
            ops: vec![ScriptOp::End],
        });
        two
    };
    let id = "HollowFen_EventScript_Keeper";
    let part = "\nHollowFen_EventScript_Keeper_Home::\n\tend\n";
    for (path, from, use_it, code) in [
        (
            SCRIPTS,
            "\tlock\n",
            "\tgoto HollowFen_EventScript_Keeper_Home\n",
            None,
        ),
        (
            SCRIPTS,
            "\t.byte 0\n",
            "\tgoto HollowFen_EventScript_Keeper_Home\n",
            Some("SCRIPT_LABEL_IN_USE"),
        ),
        (
            HOLLOW,
            "\"0x0\"",
            "\"HollowFen_EventScript_Keeper_Home\"",
            Some("SCRIPT_LABEL_IN_USE"),
        ),
    ] {
        let mut folder = emerald();
        folder.edit(path, from, use_it);
        let text = folder.text(SCRIPTS).to_string() + part;
        folder.put(SCRIPTS, text);
        let found = codes(stage(&mut folder, id, &jump()));
        assert_eq!(found.first().map(String::as_str), code, "{path}: {use_it}");
    }
}

#[test]
fn padding_before_the_next_data_is_kept() {
    let mut folder = emerald();
    let shop = "\n\t.align 2\nHollowFen_Shop:\n\t.2byte ITEM_LAMP_OIL\n";
    let text = folder.text(SCRIPTS).to_string() + shop;
    folder.put(SCRIPTS, text);
    stage(&mut folder, "HollowFen_EventScript_Keeper", &say("Hi")).expect("stage");
    assert!(
        folder.text(SCRIPTS).contains(shop),
        "{}",
        folder.text(SCRIPTS)
    );
}

#[test]
fn a_script_is_listed_and_read_with_the_map_it_belongs_to() {
    let folder = fire_red();
    let keeper = "HollowFen_EventScript_Keeper";
    assert!(ids(&folder, "map_scripts").iter().any(|id| id == keeper));
    let map = &read(&folder, "map_scripts", keeper)["map_id"];
    assert_eq!(map, &FieldValue::EntityRef("MAP_HOLLOW_FEN".into()));
    every_field_is_in_its_schema(&folder, &["map_scripts"]);
}
