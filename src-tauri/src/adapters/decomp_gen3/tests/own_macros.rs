//! What a project's own macros do counts, whatever they and their arguments are called.

use super::every_use::{check, rename, HERE, JOINED, MACROS, MAIN, UNSURE};
use super::*;

const USED: &[&str] = &["PERSON_USED_BY_NUMBER"];
const DOOR: &[&str] = &["DOOR_STILL_USED"];
const UNSURE_ONLY: &[&str] = &[UNSURE];

fn last_person() -> AuthoringMutation {
    delete("map_events", "MAP_HOLLOW_FEN:1")
}

fn last_door() -> AuthoringMutation {
    delete("map_warps", "MAP_TIDAL_TOWER:1")
}

#[test]
#[rustfmt::skip]
fn someone_moved_further_in_counts() {
    let pair = "\t.macro pair localId:req, other:req\n\tturnobject \\localId, 1\n\tturnobject \\other, 1\n\t.endm\n";
    let bytes = "\t.macro pair localId:req, other:req\n\t.byte 0x5b\n\t.2byte \\localId\n\t.byte 0x5b\n\t.2byte \\other\n\t.endm\n";
    let close = "\t.macro closemessage\n\t.byte 0x68\n\tturnobject 2, 1\n\t.endm\n";
    let turn = "\t.macro turnobject localId:req, way:req\n\t.byte 0x5b\n\t.2byte \\localId\n\t.byte \\way\n\t.endm\n";
    let far = "data/scripts/far.inc";
    let both = "\t.macro both\n\tremoveobject 2\n\t.endm\n";
    let within = |open: &str, close: &str| format!("Far::\n{open}Further:\n\tremoveobject 2\n{close}\tend\n");
    check(
        &last_person(),
        &[
            ("the one named", &[(MACROS, pair), (HERE, "\tpair 2, 7\n")], USED),
            ("the other one", &[(MACROS, pair), (HERE, "\tpair 7, 2\n")], USED),
            ("neither", &[(MACROS, pair), (HERE, "\tpair 7, 8\n")], &[]),
            ("the other one in bytes", &[(MACROS, bytes), (HERE, "\tpair 7, 2\n")], UNSURE_ONLY),
            ("neither in bytes", &[(MACROS, bytes), (HERE, "\tpair 7, 8\n")], &[]),
            ("the one after", &[(MACROS, "\t.macro after localId:req\n\tturnobject (\\localId + 1), 1\n\t.endm\n"), (HERE, "\tafter 1\n")], USED),
            ("the one after in bytes", &[(MACROS, "\t.macro after localId:req\n\t.byte 0x5b\n\t.2byte \\localId + 1\n\t.endm\n"), (HERE, "\tafter 1\n")], UNSURE_ONLY),
            ("a mover that moves one more", &[(MACROS, "\t.macro hideobject localId:req\n\t.byte 0x55\n\t.2byte \\localId\n\tremoveobject 2\n\t.endm\n"), (HERE, "\thideobject 7\n")], USED),
            ("by a command of the game", &[(MACROS, close), (HERE, "\tclosemessage\n")], USED),
            ("by one written out", &[(MACROS, &format!("{turn}{close}")), (HERE, "\tclosemessage\n")], USED),
            ("by one further in", &[(MACROS, "\t.macro releaseall\n\tclosemessage\n\t.endm\n\t.macro closemessage\n\tshove 2\n\t.endm\n"), (HERE, "\treleaseall\n")], UNSURE_ONLY),
            ("by one whose name is joined", &[(MACROS, "\t.macro closemessage what=turn\n\t\\what\\()object 2, 1\n\t.endm\n"), (HERE, "\tclosemessage\n")], USED),
            ("by one in C", &[("include/fen.h", "#define TURN_HER turnobject 2, 1\n"), (MACROS, "\t.macro closemessage\n\tTURN_HER\n\t.endm\n"), (HERE, "\tclosemessage\n")], USED),
            ("an ordinary one", &[(MACROS, "\t.macro setvar to:req, what:req\n\t.byte 0x16\n\t.2byte \\to\n\t.2byte \\what\n\t.endm\n\t.macro giveitem item:req, amount=1\n\tsetvar VAR_0x8000, \\item\n\tsetvar VAR_0x8001, \\amount\n\tcallstd 1\n\t.endm\n"), (HERE, "\tgiveitem ITEM_LAMP_OIL, 2\n")], &[]),
            ("a mover written out for another map", &[(MACROS, "\t.macro map id:req\n\t.byte \\id >> 8\n\t.byte \\id & 0xff\n\t.endm\n\t.macro hideobjectat localId:req, map:req\n\t.byte 0x58\n\t.2byte \\localId\n\tmap \\map\n\t.endm\n"), (far, "Far::\n\thideobjectat 2, MAP_TIDAL_TOWER\n\tend\n")], &[]),
            ("by a macro in a header", &[("include/m.h", both), (MAIN, "#include \"m.h\"\n"), (HERE, "\tboth\n")], USED),
            ("by a number set in a header", &[("include/m.h", "\t.macro none\n\t.endm\n\t.set SHE, 2\n"), (HERE, "\tremoveobject SHE\n")], USED),
            ("by a number a header only sets", &[("include/m.h", "\t.SET SHE, 2\n"), (HERE, "\tremoveobject SHE\n")], USED),
            ("by another number a header only sets", &[("include/m.h", "\t.set SHE, 9\n"), (HERE, "\tremoveobject SHE\n")], &[]),
            ("past a label in what is repeated", &[(far, &within("\t.rept 1\n", "\t.endr\n")), (HERE, "\tcall Far\n")], USED),
            ("past a label in a list", &[(far, &within("\t.irp n, 1\n", "\t.endr\n")), (HERE, "\tcall Far\n")], USED),
            ("past a label in a list of letters", &[(far, &within("\t.irpc n, 1\n", "\t.endr\n")), (HERE, "\tcall Far\n")], USED),
            ("past something repeated with nothing in it", &[(far, &within("\t.rept 0\n\t.endr\n", "")), (HERE, "\tcall Far\n")], USED),
            ("data that is repeated ends", &[(far, &within("\t.rept 2\n\t.4byte 0\n\t.endr\n", "")), (HERE, "\tcall Far\n")], &[]),
            ("an ending that is repeated", &[(far, &within("\t.rept 2\n\tend\n\t.endr\n", "")), (HERE, "\tcall Far\n")], &[]),
        ],
    );
}

