//! Scripts that go past where their own lines, their `#if` or their file ends.

use super::scripts::*;
use super::*;

const KEEPER: &str = "HollowFen_EventScript_Keeper";
const NEW: &str = "MAP_HOLLOW_FEN:HollowFen_EventScript_New";
const TOWER_SCRIPTS: &str = "data/maps/TidalTower/scripts.inc";

fn quiet() -> ScriptProgram {
    program(vec![ScriptOp::LockPlayer, ScriptOp::End])
}

/// Who a change to the script `id` says runs on into it.
fn runs_on(folder: &Folder, id: &str) -> Option<String> {
    let staged = stage(&mut folder.clone(), id, &quiet()).expect("stage");
    let mut found = staged.diagnostics.into_iter();
    let found = found.find(|d| d.code == "SCRIPT_RUNS_ON")?;
    assert_eq!(found.severity, DiagnosticSeverity::Warning);
    Some(found.constraints["label"].clone())
}

#[test]
fn a_script_that_only_some_builds_end_runs_on() {
    for (above, from) in [
        (
            "Above::\n\tlock\n#ifdef DARK\n\tend\n#endif\n",
            Some("Above"),
        ),
        (
            "Above::\n\tlock\n#if DARK\n\tend\n#else\n\tlock\n#endif\n",
            Some("Above"),
        ),
        (
            "Above::\n\tlock\n#ifdef DARK\n\tlock\n#endif\n\tend\n",
            None,
        ),
        ("#ifdef DARK\nAbove::\n\tlock\n\tend\n#endif\n", None),
        // Without DARK there is nothing between the two.
        (
            "Above::\n\tlock\n#ifdef DARK\nInside::\n\tend\n#endif\n",
            Some("Above"),
        ),
        ("Above::\n\t.byte 1\n\tlock\n", Some("Above")),
        ("Above::\n\t.2byte ITEM_LAMP_OIL\n\t.2byte 0\n\tend\n", None),
        ("Above::\n\tstop_maybe\n", Some("Above")),
    ] {
        let mut folder = emerald();
        let macros = "asm/macros/event.inc";
        let own = "\t.macro stop_maybe\n#ifdef DARK\n\tend\n#endif\n\t.endm\n";
        folder.put(macros, folder.text(macros).to_string() + own);
        folder.put(SCRIPTS, format!("{above}{KEEPER}::\n\tend\n"));
        assert_eq!(runs_on(&folder, KEEPER).as_deref(), from, "{above}");
    }
}

#[test]
fn a_raw_part_of_a_poryscript_file_can_run_on() {
    let keeper = format!("script {KEEPER} {{\n    end\n}}\n");
    for (above, from) in [
        ("raw `\nAbove::\n\tlock @ end\n`\n", Some("Above")),
        ("raw `\nAbove::\n\tlock\n\tend\n`\n", None),
        ("script Above {\n    lock\n}\n", None),
    ] {
        let mut folder = with_poryscript();
        folder.put(PORY, format!("{above}{keeper}"));
        assert_eq!(runs_on(&folder, KEEPER).as_deref(), from, "{above}");
        folder.put(PORY, format!("{keeper}{above}"));
        let added = codes(stage(&mut folder, NEW, &quiet()));
        assert_eq!(added == ["SCRIPT_RUNS_ON"], from.is_some(), "{above}");
    }
}

#[test]
fn nothing_is_added_after_a_script_that_runs_off_the_end_of_its_file() {
    for (last, refused) in [
        ("Last::\n\tlock\n", true),
        (
            "Last::\n\tlock\n#ifdef DARK\nInside::\n\tend\n#endif\n",
            true,
        ),
        ("Last::\n\tlock\n\tend\n", false),
    ] {
        let mut folder = emerald();
        let before = folder.text(SCRIPTS).to_string() + last;
        folder.put(SCRIPTS, before.clone());
        let found = codes(stage(&mut folder, NEW, &quiet()));
        assert_eq!(found == ["SCRIPT_RUNS_ON"], refused, "{last} {found:?}");
        assert_eq!(folder.text(SCRIPTS) == before, refused, "{last}");
    }
    let mut folder = emerald();
    folder.put(SCRIPTS, format!("{KEEPER}::\n\tlock\n"));
    stage(&mut folder, KEEPER, &say("Hi.")).expect("it gets an ending of its own");
}

