//! Scripts another file runs on into, going by the order the game has its files in.

use super::scripts::*;
use super::*;

const KEEPER: &str = "HollowFen_EventScript_Keeper";
const NEW: &str = "MAP_HOLLOW_FEN:HollowFen_EventScript_New";
const MAIN: &str = "data/event_scripts.s";
const TOWER_SCRIPTS: &str = "data/maps/TidalTower/scripts.inc";
const FEN: &str = "\t.include \"data/maps/HollowFen/scripts.inc\"\n";
const TOWER_LINE: &str = "\t.include \"data/maps/TidalTower/scripts.inc\"\n";
const OPEN: &str = "Last::\n\tlock\n";
const ENDED: &str = "Last::\n\tlock\n\tend\n";

fn two_parts() -> ScriptProgram {
    let target = "Done".into();
    let mut two = program(vec![ScriptOp::Jump { target }]);
    two.blocks.push(ScriptBlock {
        label: "Done".into(),
        ops: vec![ScriptOp::End],
    });
    two
}

/// The tower's scripts, and a script on the fen whose part comes first in its file.
fn folder(tower: &str, main: Option<&str>) -> Folder {
    let mut folder = emerald();
    folder.put(TOWER_SCRIPTS, tower);
    let part = format!("{KEEPER}_Done::\n\tend\n");
    folder.put(SCRIPTS, format!("{part}{KEEPER}::\n\tgoto {KEEPER}_Done\n"));
    if let Some(main) = main {
        folder.put(MAIN, main);
    }
    folder
}

/// Checks a part, the script itself and a new script, each first in its file.
/// A part and a new script are refused, and the script itself only gets a warning.
fn check(folder: &Folder, above: Option<&str>, case: &str) {
    let refused = |found: WorkspaceResult<StagedFiles>, what: &str| {
        let found = found.err().unwrap_or_default();
        let said: Vec<_> = found.iter().map(|p| (&*p.code, &*p.message)).collect();
        match above {
            None => assert_eq!(said, [], "{what} {case}"),
            Some(above) => {
                assert_eq!(said.len(), 1, "{what} {case}");
                assert_eq!(said[0].0, "SCRIPT_RUNS_ON", "{what} {case} {said:?}");
                assert!(said[0].1.contains(above), "{what} {case} {said:?}");
            }
        }
    };
    refused(stage(&mut folder.clone(), KEEPER, &two_parts()), "part");
    let mut own = folder.clone();
    own.put(SCRIPTS, format!("{KEEPER}::\n\tlock\n\tend\n"));
    let staged = stage(&mut own, KEEPER, &program(vec![ScriptOp::End])).expect(case);
    let said: Vec<_> = staged.diagnostics.iter().map(|d| &*d.message).collect();
    assert_eq!(said.len(), usize::from(above.is_some()), "{case} {said:?}");
    assert!(said.iter().all(|m| m.contains(above.unwrap_or_default())));
    let mut empty = folder.clone();
    empty.put(SCRIPTS, "\n");
    refused(stage(&mut empty, NEW, &program(vec![ScriptOp::End])), "new");
}

#[test]
fn a_file_that_runs_on_into_the_next_one_is_noticed() {
    let gap = "\n\t.align 2 @ comment\n\t.section script_data, \"aw\"\n";
    let both = format!("{TOWER_LINE}{gap}{FEN}");
    let inside = "#ifdef DARK\nInside::\n\tend\n#endif\n";
    for (tower, main, above) in [
        (OPEN, both.clone(), Some("Last in data/maps/TidalTower/")),
        (ENDED, both.clone(), None),
        (OPEN, format!("{FEN}{TOWER_LINE}"), None),
        // The game's scripts never include the tower's.
        (OPEN, FEN.to_string(), None),
        (OPEN, both.replace("\t.include", "#include"), Some("Last")),
        (OPEN, format!("@ {TOWER_LINE}{FEN}"), None),
        (OPEN, format!("/*\n{TOWER_LINE}*/\n{FEN}"), None),
        // What comes between may stop it, or not.
        (OPEN, format!("{TOWER_LINE}Mid::\n\tend\n{FEN}"), None),
        (
            OPEN,
            format!("{TOWER_LINE}Mid::\n\tlock\n{FEN}"),
            Some("Mid"),
        ),
        (OPEN, format!("{TOWER_LINE}{inside}{FEN}"), Some("Last")),
        (ENDED, format!("{TOWER_LINE}{inside}{FEN}"), None),
        (OPEN, format!("{TOWER_LINE}\tend\n{FEN}"), None),
    ] {
        check(&folder(tower, Some(&main)), above, &main);
    }
}

#[test]
fn files_are_followed_through_the_ones_that_include_them() {
    let all = "data/scripts/all.inc";
    let small = "data/scripts/small.inc";
    let main = format!("\t.include \"{all}\"\n");
    let line = format!("\t.include \"{small}\"\n");
    for (between, above) in [
        ("\t.set LAMP, 1\n", Some("Last")),
        ("Small::\n\tend\n", None),
        ("Small::\n\tlock\n", Some("Small")),
    ] {
        let mut folder = folder(OPEN, Some(&main));
        folder.put(all, format!("{TOWER_LINE}{line}{FEN}"));
        folder.put(small, between);
        check(&folder, above, between);
    }
    // Including itself leads nowhere new.
    let mut round = folder(ENDED, Some(&main));
    round.put(all, format!("{main}{TOWER_LINE}{FEN}"));
    check(&round, None, "round");
}

#[test]
fn a_file_that_may_run_on_counts_when_the_order_is_unknown() {
    check(&folder(OPEN, None), Some("Last in"), "no main file");
    check(&folder(ENDED, None), None, "no main file, all ended");
    let main = folder(OPEN, Some(TOWER_LINE));
    check(&main, Some("may run on"), "the fen isn't listed");
    check(&folder(ENDED, Some(TOWER_LINE)), None, "all listed end");
    // Nobody can say how a file that isn't here ends.
    let gone = format!("\t.include \"data/scripts/gone.inc\"\n{FEN}");
    check(&folder(ENDED, Some(&gone)), Some("gone.inc"), "missing");
    let outside = format!("\t.include \"../gone.inc\"\n{FEN}");
    check(&folder(ENDED, Some(&outside)), Some("gone.inc"), "outside");
    let mut open = folder(ENDED, Some(&gone));
    open.put("data/scripts/gone.inc", "Gone::\n\tend\n");
    check(&open, None, "there");
}

#[test]
fn a_raw_part_at_the_end_of_a_poryscript_file_runs_on() {
    let pory = "data/maps/TidalTower/scripts.pory";
    for (text, above) in [
        ("raw `\nLast::\n\tlock\n`\n", Some("Last")),
        ("raw `\nLast::\n\tend\n`\n", None),
        ("raw `\nLast::\n\tlock\n`\nscript B {\n    lock\n}\n", None),
    ] {
        let mut folder = folder(OPEN, Some(&format!("{TOWER_LINE}{FEN}")));
        folder.put(pory, text);
        check(&folder, above, text);
    }
}