#[test]
#[rustfmt::skip]
fn a_door_further_in_counts() {
    let leave = "\t.macro leave_by localId:req, map:req, door:req\n\tremoveobject \\localId\n\twarp \\map, \\door\n\t.endm\n";
    let bytes = "\t.macro leave_by localId:req, map:req, door:req\n\t.byte 0x39\n\t.2byte \\map\n\t.byte \\door\n\t.2byte \\localId\n\t.endm\n";
    let hold = "\t.macro hold x\n\t.set HELD, \\x\n\t.endm\n";
    check(
        &last_door(),
        &[
            ("after someone is moved", &[(MACROS, leave), (HERE, "\tleave_by 7, MAP_TIDAL_TOWER, 1\n")], DOOR),
            ("another door after someone is moved", &[(MACROS, leave), (HERE, "\tleave_by 7, MAP_TIDAL_TOWER, 0\n")], &[]),
            ("after someone is moved, in bytes", &[(MACROS, bytes), (HERE, "\tleave_by 7, MAP_TIDAL_TOWER, 1\n")], UNSURE_ONLY),
            ("someone on that map is moved", &[(MACROS, "\t.macro hideobjectat localId:req, map:req\n\t.byte 0x58\n\t.2byte \\localId\n\t.2byte \\map\n\t.endm\n"), (HERE, "\thideobjectat 2, MAP_TIDAL_TOWER\n")], &[]),
            ("by a command of the game", &[(MACROS, "\t.macro releaseall\n\t.byte 0x6b\n\twarp MAP_TIDAL_TOWER, 1\n\t.endm\n"), (HERE, "\treleaseall\n")], DOOR),
            ("by a warp that goes on", &[(MACROS, "\t.macro warp map:req, door:req\n\t.byte 0x39\n\t.2byte \\map\n\t.byte \\door\n\ttravel MAP_TIDAL_TOWER, 1\n\t.endm\n"), (HERE, "\twarp MAP_HOLLOW_FEN, 0\n")], UNSURE_ONLY),
            ("a map a macro gives a name", &[(MACROS, hold), (HERE, "\thold MAP_TIDAL_TOWER\n\twarp HELD, 1\n")], DOOR),
            ("another map a macro gives a name", &[(MACROS, hold), (HERE, "\thold MAP_HOLLOW_FEN\n\twarp HELD, 1\n")], &[]),
            ("a map a macro gives a name with =", &[(MACROS, "\t.macro hold x\n\tHELD = \\x\n\t.endm\n"), (HERE, "\thold MAP_TIDAL_TOWER\n\twarp HELD, 1\n")], DOOR),
            ("a name that is never given a map", &[(MACROS, hold), (HERE, "\thold \\y\n\twarp HELD, 1\n")], UNSURE_ONLY),
            ("by a macro in a header", &[("include/m.h", "\t.macro both\n\twarp MAP_TIDAL_TOWER, 1\n\t.endm\n"), (MAIN, "#include \"m.h\"\n"), (HERE, "\tboth\n")], DOOR),
        ],
    );
}

