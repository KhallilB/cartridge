//! One row for each way a project can use a door, a person or a name. None may be accepted silently.

use super::event_macros::FULL;
use super::*;

pub(super) const MAIN: &str = "data/event_scripts.s";
const SCRIPTS: &str = "data/maps/HollowFen/scripts.inc";
pub(super) const MACROS: &str = "asm/macros/event.inc";
const EXTRA: &str = "data/extra.s";
pub(super) const UNSURE: &str = "SCRIPT_USE_NOT_CHECKED";
pub(super) const JOINED: &str = "NAME_MAY_BE_JOINED";

/// What is added to files, by path. `HERE` stands for the script the fen's keeper runs.
pub(super) type Added<'a> = &'a [(&'a str, &'a str)];
pub(super) const HERE: &str = "here";

/// Nothing uses the tower's last door, and both people on the fen have names.
pub(super) fn folder(added: Added<'_>) -> Folder {
    let mut folder = emerald();
    let to_last = "\"dest_warp_id\": \"1\"";
    folder.edit(HOLLOW, to_last, "\"dest_warp_id\": \"0\"");
    for (who, name) in [("MOTH_KEEPER", "KEEPER"), ("LAMP_GIRL", "GIRL")] {
        let look = format!("\"graphics_id\": \"OBJ_EVENT_GFX_{who}\"");
        let named = format!("\"local_id\": \"LOCALID_{name}\", {look}");
        folder.edit(HOLLOW, &look, &named);
    }
    for (path, text) in added {
        if *path == HERE {
            folder.edit(SCRIPTS, "\tlock\n", text);
            continue;
        }
        let old = folder.files.get(*path).cloned().unwrap_or_default();
        folder.put(path, String::from_utf8(old).expect("text") + text);
    }
    folder
}

fn answer(added: Added<'_>, change: &AuthoringMutation) -> Vec<String> {
    told(&mut folder(added), change)
}

fn told(folder: &mut Folder, change: &AuthoringMutation) -> Vec<String> {
    match folder.stage(change) {
        Ok(staged) => notes(Ok(staged)),
        Err(problems) => codes::<()>(Err(problems)),
    }
}