#[test]
fn a_script_the_file_before_runs_on_into_is_pointed_out() {
    let main = "data/event_scripts.s";
    let include = |map: &str| format!("\t.include \"data/maps/{map}/scripts.inc\"\n");
    let mut folder = emerald();
    let first = "TidalTower_EventScript_First";
    folder.put(
        TOWER_SCRIPTS,
        format!("{first}::\n\tend\n\nSecond::\n\tend\n"),
    );
    folder.put(SCRIPTS, "Last::\n\tlock\n");
    let gap = "\n\t.align 2 @ comment\n";
    folder.put(main, include("HollowFen") + gap + &include("TidalTower"));
    assert_eq!(runs_on(&folder, first).as_deref(), Some("Last"));
    assert_eq!(runs_on(&folder, "Second"), None);
    let mut other_way = folder.clone();
    other_way.put(main, include("TidalTower") + &include("HollowFen"));
    assert_eq!(runs_on(&other_way, first), None);
    folder.put(SCRIPTS, "Last::\n\tlock\n\tend\n");
    assert_eq!(runs_on(&folder, first), None);
}

#[test]
fn a_part_used_through_another_name_is_not_replaced() {
    let own = format!("{KEEPER}::\n\tmsgbox {KEEPER}_Text1, MSGBOX_DEFAULT\n\tend\n\n{KEEPER}_Text1:\n\t.string \"Hi$\"\n");
    let mut folder = emerald();
    folder.put(SCRIPTS, own.clone());
    stage(&mut folder.clone(), KEEPER, &say("Mind!")).expect("its own text");
    let other = format!("#define HELLO {KEEPER}_Text1\nOther::\n\tmsgbox HELLO, 4\n\tend\n");
    for path in [SCRIPTS, TOWER_SCRIPTS] {
        let mut folder = folder.clone();
        let before = folder.text(path).to_string();
        folder.put(path, format!("{before}\n{other}"));
        let found = codes(stage(&mut folder, KEEPER, &say("Mind!")));
        assert_eq!(found, ["SCRIPT_LABEL_IN_USE"], "{path}");
    }
}

#[test]
fn a_label_in_a_poryscript_file_that_never_closes_is_not_used_again() {
    let mut folder = with_poryscript();
    let other = "script A {\n    if (x) {\n}\nscript HollowFen_EventScript_New {\n    end\n}\n";
    folder.put("data/maps/TidalTower/scripts.pory", other);
    let found = codes(stage(&mut folder, NEW, &quiet()));
    assert_eq!(found, ["UNSUPPORTED_SOURCE_LAYOUT"]);
    let found = codes(stage(&mut folder, KEEPER, &quiet()));
    assert_eq!(found, ["UNSUPPORTED_SOURCE_LAYOUT"], "one already there");
}

#[test]
fn a_persons_name_is_taken_only_when_its_number_is_known() {
    let walk = |actor: &str| {
        let steps = vec![MovementStep {
            direction: Direction::Down,
            count: 1,
        }];
        let actor = actor.into();
        program(vec![ScriptOp::MoveActor { actor, steps }, ScriptOp::End])
    };
    for (line, known) in [
        (".set LOCALID_POST, 2\n", true),
        ("#define LOCALID_POST 2\n", true),
        ("#define POST 2\n.set LOCALID_POST, POST\n", true),
        (".set LOCALID_POST, 1 + 1\n", true),
        (".set LOCALID_POST, 1 + OTHER\n", false),
        (".set LOCALID_POST, 1\n.set LOCALID_POST, 2\n", false),
    ] {
        let mut folder = emerald();
        folder.put(SCRIPTS, format!("{line}{}", folder.text(SCRIPTS)));
        let id = EntityId(NEW.into());
        let moved = DecompGen3Adapter
            .step_records(&folder, "map_scripts", Some(&id), &walk("LOCALID_POST"))
            .expect("records");
        assert_eq!(moved.len(), usize::from(known), "{line}");
        let found = codes(stage(&mut folder, NEW, &walk("LOCALID_POST")));
        let refused: &[&str] = if known { &[] } else { &["ACTOR_NOT_FOUND"] };
        assert_eq!(found, refused, "{line}");
    }
}