/// The first person is the one the script belongs to, so who was talked to is a use of them.
#[test]
#[rustfmt::skip]
fn who_was_talked_to_further_in_counts() {
    let close = |body: &str| format!("\t.macro closemessage\n\t.byte 0x68\n\t{body}\n\t.endm\n");
    let asks = close("goto_if_eq VAR_LAST_TALKED, 2, Fen_Two");
    let holds = close("copyvar VAR_TEMP_1, VAR_LAST_TALKED");
    check(
        &last_person(),
        &[
            ("by a command of the game", &[(MACROS, &asks), (HERE, "\tclosemessage\n")], UNSURE_ONLY),
            ("someone else", &[(MACROS, &close("goto_if_eq VAR_LAST_TALKED, 9, Fen_Two")), (HERE, "\tclosemessage\n")], &[]),
            ("held by a command of the game", &[(MACROS, &holds), (HERE, "\tclosemessage\n\tgoto_if_eq VAR_TEMP_1, 2, Fen_Two\n")], UNSURE_ONLY),
            ("by a name set in a header", &[("include/m.h", "\t.set WHO, VAR_LAST_TALKED\n"), (HERE, "\tgoto_if_eq WHO, 2, Fen_Two\n")], UNSURE_ONLY),
        ],
    );
}

/// A script may hold who was talked to under one name for a variable and ask under another.
#[test]
#[rustfmt::skip]
fn a_copy_counts_under_every_name_of_its_variable() {
    let vars = "#define VARS_START 0x4000\n#define VAR_TEMP_1 (VARS_START + 1)\n#define VAR_WHO VAR_TEMP_1\n#define VAR_0x8005 0x8005\n#define VAR_ASKED VAR_0x8005\n#define VAR_OTHER 0x8004\n#define VAR_LAST_TALKED 0x800F\n#define VAR_SPEAKER 0x800F\n";
    let builds = format!("{vars}#if ODD\n#define VAR_ODD VAR_0x8005\n#else\n#define VAR_ODD VAR_OTHER\n#endif\n");
    let row = |what: &'static str, to: &str, asks: &str| (what, format!("\tcopyvar {to}, VAR_LAST_TALKED\n\t{asks}\n"));
    let used = [
        row("by the name it stands for", "VAR_ASKED", "goto_if_eq VAR_0x8005, 2, Fen_Two"),
        row("the other way round", "VAR_0x8005", "goto_if_eq VAR_ASKED, 2, Fen_Two"),
        row("asked by number", "VAR_ASKED", "compare 0x8005, 2"),
        row("asked by number, written another way", "VAR_ASKED", "compare 32773, 2"),
        row("held by number", "0x8005", "compare VAR_ASKED, 2"),
        row("a name that is a sum", "VAR_WHO", "compare VAR_TEMP_1, 2"),
        row("the number of a sum", "VAR_WHO", "compare 0x4001, 2"),
        row("a sum in the script", "VAR_WHO", "compare VARS_START + 1, 2"),
        row("held by a sum in the script", "VARS_START + 1", "compare VAR_WHO, 2"),
        row("a name from .set", "VAR_ASKED", ".set HELD, VAR_0x8005\n\tcompare HELD, 2"),
        row("one of several", "VAR_ASKED", "switch VAR_0x8005\n\tcase 2, Fen_Two"),
        row("a copy of a copy", "VAR_ASKED", "copyvar VAR_TEMP_1, VAR_0x8005\n\tcompare VAR_WHO, 2"),
        row("a name that depends on the build", "VAR_ODD", "compare VAR_OTHER, 2"),
        row("the same one's second name", "VAR_TEMP_1", "compare VAR_SPEAKER, 2"),
    ];
    let unused = [
        row("another variable", "VAR_ASKED", "compare VAR_OTHER, 2"),
        row("another sum", "VARS_START + 2", "compare VAR_WHO, 2"),
        row("someone else", "VAR_ASKED", "compare VAR_0x8005, 9"),
        row("nobody asks", "VAR_ASKED", "setvar VAR_OTHER, 2"),
    ];
    let file = "include/constants/vars.h";
    for (rows, want) in [(&used[..], UNSURE_ONLY), (&unused[..], &[])] {
        let added: Vec<_> = rows.iter().map(|(what, lines)| (*what, [(file, &*builds), (HERE, &**lines)])).collect();
        let added: Vec<_> = added.iter().map(|(what, added)| (*what, &added[..], want)).collect();
        check(&last_person(), &added);
    }
}