/// Runs every row before failing, so one run shows each form that is missed.
pub(super) fn check(change: &AuthoringMutation, rows: &[(&str, Added<'_>, &[&str])]) {
    let wrong = rows.iter().filter_map(|(what, added, want)| {
        let got = answer(added, change);
        (got != *want).then(|| format!("{what}: {got:?}, not {want:?}"))
    });
    let wrong: Vec<_> = wrong.collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

pub(super) fn rename(to: &str) -> AuthoringMutation {
    let change = [("local_id", text(to))];
    update("map_events", "MAP_HOLLOW_FEN:1", change)
}

#[test]
fn every_way_to_lead_to_a_door_counts() {
    let used: &[&str] = &["DOOR_STILL_USED"];
    let unsure: &[&str] = &[UNSURE];
    let tower = "include/fen.h";
    let include = "\t.include \"data/more/a.inc\"\n";
    let own = "\t.macro travel where:req, which:req\n\t.byte 0x39\n\tmap \\where\n\t.byte \\which\n\t.endm\n\t.macro warpfade how:req, where:req, which:req\n\t.byte \\how\n\twarp \\where, \\which\n\t.endm\n";
    check(
        &delete("map_warps", "MAP_TIDAL_TOWER:1"),
        &[
            ("nothing", &[], &[]),
            ("another map", &[(HERE, "\twarp MAP_HOLLOW_FEN, 1\n")], &[]),
            ("another door", &[(HERE, "\twarp MAP_TIDAL_TOWER, 0\n")], &[]),
            ("a place", &[(HERE, "\twarp MAP_TIDAL_TOWER, 3, 3\n")], &[]),
            ("a map's other name in a header", &[(tower, "#define TOWER MAP_TIDAL_TOWER\n"), (HERE, "\twarp TOWER, 1\n")], used),
            ("in brackets", &[(tower, "#define TOWER (MAP_TIDAL_TOWER)\n"), (HERE, "\twarp TOWER, 1\n")], used),
            ("through two names", &[(tower, "#define TALL MAP_TIDAL_TOWER\n"), ("include/constants/deep/b.h", "#define TOWER TALL\n"), (HERE, "\twarp TOWER, 1\n")], used),
            (".set in another script", &[("data/scripts/a.inc", "\t.set TOWER, MAP_TIDAL_TOWER\n"), (HERE, "\twarp TOWER, 1\n")], used),
            ("another name for another map", &[(tower, "#define TOWER MAP_HOLLOW_FEN\n"), (HERE, "\twarp TOWER, 1\n")], &[]),
            ("a name nobody defines", &[(HERE, "\twarp SOMEWHERE, 1\n")], unsure),
            ("a plain number", &[(HERE, "\twarp 1, 1\n")], used),
            ("a plain number for another map", &[(HERE, "\twarp 0, 1\n")], &[]),
            ("a group and a number", &[(HERE, "\twarp MAP_GROUP(TIDAL_TOWER), MAP_NUM(TIDAL_TOWER), 1\n")], used),
            ("a group and a number of another name", &[(tower, "#define TOWER MAP_TIDAL_TOWER\n"), (HERE, "\twarp MAP_GROUP(TOWER), MAP_NUM(TOWER), 1, 3, 3\n")], used),
            ("three arguments, not known", &[(HERE, "\twarpfade 1, MAP_TIDAL_TOWER, 1\n")], used),
            ("three arguments, written out", &[(MACROS, own), (HERE, "\twarpfade 1, MAP_TIDAL_TOWER, 1\n")], used),
            ("three arguments, another door", &[(MACROS, own), (HERE, "\twarpfade 1, MAP_TIDAL_TOWER, 0\n")], &[]),
            ("the door before the map", &[(HERE, "\twarpto 1, MAP_TIDAL_TOWER\n")], unsure),
            ("a macro with the door later", &[(MACROS, "\t.macro warpslow where:req, how:req, which:req\n\t.byte 0x39, \\how\n\tmap \\where\n\t.byte \\which\n\t.endm\n"), (HERE, "\twarpslow MAP_TIDAL_TOWER, 0, 1\n")], unsure),
            ("a macro that writes bytes", &[(MACROS, own), (HERE, "\ttravel MAP_TIDAL_TOWER, 1\n")], unsure),
            ("a command nobody defines", &[(HERE, "\ttravel MAP_TIDAL_TOWER, 1\n")], unsure),
            ("plain data", &[(HERE, "\t.byte MAP_GROUP(TIDAL_TOWER), MAP_NUM(TIDAL_TOWER), 1\n")], unsure),
            ("a whole command in a header", &[(tower, "#define CLIMB warp MAP_TIDAL_TOWER, 1\n"), (HERE, "\tCLIMB\n")], used),
            ("a command with brackets in a header", &[(tower, "#define CLIMB(to) warp MAP_TIDAL_TOWER, to\n"), (HERE, "\tCLIMB(1)\n")], used),
            ("lines joined", &[(HERE, "\twarp MAP_TIDAL_TOWER, \\\n\t\t1\n")], used),
            ("lines joined, Windows endings", &[(HERE, "\twarp MAP_TIDAL_TOWER, \\\r\n\t\t1\r\n")], used),
            ("upper case", &[(HERE, "\tWARP MAP_TIDAL_TOWER, 1\n")], used),
            ("after a second label", &[(HERE, "A: B: warp MAP_TIDAL_TOWER, 1\n")], used),
            ("in asm", &[("asm/x.s", "\twarp MAP_TIDAL_TOWER, 1\n")], used),
            ("deeper in asm", &[("asm/a/b/x.inc", "\twarp MAP_TIDAL_TOWER, 1\n")], used),
            ("in another built file", &[(EXTRA, "\twarp MAP_TIDAL_TOWER, 1\n")], used),
            ("in a file another built file includes", &[(EXTRA, include), ("data/more/a.inc", "\twarp MAP_TIDAL_TOWER, 1\n")], used),
            ("everything passed on", &[(MACROS, "\t.macro climb all:vararg\n\twarp \\all\n\t.endm\n"), (HERE, "\tclimb MAP_TIDAL_TOWER, 1\n")], used),
            ("a map, then the rest passed on", &[(MACROS, "\t.macro climb to, rest:vararg\n\twarp \\to, \\rest\n\t.endm\n"), (HERE, "\tclimb MAP_TIDAL_TOWER, 1\n")], used),
            ("everything passed on, warp in the name", &[(MACROS, "\t.macro warpslow all:vararg\n\twarp \\all\n\t.endm\n"), (HERE, "\twarpslow MAP_TIDAL_TOWER, 1\n")], used),
            ("everything passed on for another door", &[(MACROS, "\t.macro climb all:vararg\n\twarp \\all\n\t.endm\n"), (HERE, "\tclimb MAP_TIDAL_TOWER, 0\n")], &[]),
            ("warp in the name, then a second macro", &[(MACROS, "\t.macro climb\n\twarp MAP_TIDAL_TOWER, 1\n\t.endm\n\t.macro warp_home\n\tclimb\n\t.endm\n"), (HERE, "\twarp_home\n")], used),
            ("warp in the name, then bytes", &[(MACROS, "\t.macro climb to\n\t.byte 0x39, MAP_TIDAL_TOWER >> 8, MAP_TIDAL_TOWER & 0xFF, \\to\n\t.endm\n\t.macro warp_home to\n\tclimb \\to\n\t.endm\n"), (HERE, "\twarp_home 1\n")], unsure),
            ("a whole command passed on", &[(MACROS, "\t.macro all what:vararg\n\t\\what\n\t.endm\n"), (HERE, "\tall warp MAP_TIDAL_TOWER, 1\n")], used),
            ("a whole command passed on in C", &[(tower, "#define ALL(...) __VA_ARGS__\n"), (HERE, "\tALL(warp MAP_TIDAL_TOWER, 1)\n")], used),
            ("a whole command passed on under a name in C", &[(tower, "#define ALL(what...) what\n"), (HERE, "\tALL(warp MAP_TIDAL_TOWER, 1)\n")], used),
            ("in quotes", &[(HERE, "\twarp \"MAP_TIDAL_TOWER\", \"1\"\n")], used),
            ("a whole command in quotes", &[(MACROS, "\t.macro run what\n\t\\what\n\t.endm\n"), (HERE, "\trun \"warp MAP_TIDAL_TOWER, 1\"\n")], used),
            ("a macro a macro makes", &[(MACROS, "\t.macro make name\n\t.macro \\name\n\twarp MAP_TIDAL_TOWER, 1\n\t.endm\n\t.endm\n\tmake climb\n"), (HERE, "\tclimb\n")], used),
            ("a macro a macro makes with what it is given", &[(MACROS, "\t.macro make name, to, d\n\t.macro \\name\n\twarp \\to, \\d\n\t.endm\n\t.endm\n\tmake climb, MAP_TIDAL_TOWER, 1\n"), (HERE, "\tclimb\n")], used),
            ("a macro made two macros down", &[(MACROS, "\t.macro make_make name\n\t.macro make_\\name\n\t.macro \\name\n\twarp MAP_TIDAL_TOWER, 1\n\t.endm\n\t.endm\n\t.endm\n\tmake_make climb\n\tmake_climb\n"), (HERE, "\tclimb\n")], used),
            ("the command's name joined", &[(MACROS, "\t.macro do how, to, d\n\twarp\\how \\to, \\d\n\t.endm\n"), (HERE, "\tdo silent, MAP_TIDAL_TOWER, 1\n")], used),
            ("the map joined", &[(MACROS, "\t.macro to where, d\n\twarp MAP_\\where, \\d\n\t.endm\n"), (HERE, "\tto TIDAL_TOWER, 1\n")], used),
            ("the map joined twice in C", &[(tower, "#define CAT(a, b) a##b\n#define MAP_OF(where) CAT(MAP_, where)\n"), (HERE, "\twarp MAP_OF(TIDAL_TOWER), 1\n")], used),
            ("a name for a map joined in C", &[(tower, "#define CAT(a, b) a##b\n#define TOP TALL\n#define TALL CAT(MAP_TIDAL, _TOWER)\n"), (HERE, "\twarp TOP, 1\n")], used),
            ("a door and a map from one macro in C", &[(tower, "#define TOP MAP_TIDAL_TOWER, 1\n"), (HERE, "\twarp TOP\n")], used),
            ("each map of a list", &[(HERE, "\t.irp m, MAP_HOLLOW_FEN, MAP_TIDAL_TOWER\n\twarp \\m, 1\n\t.endr\n")], used),
            ("each door of a list", &[(HERE, "\t.irp d, 0, 1\n\twarp MAP_TIDAL_TOWER, \\d\n\t.endr\n")], used),
            ("each door of a list, all others", &[(HERE, "\t.irp d, 0, 0\n\twarp MAP_TIDAL_TOWER, \\d\n\t.endr\n")], &[]),
            ("each letter of a list", &[(HERE, "\t.irpc d, 01\n\twarp MAP_TIDAL_TOWER, \\d\n\t.endr\n")], used),
            ("a list in a macro", &[(MACROS, "\t.macro all to, doors:vararg\n\t.irp d, \\doors\n\twarp \\to, \\d\n\t.endr\n\t.endm\n"), (HERE, "\tall MAP_TIDAL_TOWER, 0, 1\n")], used),
            ("the door as a sum with spaces", &[(HERE, "\twarp MAP_TIDAL_TOWER, 0 + 1\n")], used),
            ("spaces for commas", &[(HERE, "\twarp MAP_TIDAL_TOWER 1\n")], used),
            ("spaces and commas", &[(HERE, "\twarp MAP_TIDAL_TOWER 1, 3 3\n")], used),
            ("a default", &[(MACROS, "\t.macro climb to=MAP_TIDAL_TOWER, d=1\n\twarp \\to, \\d\n\t.endm\n"), (HERE, "\tclimb\n")], used),
            ("names with the other mark", &[(MACROS, "\t.macro climb to, d\n\twarp &to&, &d\n\t.endm\n"), (HERE, "\tclimb MAP_TIDAL_TOWER, 1\n")], used),
            ("names joined with the other mark", &[(MACROS, "\t.macro climb a, b, d\n\twarp &a&\\b, \\d\n\t.endm\n"), (HERE, "\tclimb MAP_TIDAL_, TOWER, 1\n")], used),
            ("a list with the other mark", &[(HERE, "\t.irp d, 0, 1\n\twarp MAP_TIDAL_TOWER, &d\n\t.endr\n")], used),
            ("a command in angle brackets", &[(MACROS, "\t.altmacro\n\t.macro all what\n\twhat\n\t.endm\n"), (HERE, "\tall <warp MAP_TIDAL_TOWER, 1>\n")], used),
            ("a sum worked out first", &[(MACROS, "\t.altmacro\n\t.macro climb to, d\n\twarp \\to, \\d\n\t.endm\n"), (HERE, "\tclimb MAP_TIDAL_TOWER, %0+1\n")], used),
            (".equiv", &[("data/scripts/a.inc", "\t.equiv TOWER, MAP_TIDAL_TOWER\n"), (HERE, "\twarp TOWER, 1\n")], used),
            (".eqv", &[("data/scripts/a.inc", "\t.eqv TOWER, MAP_TIDAL_TOWER\n"), (HERE, "\twarp TOWER, 1\n")], used),
            ("two equals signs", &[("data/scripts/a.inc", "\tTOWER == MAP_TIDAL_TOWER\n"), (HERE, "\twarp TOWER, 1\n")], used),
            (".SET", &[("data/scripts/a.inc", "\t.SET TOWER, MAP_TIDAL_TOWER\n"), (HERE, "\twarp TOWER, 1\n")], used),
            (".INCLUDE", &[(EXTRA, "\t.INCLUDE \"data/far.inc\"\n"), ("data/far.inc", "\twarp MAP_TIDAL_TOWER, 1\n")], used),
            (".Irp", &[(HERE, "\t.Irp to, MAP_TIDAL_TOWER\n\twarp \\to, 1\n\t.Endr\n")], used),
            (".Macro inside a macro", &[(MACROS, "\t.Macro make name\n\t.Macro \\name to\n\twarp \\to, 1\n\t.Endm\n\t.Endm\n\tmake climb\n"), (HERE, "\tclimb MAP_TIDAL_TOWER\n")], used),
            (".ALTMACRO", &[(MACROS, "\t.ALTMACRO\n\t.macro climb to, d\n\twarp to, d\n\t.endm\n"), (HERE, "\tclimb MAP_TIDAL_TOWER, 1\n")], used),
            (".IF in a macro", &[(MACROS, "\t.macro climb to, n\n\t.IF \\n\n\tclimb \\to, \\n-1\n\t.ELSE\n\twarp \\to, 1\n\t.ENDIF\n\t.endm\n"), (HERE, "\tclimb MAP_TIDAL_TOWER, 3\n")], used),
            ("a list with nothing in it", &[(HERE, "\t.irp n,\n\twarp MAP_TIDAL_TOWER, 1\n\t.endr\n")], used),
            ("a mark that means and", &[(MACROS, "\t.macro climb to, d\n\twarp \\to, \\d & 7\n\t.endm\n"), (HERE, "\tclimb MAP_TIDAL_TOWER, 1\n")], used),
            ("a macro that counts its uses", &[(MACROS, "\t.macro spot who, rest:vararg\n\t.byte (.Lspot_\\@_2 - .Lspot_\\@_1) / 2\n.Lspot_\\@_1:\n\t.2byte \\rest\n.Lspot_\\@_2:\n\t.endm\n"), (EXTRA, "\tspot sLamp, 3, 4\n")], &[]),
            ("a warp after a count", &[(MACROS, "\t.macro climb to, d\n.Lclimb_\\@: warp \\to, \\d\n\t.endm\n"), (HERE, "\tclimb MAP_TIDAL_TOWER, 1\n")], used),
            ("names without a backslash", &[(MACROS, "\t.altmacro\n\t.macro climb to, d\n\twarp to, d\n\t.endm\n"), (HERE, "\tclimb MAP_TIDAL_TOWER, 1\n")], used),
            ("a macro that calls itself and never stops", &[(MACROS, "\t.macro climb to\n\tclimb \\to\n\t.endm\n"), (HERE, "\tclimb MAP_TIDAL_TOWER\n")], unsure),
            ("a macro that counts down to a door", &[(MACROS, "\t.macro climb to, n\n\t.if \\n\n\tclimb \\to, \\n-1\n\t.else\n\twarp \\to, 1\n\t.endif\n\t.endm\n"), (HERE, "\tclimb MAP_TIDAL_TOWER, 3\n")], used),
            ("a map in a variable", &[(HERE, "\tsetvar VAR_0x8004, MAP_TIDAL_TOWER\n\tspecial Go\n")], unsure),
            ("a table of places", &[(HERE, "\tend\nPlaces::\n\t.2byte MAP_TIDAL_TOWER, 1\n")], unsure),
            ("after a label with $ in it", &[(HERE, "a$b:\twarp MAP_TIDAL_TOWER, 1\n")], used),
            ("in a .S file", &[("data/more.S", "\twarp MAP_TIDAL_TOWER, 1\n")], used),
            ("in what the map tool made", &[(EXTRA, "\t.include \"data/maps/HollowFen/events.inc\"\n\t.include \"data/maps/groups.inc\"\n"), ("data/maps/HollowFen/events.inc", "\twarp_def 1, 1, 0, 1, MAP_TIDAL_TOWER\n")], &[]),
        ],
    );
}

#[test]
fn every_way_to_use_someone_by_number_counts() {
    let used: &[&str] = &["PERSON_USED_BY_NUMBER"];
    let unsure: &[&str] = &[UNSURE];
    let own = "\t.macro shove who:req\n\t.byte 0x99\n\t.2byte \\who\n\t.endm\n\t.macro shove_two\n\t.byte 0x99\n\t.2byte 2\n\t.endm\n\t.macro wait_for time:req\n\t.byte 0x28\n\t.2byte \\time\n\t.endm\n";
    let far = "data/scripts/far.inc";
    let away = "Far::\n\tremoveobject 2\n\tend\n";
    let all = |last: &str| format!("Own_End::\n\tlock\n{last}");
    let falls = |last: &str| all(last) + "\nNext_One::\n\tremoveobject 2\n\tend\n";
    let common = "data/scripts/common.inc";
    let reach = "\tcall Own_End\n\tend\n";
    let near = "\t.include \"data/scripts/common.inc\"\n";
    let after = "\t.include \"data/scripts/common.inc\"\n\t.include \"data/scripts/far.inc\"\n";
    check(
        &delete("map_events", "MAP_HOLLOW_FEN:1"),
        &[
            ("nothing", &[], &[]),
            ("everyday commands", &[(HERE, "\tdelay 2\n\tsetvar VAR_FEN_STATE, 2\n\tmsgbox Hello, 2\n\tgoto_if_eq VAR_FEN_STATE, 2, Hello\n\tgiveitem ITEM_LAMP_OIL, 2\n\twarp MAP_TIDAL_TOWER, 2, 2\n")], &[]),
            ("everyday data", &[(HERE, "\tend\nMart::\n\t.2byte ITEM_LAMP_OIL\n\t.2byte ITEM_NONE\nSteps::\n\twalk_down\n\tstep_end\nTable::\n\tmap_script_2 VAR_FEN_STATE, 2, Hello\n\t.2byte 0\n")], &[]),
            ("a map's other name in a header", &[("include/fen.h", "#define THE_FEN MAP_HOLLOW_FEN\n"), (common, "A::\n\tremoveobject 2, THE_FEN\n")], used),
            ("the map as a number", &[(common, "A::\n\tremoveobject 2, 0\n")], used),
            ("a map nobody defines", &[(common, "A::\n\tremoveobject 2, MAP_SOMEWHERE\n")], unsure),
            ("steps are not a map", &[(common, "A::\n\tapplymovement 2, A_Steps\nA_Steps:\n\tstep_end\n")], &[]),
            ("a number's name in a header", &[("include/fen.h", "#define THE_GIRL 2\n"), (HERE, "\tremoveobject THE_GIRL\n")], used),
            ("a sum in a header", &[("include/fen.h", "#define THE_GIRL (1 + 1)\n"), (HERE, "\tremoveobject THE_GIRL\n")], used),
            ("another number's name in a header", &[("include/fen.h", "#define THE_KEEPER 1\n"), (HERE, "\tremoveobject THE_KEEPER\n")], &[]),
            ("a number set in another script", &[(common, "\t.set THE_GIRL, 2\n"), (HERE, "\tremoveobject THE_GIRL\n")], used),
            ("the same name, set here", &[(common, "\t.set THE_ONE, 2\n"), (HERE, "\t.set THE_ONE, 1\n\tremoveobject THE_ONE\n")], &[]),
            ("a macro that writes bytes", &[(MACROS, own), (HERE, "\tshove 2\n")], unsure),
            ("a macro with someone second", &[(MACROS, "\t.macro nudge_object way:req, who:req\n\t.byte 0x99, \\way\n\t.2byte \\who\n\t.endm\n"), (HERE, "\tnudge_object 1, 2\n")], unsure),
            ("a macro that writes bytes for someone else", &[(MACROS, own), (HERE, "\tshove 1\n")], &[]),
            ("a macro that writes someone's bytes", &[(MACROS, own), (HERE, "\tshove_two\n")], unsure),
            ("a command nobody defines", &[(HERE, "\tshove 2\n")], unsure),
            ("a command nobody defines, on this map", &[(common, "A::\n\tshove 2, MAP_HOLLOW_FEN\n")], unsure),
            ("plain data", &[(HERE, "\t.byte 0x55\n\t.2byte 2\n")], unsure),
            ("a whole command in a header", &[("include/fen.h", "#define BYE removeobject 2\n"), (HERE, "\tBYE\n")], used),
            ("lines joined", &[(HERE, "\tremoveobject \\\n\t\t2\n")], used),
            ("upper case", &[(HERE, "\tREMOVEOBJECT 2\n")], used),
            ("a whole command passed on twice", &[(MACROS, "\t.macro all what:vararg\n\t\\what\n\t.endm\n\t.macro drop who\n\tremoveobject \\who\n\t.endm\n"), (HERE, "\tall all drop \"2\"\n")], used),
            ("a whole command passed on for someone else", &[(MACROS, "\t.macro all what:vararg\n\t\\what\n\t.endm\n"), (HERE, "\tall removeobject 9\n")], &[]),
            ("a command named in a script and not used", &[(HERE, "#define DROP(who) removeobject who\n\tnop\n")], &[]),
            ("a sum with spaces", &[(HERE, "\tremoveobject 1 + 1\n")], used),
            ("a sum with spaces, then a map", &[(common, "A::\n\tremoveobject 1 + 1, MAP_HOLLOW_FEN\n")], used),
            ("a name and one more", &[("include/constants/a.h", "#define FIRST_GUARD 1\n"), (HERE, "\tremoveobject FIRST_GUARD + 1\n")], used),
            ("a name set here and one more", &[(HERE, "\t.set FIRST_GUARD, 1\n\tremoveobject FIRST_GUARD + 1\n")], used),
            ("a sum for someone else", &[(HERE, "\tremoveobject 1 + 2\n")], &[]),
            ("a macro that adds one", &[(MACROS, "\t.macro drop n:req\n\tremoveobject \\n + 1\n\t.endm\n"), (HERE, "\tdrop 1\n")], used),
            ("a macro that adds one and writes bytes", &[(MACROS, "\t.macro drop n:req\n\t.byte 0x55\n\t.2byte \\n + 1\n\t.endm\n"), (HERE, "\tdrop 1\n")], unsure),
            ("everything passed on", &[(MACROS, "\t.macro walk rest:vararg\n\tapplymovement \\rest\n\t.endm\n"), (HERE, "\twalk 2, Steps\n")], used),
            ("a whole command passed on", &[(MACROS, "\t.macro all what:vararg\n\t\\what\n\t.endm\n"), (HERE, "\tall removeobject 2\n")], used),
            ("a whole command passed on in C", &[("include/fen.h", "#define ALL(...) __VA_ARGS__\n"), (HERE, "\tALL(removeobject 2)\n")], used),
            ("in quotes", &[(HERE, "\tremoveobject \"2\"\n")], used),
            ("in quotes in a script that is called", &[(common, "Far::\n\tremoveobject \"2\"\n\tend\n"), (HERE, "\tcall Far\n")], used),
            ("a macro a macro makes", &[(MACROS, "\t.macro make name\n\t.macro \\name\n\tremoveobject 2\n\t.endm\n\t.endm\n\tmake drop\n"), (HERE, "\tdrop\n")], used),
            ("a macro made in the script", &[(MACROS, "\t.macro make name, who\n\t.macro \\name\n\tremoveobject \\who\n\t.endm\n\t.endm\n"), (HERE, "\tmake drop, 2\n\tdrop\n")], used),
            ("the command's name joined", &[(MACROS, "\t.macro do what, who\n\t\\what\\()object \\who\n\t.endm\n"), (HERE, "\tdo remove, 2\n")], used),
            ("the command's name joined in C", &[("include/fen.h", "#define DO(what, who) what##object who\n"), (HERE, "\tDO(remove, 2)\n")], used),
            ("a number from a macro in C", &[("include/fen.h", "#define NTH(n) n\n"), (HERE, "\tremoveobject NTH(2)\n")], used),
            ("a number from a macro in C for someone else", &[("include/fen.h", "#define NTH(n) n\n"), (HERE, "\tremoveobject NTH(1)\n")], &[]),
            ("each of a list", &[(HERE, "\t.irp who, 1, 2\n\tremoveobject \\who\n\t.endr\n")], used),
            ("each of a list, none of them", &[(HERE, "\t.irp who, 1, 3\n\tremoveobject \\who\n\t.endr\n")], &[]),
            ("each of what a macro is given", &[(MACROS, "\t.macro all who:vararg\n\t.irp w, \\who\n\tremoveobject \\w\n\t.endr\n\t.endm\n"), (HERE, "\tall 1, 2\n")], used),
            ("each of a list in a script that is called", &[(common, "Far::\n\t.irp who, 1, 2\n\tremoveobject \\who\n\t.endr\n\tend\n"), (HERE, "\tcall Far\n")], used),
            ("in what is repeated", &[(HERE, "\t.rept 2\n\tremoveobject 2\n\t.endr\n")], used),
            ("after a label with $ in it", &[(HERE, "a$b:\tremoveobject 2\n")], used),
            ("the map from a macro in C", &[("include/fen.h", "#define MAP_OF(x) MAP_##x\n"), (common, "A::\n\tremoveobject 2, MAP_OF(HOLLOW_FEN)\n")], used),
            ("warp in the name, but it removes someone", &[(MACROS, "\t.macro warp_away who, to\n\tremoveobject \\who\n\twarp \\to, 0\n\t.endm\n"), (HERE, "\twarp_away 2, MAP_TIDAL_TOWER\n")], used),
            ("a macro that calls itself and never stops", &[(MACROS, "\t.macro drop who\n\tdrop \\who\n\t.endm\n"), (HERE, "\tdrop 2\n")], unsure),
            ("a script reached by a macro that calls itself", &[(MACROS, "\t.macro away n\n\t.if \\n\n\taway \\n-1\n\t.else\n\tgoto Far\n\t.endif\n\t.endm\n"), (far, away), (HERE, "\taway 3\n")], &["PERSON_USED_BY_NUMBER", UNSURE]),
            ("called by a name joined in C", &[(far, away), ("include/fen.h", "#define NEXT(n) F##n\n"), (HERE, "\tcall NEXT(ar)\n")], used),
            ("in a .S file", &[("data/more.S", "\tremoveobject 2, MAP_HOLLOW_FEN\n")], used),
            ("in asm", &[("asm/x.s", "\tremoveobject 2, MAP_HOLLOW_FEN\n")], used),
            ("in a file another built file includes", &[(EXTRA, "\t.include \"data/more/a.inc\"\n"), ("data/more/a.inc", "\tremoveobject 2, MAP_HOLLOW_FEN\n")], used),
            ("called", &[(far, away), (HERE, "\tcall Far\n")], used),
            ("called in asm", &[("asm/x.s", away), (HERE, "\tcall Far\n")], used),
            ("called by another name", &[(far, away), ("include/fen.h", "#define NEXT Far\n"), (HERE, "\tcall NEXT\n")], used),
            ("called by a macro", &[(far, away), (MACROS, "\t.macro finish\n\tgoto Far\n\t.endm\n"), (HERE, "\tfinish\n")], used),
            ("called by a name a macro joins", &[(far, away), (MACROS, "\t.macro finish who:req\n\tgoto F\\who\\()r\n\t.endm\n"), (HERE, "\tfinish a\n")], used),
            ("not called", &[(far, away)], &[]),
            ("called after ;", &[(far, "A::\n\tlock; Far:: removeobject 2\n\tend\n"), (HERE, "\tcall Far\n")], used),
            ("a second label on one line", &[(far, "A::\n\tend\nB:: Far:: removeobject 2\n\tend\n"), (HERE, "\tcall Far\n")], used),
            ("ends", &[(MAIN, near), (common, &falls("\tend\n")), (HERE, reach)], &[]),
            ("runs on", &[(MAIN, near), (common, &falls("")), (HERE, reach)], used),
            ("ends in #if", &[(MAIN, near), (common, &falls("#if X\n\tend\n#endif\n")), (HERE, reach)], used),
            ("ends in .if", &[(MAIN, near), (common, &falls("\t.if X\n\tend\n\t.endif\n")), (HERE, reach)], used),
            (".set last", &[(MAIN, near), (common, &falls("\t.set X, 1\n")), (HERE, reach)], used),
            ("ends, then .set", &[(MAIN, near), (common, &falls("\tend\n\t.set X, 1\n")), (HERE, reach)], &[]),
            ("an unknown last command", &[(MAIN, near), (common, &falls("\tfinish\n")), (HERE, reach)], used),
            ("a last macro that ends", &[(MACROS, "\t.macro finish\n\trelease\n\tend\n\t.endm\n"), (MAIN, near), (common, &falls("\tfinish\n")), (HERE, reach)], &[]),
            ("a last macro that may end", &[(MACROS, "\t.macro finish\n\t.if X\n\tend\n\t.endif\n\t.endm\n"), (MAIN, near), (common, &falls("\tfinish\n")), (HERE, reach)], used),
            ("a last macro that some builds end", &[(MACROS, "\t.macro finish\n#if X\n\tend\n#endif\n\t.endm\n"), (MAIN, near), (common, &falls("\tfinish\n")), (HERE, reach)], used),
            ("runs on into the next file", &[(MAIN, after), (common, &all("")), (far, away), (HERE, reach)], used),
            ("the map's last script runs on", &[(MAIN, "\t.include \"data/scripts/far.inc\"\n"), ("data/maps/TidalTower/scripts.inc", "Tower_Last::\n\tlock\n"), (far, away), (HERE, "\tcall Tower_Last\n\tend\n")], used),
        ],
    );
}

#[test]
fn a_maps_own_last_script_can_run_on_into_the_next_file() {
    let mut folder = folder(&[(SCRIPTS, "Fen_Last::\n\tlock\n")]);
    let next = "Tower_First::\n\tremoveobject 2\n\tend\n";
    folder.put("data/maps/TidalTower/scripts.inc", next);
    let last = delete("map_events", "MAP_HOLLOW_FEN:1");
    assert_eq!(notes(folder.stage(&last)), ["PERSON_USED_BY_NUMBER"]);
}

#[test]
fn an_earlier_person_stays_while_a_later_one_may_be_meant() {
    let first = delete("map_events", "MAP_HOLLOW_FEN:0");
    let moved = "IDS_MOVED";
    check(
        &first,
        &[
            ("nothing", &[], &[moved]),
            (
                "by number",
                &[(HERE, "\tremoveobject 2\n")],
                &["PERSON_IN_USE"],
            ),
            (
                "in a way nobody knows",
                &[(HERE, "\tshove 2\n")],
                &[UNSURE, moved],
            ),
        ],
    );
}

#[test]
fn asking_who_was_talked_to_by_number_counts() {
    let moved: &[&str] = &["IDS_MOVED"];
    let unsure: &[&str] = &[UNSURE, "IDS_MOVED"];
    let common = "data/scripts/common.inc";
    check(
        &delete("map_events", "MAP_HOLLOW_FEN:0"),
        &[
            ("someone's number", &[(HERE, "\tgoto_if_eq VAR_LAST_TALKED, 2, Fen_Two\n")], unsure),
            ("the number first", &[(HERE, "\tcompare 2, VAR_LAST_TALKED\n")], unsure),
            ("nobody's number", &[(HERE, "\tgoto_if_eq VAR_LAST_TALKED, 9, Fen_Two\n")], moved),
            ("someone's name", &[(HERE, "\tgoto_if_eq VAR_LAST_TALKED, LOCALID_GIRL, Fen_Two\n")], moved),
            ("a number's name", &[("include/fen.h", "#define SHE 2\n"), (HERE, "\tgoto_if_ne VAR_LAST_TALKED, SHE, Fen_Two\n")], unsure),
            ("a name nobody defines", &[(HERE, "\tcompare VAR_LAST_TALKED, SHE\n")], unsure),
            ("another variable", &[(HERE, "\tcompare VAR_LAST_TALKED, VAR_FEN_STATE\n")], unsure),
            ("on another line", &[(HERE, "\tcompare VAR_LAST_TALKED, 2\n\tgoto_if_eq Fen_Two\n")], unsure),
            ("one of several", &[(HERE, "\tswitch VAR_LAST_TALKED\n\tcase 9, Fen_Two\n\tcase 2, Fen_Two\n")], unsure),
            ("one of several, nobody's", &[(HERE, "\tswitch VAR_LAST_TALKED\n\tcase 9, Fen_Two\n")], moved),
            ("one of several of something else", &[(HERE, "\tcompare VAR_LAST_TALKED, 9\n\tswitch VAR_FEN_STATE\n\tcase 2, Fen_Two\n")], moved),
            ("a copy", &[(HERE, "\tcopyvar VAR_TEMP_1, VAR_LAST_TALKED\n\tgoto_if_eq VAR_TEMP_1, 2, Fen_Two\n")], unsure),
            ("a copy of a copy", &[(HERE, "\tcompare VAR_TEMP_2, 2\n\tcopyvar VAR_TEMP_2, VAR_TEMP_1\n\tcopyvar VAR_TEMP_1, VAR_LAST_TALKED\n")], unsure),
            ("a copy nobody asks about", &[(HERE, "\tcopyvar VAR_TEMP_1, VAR_LAST_TALKED\n")], moved),
            ("set to someone", &[(HERE, "\tsetvar VAR_LAST_TALKED, 2\n\tremoveobject VAR_LAST_TALKED\n")], unsure),
            ("by the variable's number", &[("include/constants/vars.h", "#define VAR_LAST_TALKED 0x800F\n"), (HERE, "\tcompare 0x800F, 2\n")], unsure),
            ("by another name", &[("include/fen.h", "#define WHOM VAR_LAST_TALKED\n"), (HERE, "\tcompare WHOM, 2\n")], unsure),
            ("by a name joined from parts", &[(MACROS, "\t.macro if_two who, to\n\tgoto_if_eq VAR_LAST\\who, 2, \\to\n\t.endm\n"), ("include/fen.h", "#define THEM _TALKED\n"), (HERE, "\tif_two THEM, Fen_Two\n")], unsure),
            ("in a macro", &[(MACROS, "\t.macro if_her to\n\tgoto_if_eq VAR_LAST_TALKED, 2, \\to\n\t.endm\n"), (HERE, "\tif_her Fen_Two\n")], unsure),
            ("in a script that is called", &[(common, "Far::\n\tcompare VAR_LAST_TALKED, 2\n\tend\n"), (HERE, "\tcall Far\n")], unsure),
            ("in a script nothing here runs", &[(common, "Far::\n\tcompare VAR_LAST_TALKED, 2\n\tend\n")], moved),
        ],
    );
}

#[test]
fn asking_who_was_talked_to_in_poryscript_counts() {
    let pory = "data/scripts/fen.pory";
    for (line, told) in [
        ("if (var(VAR_LAST_TALKED) == 2) { lock }", true),
        (
            "if (flag(FLAG_FEN_DRAINED) && var(VAR_LAST_TALKED) != 2) { lock }",
            true,
        ),
        ("while (var(VAR_LAST_TALKED) < 2) { lock }", true),
        ("if (var(VAR_LAST_TALKED) == 9) { lock }", false),
        ("if (var(VAR_LAST_TALKED) == LOCALID_GIRL) { lock }", false),
        (
            "switch (var(VAR_LAST_TALKED)) { case 9: lock case 2: lock }",
            true,
        ),
        ("switch (var(VAR_LAST_TALKED)) { case 9: lock }", false),
        ("switch (var(VAR_FEN_STATE)) { case 2: lock }", false),
    ] {
        let text = format!("script Far {{\n    {line}\n    end\n}}\n");
        let added: Added<'_> = &[(pory, &text), (HERE, "\tcall Far\n")];
        let got = answer(added, &delete("map_events", "MAP_HOLLOW_FEN:0"));
        let want: &[&str] = if told {
            &[UNSURE, "IDS_MOVED"]
        } else {
            &["IDS_MOVED"]
        };
        assert_eq!(got, want, "{line}");
    }
}

#[test]
fn a_warning_names_the_line_nobody_could_write_out() {
    let forever = "\t.macro climb to\n\tclimb \\to\n\t.endm\n";
    let added: Added<'_> = &[(MACROS, forever), (HERE, "\tclimb MAP_TIDAL_TOWER\n")];
    let staged = folder(added).stage(&delete("map_warps", "MAP_TIDAL_TOWER:1"));
    let staged = staged.expect("stage");
    let note = staged.diagnostics.iter().find(|d| d.code == UNSURE);
    let message = &note.expect("a note").message;
    assert!(
        message.contains("climb") && message.contains(SCRIPTS),
        "{message}"
    );
}

#[test]
fn a_map_that_runs_scripts_nobody_has_cannot_lose_someone() {
    let mut folder = folder(&[]);
    let borrow = "\"shared_scripts_map\": \"Nowhere\",\n  \"layout\"";
    folder.edit(HOLLOW, "\"layout\"", borrow);
    let last = delete("map_events", "MAP_HOLLOW_FEN:1");
    assert_eq!(codes(folder.stage(&last)), ["UNSUPPORTED_SOURCE_LAYOUT"]);
}

#[test]
fn every_way_to_use_a_persons_name_counts() {
    let used: &[&str] = &["PERSON_IN_USE"];
    let in_c: &[&str] = &["PERSON_USED_IN_C"];
    let hide = "\t.macro hide who:req\n\tremoveobject LOCALID_\\who\n\t.endm\n";
    let glue = "#define GLUE(a, b) a##b\n";
    let cat3 = "#define CAT(a, b) a##b\n#define XCAT(a, b) CAT(a, b)\n#define CAT3(a, b, c) XCAT(XCAT(a, b), c)\n";
    check(
        &rename("LOCALID_LAMP"),
        &[
            ("nothing", &[], &[]),
            (
                "in a script",
                &[(HERE, "\tremoveobject LOCALID_GIRL\n")],
                used,
            ),
            ("in asm", &[("asm/x.s", "\t.byte LOCALID_GIRL\n")], used),
            (
                "in another built file",
                &[(EXTRA, "\t.byte LOCALID_GIRL\n")],
                used,
            ),
            (
                "in a file another built file includes",
                &[
                    (EXTRA, "\t.include \"data/more/a.inc\"\n"),
                    ("data/more/a.inc", "\tremoveobject LOCALID_GIRL\n"),
                ],
                used,
            ),
            ("in C", &[("src/a.c", "int a = LOCALID_GIRL;\n")], in_c),
            (
                "in C that is never built",
                &[("src/a.c", "#if 0\nint a = LOCALID_GIRL;\n#endif\n")],
                &[],
            ),
            (
                "in a header",
                &[("include/deep/a.h", "#define WHO LOCALID_GIRL\n")],
                in_c,
            ),
            (
                "in data",
                &[("src/data/a.json", "[\"LOCALID_GIRL\"]\n")],
                in_c,
            ),
            (
                "joined by a macro",
                &[(MACROS, hide), (HERE, "\thide GIRL\n")],
                &[JOINED],
            ),
            (
                "joined by a macro for someone else",
                &[(MACROS, hide), (HERE, "\thide KEEPER\n")],
                &[],
            ),
            (
                "joined in C",
                &[
                    ("include/a.h", "#define WHO(x) Move(LOCALID_ ## x)\n"),
                    ("src/a.c", "void A(void) { WHO(GIRL); }\n"),
                ],
                &[JOINED],
            ),
            (
                "joined from two parts in C",
                &[
                    ("include/a.h", glue),
                    ("src/a.c", "int a = GLUE(LOCAL, ID_GIRL);\n"),
                ],
                &[JOINED],
            ),
            (
                "something else joined in C",
                &[
                    ("include/a.h", glue),
                    ("src/a.c", "int a = GLUE(LOCAL, ID_KEEPER);\n"),
                ],
                &[],
            ),
            (
                "parts of the name near something else joined",
                &[
                    ("include/a.h", glue),
                    ("src/a.c", "int LOCAL, ID_GIRL, a = GLUE(b, c);\n"),
                ],
                &[],
            ),
            (
                "joined twice in C",
                &[
                    ("include/a.h", cat3),
                    ("src/a.c", "int a = CAT3(LOCAL, ID_, GIRL);\n"),
                ],
                &[JOINED],
            ),
            (
                "joined twice for someone else",
                &[
                    ("include/a.h", cat3),
                    ("src/a.c", "int a = CAT3(LOCAL, ID_, KEEPER);\n"),
                ],
                &[],
            ),
            (
                "joined for each of a list",
                &[(EXTRA, "\t.irp n, KEEPER, GIRL\n\t.2byte LOCALID_\\n\n\t.endr\n")],
                &[JOINED],
            ),
            (
                "joined from a default",
                &[
                    (MACROS, "\t.macro hide_one who=GIRL\n\tremoveobject LOCALID_\\who\n\t.endm\n"),
                    (EXTRA, "\thide_one\n"),
                ],
                &[JOINED],
            ),
            (
                "joined by a macro that is another one's default",
                &[(MACROS, "\t.macro join a, b\n\t.2byte \\a\\()\\b\n\t.endm\n\t.macro girl\n\tjoin LOCALID_GI, RL\n\t.endm\n\t.macro run what:vararg\n\t\\what\n\t.endm\n\t.macro go what=girl\n\trun \\what\n\t.endm\n"), (EXTRA, "\tgo\n")],
                &[JOINED],
            ),
            (
                "joined by a list macro",
                &[
                    ("include/a.h", "#define ALL(F) F(GIRL) F(KEEPER)\n#define ONE(n) LOCALID_##n,\n"),
                    ("src/a.c", "int a[] = { ALL(ONE) };\n"),
                ],
                &[JOINED],
            ),
            (
                "joined by a list in a file of its own",
                &[
                    ("src/list.h", "X(GIRL)\nX(KEEPER)\n"),
                    ("src/a.c", "#define X(n) LOCALID_##n,\nint a[] = {\n#include \"list.h\"\n};\n"),
                ],
                &[JOINED],
            ),
            (
                "joined from a name for a part",
                &[
                    ("include/a.h", "#define WHO_(x) LOCALID_##x\n#define WHO(x) WHO_(x)\n#define SHE GIRL\n"),
                    ("src/a.c", "int a = WHO(SHE);\n"),
                ],
                &[JOINED],
            ),
            (
                "joined with everything passed on",
                &[
                    ("include/a.h", "#define WHO_(x) LOCALID_##x\n#define WHO(...) WHO_(__VA_ARGS__)\n"),
                    ("src/a.c", "int a = WHO(GIRL);\n"),
                ],
                &[JOINED],
            ),
            (
                "joined in a macro a macro makes",
                &[
                    (MACROS, "\t.macro make name\n\t.macro \\name who\n\tremoveobject LOCALID_\\who\n\t.endm\n\t.endm\n\tmake drop\n"),
                    (EXTRA, "\tdrop GIRL\n"),
                ],
                &[JOINED],
            ),
            ("in a .S file", &[("data/more.S", "\t.byte LOCALID_GIRL\n")], used),
            ("in quotes in a script", &[(HERE, "\tremoveobject \"LOCALID_GIRL\"\n")], used),
            (
                "in asm inside C",
                &[("src/a.c", "asm(\".byte LOCALID_GIRL\");\n")],
                in_c,
            ),
            (
                "in asm inside C over two strings",
                &[("src/a.c", "void A(void) { __asm__ volatile(\".byte LOCAL\" \"ID_GIRL\" : : ); }\n")],
                in_c,
            ),
            (
                "in text inside C",
                &[("src/a.c", "const char *a = \"LOCALID_GIRL\";\n")],
                &[],
            ),
            (
                "new name taken in asm",
                &[("asm/x.s", "\t.set LOCALID_LAMP, 9\n")],
                &["INVALID_LOCAL_ID"],
            ),
            (
                "new name taken in a file another built file includes",
                &[
                    (EXTRA, "\t.include \"data/more/a.inc\"\n"),
                    ("data/more/a.inc", "\t.set LOCALID_LAMP, 9\n"),
                ],
                &["INVALID_LOCAL_ID"],
            ),
            (
                "new name joined",
                &[
                    ("include/a.h", "#define WHO(x) enum { LOCALID_##x };\n"),
                    ("src/a.c", "WHO(LAMP)\n"),
                ],
                &[JOINED],
            ),
            (
                "a file that isn't there",
                &[(EXTRA, "\t.include \"data/more/gone.inc\"\n")],
                &["C_SEARCH_INCOMPLETE", "C_SEARCH_INCOMPLETE"],
            ),
        ],
    );
}

#[test]
fn the_note_on_every_delete_is_true() {
    let rows: &[(&str, Added<'_>)] = &[
        (
            "by hand",
            &[(HERE, "\tshove 2\n\ttravel MAP_TIDAL_TOWER, 1\n")],
        ),
        (
            "for C code",
            &[(HERE, "\tsetvar VAR_0x8004, 2\n\tspecial Shove\n")],
        ),
        ("numbers", &[(HERE, "\t.byte 0x39, 0, 1, 1\n")]),
    ];
    for (what, added) in rows {
        for change in [
            delete("map_warps", "MAP_TIDAL_TOWER:1"),
            delete("map_events", "MAP_HOLLOW_FEN:1"),
        ] {
            let staged = folder(added).stage(&change).expect("stage");
            let note = staged.diagnostics.iter();
            let note = note.filter(|d| d.code == "C_CODE_NOT_CHECKED");
            let message: String = note.map(|d| d.message.as_str()).collect();
            assert!(!message.contains("checked the maps and scripts"), "{what}");
            for part in ["C code", "hand", "plain numbers"] {
                assert!(message.contains(part), "{what}: {message}");
            }
        }
    }
}

/// Everyday edits of a project with a bit of everything, as a check on all the rules above.
#[test]
fn an_ordinary_project_gets_no_more_warnings() {
    let ordinary: Added<'_> = &[
        ("include/global.h", "#define CAT(a, b) a##b\n#define MAP_NAME(x) MAP_##x\n#define ARRAY_COUNT(a) (sizeof(a) / sizeof((a)[0]))\n"),
        ("include/constants/map_groups.h", "#define MAP_HOLLOW_FEN (0 | (0 << 8))\n#define MAP_TIDAL_TOWER (1 | (0 << 8))\n#define MAP_DYNAMIC (127 | (127 << 8))\n"),
        ("src/fen.c", "static int CAT(sFen, State);\nvoid Fen(void) { sFenState = 2; }\n"),
        ("asm/macros/battle.inc", "\t.macro delay frames:req\n\t.byte 4\n\t.byte \\frames\n\t.endm\n\t.macro end\n\t.byte 2\n\t.endm\n"),
        (EXTRA, "\t.include \"asm/macros/battle.inc\"\n\t.include \"data/layouts/layouts.inc\"\n\t.include \"data/maps/headers.inc\"\nAnim::\n\tdelay 2\n\tend\n"),
        ("data/scripts/common.inc", "Common_Greet::\n\tlock\n\tapplymovement 2, Common_Steps\n\twaitmovement 0\n\treturn\nCommon_Steps:\n\twalk_down\n\tstep_end\n"),
        (MAIN, "\t.include \"data/scripts/common.inc\"\n"),
        (HERE, "\tlock\n\tfaceplayer\n\tmsgbox Fen_Text, MSGBOX_DEFAULT\n\tgoto_if_set FLAG_FEN_DRAINED, Fen_Dry\n\tsetvar VAR_FEN_STATE, 2\n\tdelay 2\n\tapplymovement 1, Fen_Steps\n\twaitmovement 0\n\twarp MAP_TIDAL_TOWER, 0\n\twarp MAP_TIDAL_TOWER, 2, 2\n\twarpsilent MAP_HOLLOW_FEN, 2, 2\n\tsetwarp MAP_HOLLOW_FEN, 0\n\twarp MAP_DYNAMIC, 1\n\ttrainerbattle_single TRAINER_WREN, Fen_Text, Fen_Text\n\tcompare VAR_FEN_STATE, 2\n\tgoto_if_eq VAR_FEN_STATE, 2, Fen_Dry\n\tcompare VAR_LAST_TALKED, LOCALID_KEEPER\n\tplaybgm MUS_FEN, 2\n\tgiveitem ITEM_LAMP_OIL, 2\n\tmultichoice 2, 2, 2, 2\n\tswitch VAR_FEN_STATE\n\tcase 2, Fen_Dry\n\trelease\n\tend\nFen_Dry::\n\tplayse SE_CHIRP\n\tend\nFen_Steps:\n\twalk_down\n\tstep_end\nFen_Text:\n\t.string \"Hello$\"\nFen_Mart:\n\t.2byte ITEM_LAMP_OIL\n\t.2byte ITEM_NONE\n"),
    ];
    let place = [("x", FieldValue::I16(2))];
    let mut ordinary = folder(ordinary);
    ordinary.put(MACROS, FULL);
    for (change, want) in [
        (delete("map_warps", "MAP_TIDAL_TOWER:1"), &[] as &[&str]),
        (delete("map_events", "MAP_HOLLOW_FEN:1"), &[]),
        (rename("LOCALID_LAMP"), &[]),
        (update("map_events", "MAP_HOLLOW_FEN:1", place), &[]),
        (
            update("maps", "MAP_HOLLOW_FEN", [("music", text("MUS_TOWER"))]),
            &[],
        ),
    ] {
        assert_eq!(told(&mut ordinary.clone(), &change), want, "{change:?}");
    }
}

/// The assembler can end a name with a number that isn't written anywhere.
#[test]
#[rustfmt::skip]
fn every_way_a_count_can_end_a_name_counts() {
    let joined: &[&str] = &[JOINED];
    let lamp = "\t.macro lamp n=1\n\t.set LOCALID_LAMP_\\n, 9\n\t.endm\n";
    let other = "\t.macro lamp n=1\n\t.set LOCALID_DOOR_\\n, 9\n\t.endm\n";
    check(
        &rename("LOCALID_LAMP_12"),
        &[
            ("another number", &[(MACROS, lamp), (EXTRA, "\tlamp 11\n")], &[]),
            ("a count of macros", &[(MACROS, "\t.macro lamp\n\t.set LOCALID_LAMP_\\@, 9\n\t.endm\n"), (EXTRA, "\tlamp\n")], joined),
            ("a count, then given on", &[(MACROS, &format!("{lamp}\t.macro next\n\tlamp \\@\n\t.endm\n")), (EXTRA, "\tnext\n")], joined),
            ("a count of something else", &[(MACROS, "\t.macro lamp\n.Llamp_\\@:\n\t.set LOCALID_DOOR_\\@, 9\n\t.endm\n"), (EXTRA, "\tlamp\n")], &[]),
            ("a count of repeats", &[(EXTRA, "\t.rept 20\n\t.set LOCALID_LAMP_\\+, 9\n\t.endr\n")], joined),
            ("a number worked out first", &[(MACROS, lamp), (EXTRA, "\t.altmacro\n\t.set count, 12\n\tlamp %count\n")], joined),
            ("a number worked out for something else", &[(MACROS, other), (EXTRA, "\t.altmacro\n\t.set count, 12\n\tlamp %count\n")], &[]),
        ],
    );
}
