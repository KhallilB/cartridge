//! Scripts kept in files only the game's main list leads to, and in C code.

use super::scripts::*;
use super::*;

const MAIN: &str = "data/event_scripts.s";
const MILL: &str = "data/custom/mill.inc";
const KEEPER: &str = "HollowFen_EventScript_Keeper";
const DONE: &str = "HollowFen_EventScript_Keeper_Done";

fn two_parts() -> ScriptProgram {
    let target = "Done".into();
    let mut two = program(vec![ScriptOp::Jump { target }]);
    two.blocks.push(ScriptBlock {
        label: "Done".into(),
        ops: vec![ScriptOp::End],
    });
    two
}

/// The keeper's script has a part of its own, and a file two includes down holds `text`.
fn folder(text: &str) -> Folder {
    let mut folder = emerald();
    let script = format!("{KEEPER}::\n\tgoto {DONE}\n\n{DONE}::\n\tend\n");
    folder.put(SCRIPTS, script);
    let main = folder.text(MAIN).to_string();
    folder.put(MAIN, format!("{main}\t.include \"data/custom/all.inc\"\n"));
    folder.put("data/custom/all.inc", format!("#include \"{MILL}\"\n"));
    folder.put(MILL, text);
    folder
}

fn answer(folder: &Folder, id: &str) -> Vec<String> {
    match stage(&mut folder.clone(), id, &two_parts()) {
        Ok(staged) => notes(Ok(staged)),
        Err(problems) => codes::<()>(Err(problems)),
    }
}

#[test]
fn a_part_an_included_file_uses_is_not_replaced() {
    assert_eq!(answer(&folder("Mill::\n\tend\n"), KEEPER), [""; 0]);
    let used = folder(&format!("Mill::\n\tgoto {DONE}\n"));
    assert_eq!(answer(&used, KEEPER), ["SCRIPT_LABEL_IN_USE"]);
    let mut in_macro = folder("Mill::\n\tend\n");
    let macros = in_macro.text("asm/macros/event.inc").to_string();
    let hidden = format!("{macros}\t.macro finish\n\tgoto {DONE}\n\t.endm\n");
    in_macro.put("asm/macros/event.inc", hidden);
    assert_eq!(answer(&in_macro, KEEPER), ["SCRIPT_LABEL_IN_USE"]);
}

#[test]
fn a_new_label_an_included_file_has_is_refused() {
    let new = "MAP_HOLLOW_FEN:Mill";
    assert_eq!(answer(&folder(""), new), [""; 0]);
    for text in [
        "Mill::\n\tend\n",
        "Mill_Done:\n\tend\n",
        "\t.set Mill, 4\n",
        "#define Mill_Done 4\n",
    ] {
        assert_eq!(
            answer(&folder(text), new),
            ["SCRIPT_LABEL_IN_USE"],
            "{text}"
        );
    }
}

#[test]
fn a_script_an_included_file_has_can_be_given_to_someone() {
    let mut folder = folder("Mill::\n\tend\n");
    let give = |label| update("map_events", "MAP_HOLLOW_FEN:0", [("script", text(label))]);
    folder.stage(&give("Mill")).expect("found");
    let found = codes(folder.stage(&give("Mull")));
    assert_eq!(found, ["SCRIPT_NOT_FOUND"]);
    assert!(ids(&folder, "map_scripts").contains(&"Mill".to_string()));
}

#[test]
fn no_script_changes_while_an_included_file_is_missing_or_cut_short() {
    for text in [None, Some("/* open\n")] {
        let mut folder = folder("");
        folder.files.remove(MILL);
        if let Some(text) = text {
            folder.put(MILL, text);
        }
        for id in [KEEPER, "MAP_HOLLOW_FEN:Fen_New"] {
            assert_eq!(answer(&folder, id), ["UNSUPPORTED_SOURCE_LAYOUT"]);
        }
        // What can be read still shows.
        assert!(ids(&folder, "map_scripts").contains(&KEEPER.to_string()));
        assert!(read(&folder, "map_scripts", KEEPER).contains_key("source"));
    }
}

#[test]
fn labels_in_any_c_file_or_other_script_list_count() {
    for path in ["src/fen.c", "include/fen.h", "src/data/fen.h"] {
        let uses = |label: &str| {
            let mut folder = folder("");
            folder.put(path, format!("extern const u8 {label}[];\n"));
            folder
        };
        assert_eq!(answer(&uses(DONE), KEEPER), ["SCRIPT_LABEL_IN_USE"]);
        assert_eq!(answer(&uses(KEEPER), KEEPER), [""; 0], "{path}");
        let new = "MAP_HOLLOW_FEN:Fen_New";
        assert_eq!(answer(&uses("Fen_New_Done"), new), ["SCRIPT_LABEL_IN_USE"]);
    }
    let mut other = folder("");
    other.put(
        "data/fen_battles.s",
        format!("Fen_New::\n\t.4byte {DONE}\n"),
    );
    assert_eq!(answer(&other, KEEPER), ["SCRIPT_LABEL_IN_USE"]);
    assert_eq!(
        answer(&other, "MAP_HOLLOW_FEN:Fen_New"),
        ["SCRIPT_LABEL_IN_USE"]
    );
}

#[test]
fn a_change_says_which_other_maps_run_the_script() {
    for owner in ["HollowFen", "MAP_HOLLOW_FEN"] {
        let mut folder = folder("");
        let borrow = format!("\"shared_scripts_map\": \"{owner}\",\n  \"layout\"");
        folder.edit(TOWER, "\"layout\"", &borrow);
        let staged = stage(&mut folder.clone(), KEEPER, &say("Hi.")).expect("stage");
        assert_eq!(staged.diagnostics.len(), 1);
        let said = &staged.diagnostics[0];
        assert_eq!(said.code, "SHARED_SCRIPT");
        assert_eq!(said.severity, DiagnosticSeverity::Warning);
        assert!(said.message.contains("MAP_TIDAL_TOWER"), "{}", said.message);
        // The map that borrows them has none of its own to change.
        assert_eq!(answer(&folder, "MAP_TIDAL_TOWER:New"), ["SHARED_SCRIPT"]);
    }
}
