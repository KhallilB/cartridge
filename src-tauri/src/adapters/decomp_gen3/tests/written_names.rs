//! What a script edit copies out of the folder's files, and what it must leave in them.

use super::scripts::*;
use super::*;

const KEEPER: &str = "HollowFen_EventScript_Keeper";

fn walk(actor: &str) -> ScriptProgram {
    let step = MovementStep {
        direction: Direction::Down,
        count: 1,
    };
    let actor = actor.into();
    let steps = vec![step];
    program(vec![ScriptOp::MoveActor { actor, steps }, ScriptOp::End])
}

/// A script that jumps to its own second part.
fn two_parts() -> ScriptProgram {
    let target = "Home".into();
    let mut two = program(vec![ScriptOp::Jump { target }]);
    two.blocks.push(ScriptBlock {
        label: "Home".into(),
        ops: vec![ScriptOp::End],
    });
    two
}

fn name_keeper(folder: &mut Folder, name: &str) {
    let named = format!("\"local_id\": \"{name}\",\n      \"graphics_id\"");
    folder.edit(HOLLOW, "\"graphics_id\"", &named);
}

#[test]
fn a_script_that_gives_a_name_a_value_is_not_replaced() {
    for line in [
        "LOCALID_LAMP = 2",
        "LOCALID_LAMP=2",
        "LOCALID_LAMP == 2",
        "lock; LOCALID_LAMP = 2",
    ] {
        let mut folder = emerald();
        let text =
            format!("{KEEPER}::\n\tlock\n\tend\n{line}\n\nOther::\n\tdelay LOCALID_LAMP\n\tend\n");
        folder.put(SCRIPTS, text.clone());
        let problems = stage(&mut folder, KEEPER, &say("Hi.")).expect_err(line);
        assert_eq!(problems[0].code, "UNSUPPORTED_SOURCE_LAYOUT", "{line}");
        assert!(problems[0].message.contains("LOCALID_LAMP"), "{problems:?}");
        assert_eq!(folder.text(SCRIPTS), text);
    }
}

#[test]
fn a_persons_name_is_written_only_where_the_folders_map_tool_makes_it() {
    let mut folder = emerald();
    name_keeper(&mut folder, "LOCALID_KEEPER");
    let mut older = folder.clone();
    stage(&mut folder, KEEPER, &walk("MAP_HOLLOW_FEN:0")).expect("newer");
    assert!(folder
        .text(SCRIPTS)
        .contains("\tapplymovement LOCALID_KEEPER, "));
    older.put(MAP_TOOL, "int main() {}\n");
    for (actor, want) in [("MAP_HOLLOW_FEN:0", "1"), ("LOCALID_KEEPER", "1")] {
        let mut folder = older.clone();
        stage(&mut folder, KEEPER, &walk(actor)).expect(actor);
        let line = format!("\tapplymovement {want}, ");
        assert!(folder.text(SCRIPTS).contains(&line), "{actor}");
    }
}

#[test]
fn a_persons_name_that_is_not_a_name_is_never_copied_into_a_script() {
    let mut folder = emerald();
    name_keeper(&mut folder, "1, Steps\\n\\tcallnative Anything");
    let script = walk("MAP_HOLLOW_FEN:0");
    stage(&mut folder, KEEPER, &script).expect("by number");
    let text = folder.text(SCRIPTS);
    assert!(text.contains("\tapplymovement 1, HollowFen"), "{text}");
    assert!(!text.contains("callnative"), "{text}");
}

#[test]
fn a_part_c_code_can_use_is_not_replaced() {
    let part = format!("{KEEPER}_Home");
    let start = |header: &str| {
        let mut folder = emerald();
        let text = format!("{KEEPER}::\n\tgoto {part}\n\n{part}::\n\tend\n");
        folder.put(SCRIPTS, text);
        folder.put("include/event_scripts.h", header);
        folder
    };
    let used = format!("extern const u8 {KEEPER}[];\nextern const u8 {part}[];\n");
    let mut folder = start(&used);
    assert_eq!(
        codes(stage(&mut folder, KEEPER, &two_parts())),
        ["SCRIPT_LABEL_IN_USE"]
    );
    for unused in [
        format!("extern const u8 {KEEPER}[];\nextern const u8 {part}Lamp[];\n"),
        format!("// {part}\n#if 0\nextern const u8 {part}[];\n#endif\n"),
    ] {
        stage(&mut start(&unused), KEEPER, &two_parts()).expect(&unused);
    }
}

#[test]
fn a_part_other_files_can_see_stays_that_way() {
    let part = format!("{KEEPER}_Home");
    let mut folder = emerald();
    folder.put(
        SCRIPTS,
        format!("{KEEPER}::\n\tgoto {part}\n\n{part}::\n\tlock\n\tend\n"),
    );
    stage(&mut folder, KEEPER, &two_parts()).expect("stage");
    let text = folder.text(SCRIPTS);
    assert!(text.contains(&format!("\n{part}::\n\tend\n")), "{text}");

    for (keeper, home) in [
        ("script", "script(local)"),
        ("script(local)", "script (global)"),
    ] {
        let mut folder = with_poryscript();
        let text =
            format!("{keeper} {KEEPER} {{\n    goto({part})\n}}\n\n{home} {part} {{\n    lock\n    end\n}}\n");
        folder.put(PORY, text);
        stage(&mut folder, KEEPER, &two_parts()).expect("stage");
        let text = folder.text(PORY);
        let home = home.replace(' ', "");
        for head in [format!("{keeper} {KEEPER} {{"), format!("{home} {part} {{")] {
            assert!(text.contains(&head), "{head}: {text}");
        }
    }
}

#[test]
fn a_song_or_person_some_builds_lack_is_pointed_out() {
    let mut folder = emerald();
    let songs = folder.text("include/constants/songs.h").to_string();
    let more = "#if 0\n#define SE_GONE 6\n#endif\n#ifdef EXTRA\n#define SE_MAYBE 7\n#endif\n";
    folder.put("include/constants/songs.h", songs + more);
    folder.put(
        "include/constants/people.h",
        "#ifdef EXTRA\n#define LOCALID_GUEST 40\n#endif\n",
    );
    let play = |number| {
        let opcode = 0x2F;
        let args = vec![number, 0];
        program(vec![ScriptOp::RawOp { opcode, args }, ScriptOp::End])
    };
    assert_eq!(
        codes(stage(&mut folder, KEEPER, &play(6))),
        ["UNSUPPORTED_RAW_OP"]
    );
    for (script, warned) in [
        (play(5), false),
        (play(7), true),
        (walk("LOCALID_GUEST"), true),
    ] {
        let staged = stage(&mut folder, KEEPER, &script).expect("stage");
        let mut found = staged.diagnostics.iter();
        let found = found.any(|d| d.code == "NAME_DEPENDS_ON_BUILD");
        assert_eq!(found, warned, "{script:?}");
    }
}