#[test]
#[rustfmt::skip]
fn a_copy_counts_under_every_name_of_a_variable_without_a_number() {
    let bare = "#define VAR_ASKED VAR_LAMP\n";
    let asks = "\tcopyvar VAR_ASKED, VAR_LAST_TALKED\n\tcompare VAR_LAMP, 2\n";
    let pory = "script A { copyvar(VAR_ASKED, VAR_LAST_TALKED) if (var(VAR_LAMP) == 2) { lock } }\n";
    check(&last_person(), &[
        ("names without a number", &[("include/fen.h", bare), (HERE, asks)], UNSURE_ONLY),
        ("in Poryscript", &[("include/fen.h", bare), ("data/maps/HollowFen/scripts.pory", pory)], UNSURE_ONLY),
    ]);
}

#[test]
#[rustfmt::skip]
fn a_name_given_a_number_through_other_macros_is_known() {
    let hold = "\t.macro hold x\n\t.set HELD, \\x\n\tremoveobject HELD\n\t.endm\n\t.macro go end, all:vararg\n\tho\\end \\all\n\t.endm\n";
    let rows = |who: &str| [
        ("a macro in C", "#define HOLD(x) hold x\n".into(), format!("\tHOLD({who})\n")),
        ("a list in C", "#define EACH(F) F(NOBODY)\n#define HOLD(x) hold x\n".replace("NOBODY", who), "\tEACH(HOLD)\n".into()),
        ("a macro whose name is joined", String::new(), format!("\tgo ld, {who}\n")),
        ("a list", String::new(), format!("\t.irp n, {who}\n\thold \\n\n\t.endr\n")),
        ("a list of commands", String::new(), format!("\t.irp n, \"hold {who}\"\n\t\\n\n\t.endr\n")),
    ];
    for (who, want) in [("2", USED), ("9", &[] as &[&str])] {
        for (what, header, line) in rows(who) {
            check(&last_person(), &[(what, &[(MACROS, hold), ("include/m.h", &header), (HERE, &line)], want)]);
        }
    }
}

#[test]
fn a_name_in_a_headers_script_macro_is_used_there() {
    let quoted = "\t.macro hide\n\tshow \"LOCALID_GIRL\"\n\t.endm\n";
    let set = "\t.set SHE, \"LOCALID_GIRL\"\n";
    let text = "#define NAME \"LOCALID_GIRL\"\n\t.macro hide\n\t.endm\n";
    check(
        &rename("LOCALID_LAMP"),
        &[
            ("quoted", &[("include/m.h", quoted)], &["PERSON_USED_IN_C"]),
            ("set", &[("include/m.h", set)], &["PERSON_USED_IN_C"]),
            ("only text in C", &[("include/m.h", text)], &[]),
        ],
    );
}

#[test]
fn a_name_joined_from_a_part_the_build_picks_counts() {
    let joins = "#define S_(x) LOCALID_##x\n#define S(x) S_(x)\n";
    let pick = |all: &[&str]| -> String {
        let side =
            |(n, who): (usize, &&str)| format!("#if ODD == {n}\n#define WHO {who}\n#endif\n");
        joins.to_string() + &all.iter().enumerate().map(side).collect::<String>()
    };
    let code = ("src/u.c", "extern int S(WHO);\n");
    let many: Vec<_> = (0..30).map(|n| format!("A_{n}")).collect();
    let mut many: Vec<_> = many.iter().map(String::as_str).collect();
    let others = pick(&many);
    many.push("GIRL");
    let script = "\t.macro hide who\n\t.2byte LOCALID_\\who\n\t.endm\n";
    let hides = [(MACROS, script), ("data/extra.s", "\thide WHO\n")];
    check(
        &rename("LOCALID_LAMP"),
        &[
            (
                "first",
                &[("include/a.h", &pick(&["GIRL", "PLAYER"])), code],
                &[JOINED],
            ),
            (
                "last",
                &[("include/a.h", &pick(&["A", "GIRL"])), code],
                &[JOINED],
            ),
            (
                "one of many",
                &[("include/a.h", &pick(&many)), code],
                &[JOINED],
            ),
            ("none of many", &[("include/a.h", &others), code], &[]),
            (
                "in a script",
                &[
                    ("include/a.h", &pick(&["GIRL", "PLAYER"])),
                    hides[0],
                    hides[1],
                ],
                &[JOINED],
            ),
        ],
    );
}
