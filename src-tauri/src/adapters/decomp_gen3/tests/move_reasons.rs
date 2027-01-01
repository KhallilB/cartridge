//! What a move's entry may hold without stopping a change, and the real reason when one stops.

use super::list_values::{DECLARED, USED};
use super::moves::*;
use super::*;

const SLAP: &str = "MOVE_FEN_SLAP";

/// A folder, a file with what changes in it, what the move is given, and part of what is said.
type Row<'a> = (
    &'a Folder,
    &'a str,
    &'a str,
    &'a str,
    (String, FieldValue),
    &'a str,
);

/// The folder, the file with its moves, and its name for how a move reads.
fn both() -> [(Folder, &'static str); 2] {
    [
        (expansion_with_moves(), INFO),
        (emerald_with_moves(), STATS),
    ]
}

fn said(folder: &Folder, change: &AuthoringMutation) -> String {
    let problems = folder.clone().stage(change).err().into_iter().flatten();
    problems.map(|p| p.message).collect::<Vec<_>>().join(" ")
}

fn set(field: &str, value: FieldValue) -> AuthoringMutation {
    update("moves", SLAP, [(field, value)])
}

fn add() -> AuthoringMutation {
    let link = FieldValue::EntityRef("gBattleAnimMove_FenSlap".into());
    let extra = [
        ("category", text("DAMAGE_CATEGORY_BODY")),
        ("animation", link),
    ];
    new_move("MOVE_FEN_DART", &extra)
}

#[test]
fn a_moves_other_values_do_not_stop_a_change() {
    let list =
        "#define ALL(F) F(ONE) F(TWO)\n#define AS_ENUM(x) MODE_##x,\nenum { ALL(AS_ENUM) };\n";
    let rows: [(&str, &str, &str, &str); 7] = [
        ("nested", ".argument.scale = 3", "", ""),
        ("nested twice", ".argument.size[1].wide = 3", "", ""),
        ("part of the power", ".power.low = 3", "", "power.low"),
        ("made by a list", ".extra = MODE_TWO", list, ""),
        (
            "made by nothing",
            ".extra = MODE_SIX",
            list,
            "MODE_SIX, and Cartridge can't find what it stands for",
        ),
        ("a flag", ".extra = HARD_MODE", "", ""),
        (
            "no flag",
            ".extra = SOFT_MODE",
            "",
            "SOFT_MODE, and Cartridge can't find what it stands for",
        ),
    ];
    let mut wrong = Vec::new();
    for (mut folder, path) in both() {
        folder.put("Makefile", "CPPFLAGS += -DHARD_MODE=$(MODE)\n");
        for (what, line, header, want) in rows {
            let mut folder = folder.clone();
            folder.put("include/modes.h", header);
            folder.edit(path, ".power = 60,", &format!(".power = 60,\n{line},"));
            let said = said(&folder, &set("power", FieldValue::U8(70)));
            if said.is_empty() != want.is_empty() || !said.contains(want) {
                wrong.push(format!("{path}, {what}: {said:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_move_can_use_any_name_a_header_declares() {
    let mut wrong = Vec::new();
    for (mut folder, path) in both() {
        folder.edit(path, ".power = 60,", ".power = 60,\n.extra = MODE_LAMP,");
        for (lines, lost) in [(DECLARED, false), (USED, true)] {
            for line in lines {
                folder.put("include/modes.h", *line);
                let said = said(&folder, &set("power", FieldValue::U8(70)));
                if said.contains("MODE_LAMP, and Cartridge can't find what it stands for") != lost
                    || said.is_empty() == lost
                {
                    wrong.push(format!("{path}, {line}: {said:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_new_move_is_written_like_the_others_whatever_else_they_hold() {
    let mut folder = expansion_with_moves();
    let lost = "COMPOUND_STRING(\"Mist Glow\"),\n.flagged = FROM_A_BUILD,";
    let old = folder
        .text(INFO)
        .replace("    },\n", "        .flagged = FROM_A_BUILD,\n    },\n");
    folder.put(INFO, old.replace("COMPOUND_STRING(\"Mist Glow\"),", lost));
    assert_eq!(said(&folder, &add()), "");
    folder.put(
        INFO,
        folder
            .text(INFO)
            .replace(".name = COMPOUND_STRING(", ".name = OTHER("),
    );
    let why = said(&folder, &add());
    assert!(
        why.contains("no move's name is written as plain text"),
        "{why}"
    );
}

#[test]
fn a_change_to_a_move_that_stops_says_what_stopped_it() {
    let about = |name: &str| (name.to_string(), text("Flops."));
    let (new, old) = (expansion_with_moves(), emerald_with_moves());
    let words = ".description = COMPOUND_STRING(\"Slaps.\"),";
    let animation = (
        "animation".to_string(),
        FieldValue::EntityRef("Move_MIST_GLOW".into()),
    );
    let rows: Vec<Row<'_>> = vec![
        (
            &new,
            INFO,
            words,
            "",
            about("description"),
            "MOVE_FEN_SLAP has no description",
        ),
        (
            &new,
            INFO,
            words,
            ".description = COMPOUND_STRING(\"Slaps.\" /* twice */ \"Hard.\"),",
            about("description"),
            "the description isn't just text in quotes",
        ),
        (
            &old,
            NUMBERS,
            "#define MOVE_FEN_SLAP 2",
            "#define MOVE_FEN_SLAP HOW_MANY",
            animation.clone(),
            "MOVE_FEN_SLAP can't be worked out",
        ),
        (
            &old,
            NUMBERS,
            "#define MOVES_COUNT 3",
            "#define MOVES_COUNT HOW_MANY",
            animation,
            "MOVES_COUNT can't be worked out",
        ),
        (
            &old,
            STATS,
            ".flags = 0",
            ".flags = FLAG_TOUCHES + 1",
            ("flags".into(), flags(&["FLAG_TOUCHES"])),
            "flags isn't just a list of names",
        ),
    ];
    let wrong = rows
        .iter()
        .filter_map(|(folder, path, from, to, (field, value), want)| {
            let mut folder = (*folder).clone();
            folder.edit(path, from, to);
            let said = said(&folder, &set(field, value.clone()));
            (!said.contains(want)).then(|| format!("{want}: {said:?}"))
        });
    let wrong: Vec<_> = wrong.collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_description_that_cannot_be_copied_says_which_and_why() {
    let mut folder = emerald_with_moves();
    let all = folder.text(TEXTS).replace("_(\n", "OTHER(\n");
    folder.put(TEXTS, all);
    let why = said(&folder, &add_old());
    assert!(
        why.contains("sSlapsDescription isn't just text in quotes"),
        "{why}"
    );
}

fn add_old() -> AuthoringMutation {
    let link = FieldValue::EntityRef("Move_FEN_SLAP".into());
    new_move("MOVE_FEN_DART", &[("animation", link)])
}

#[test]
fn what_a_build_decides_is_read_with_its_reason() {
    let mut folder = expansion_with_moves();
    folder.edit(INFO, ".power = 60,", ".power = 60,\n        .power = 70,");
    let slap = read(&folder, "moves", SLAP);
    let FieldValue::Text(why) = &slap["set_by_config"] else {
        panic!("text");
    };
    assert!(why.contains("power is set more than once"), "{why}");
}

#[test]
fn a_label_without_steps_or_with_data_is_told_apart() {
    let mut folder = emerald_with_moves();
    let last = format!("{}\nLoose:\n", folder.text(ANIMS));
    folder.put(ANIMS, last);
    let link = |name: &str| set("animation", FieldValue::EntityRef(name.into()));
    let why = said(&folder, &link("Loose"));
    assert!(why.contains("Loose has no steps under it"), "{why}");
    let why = said(&folder, &link("gBattleAnims_General"));
    assert!(why.contains("gBattleAnims_General is a list"), "{why}");
    let over = animate(&mut folder, "gBattleAnims_General", &dart()).expect_err("refused");
    assert!(over[0].message.contains("is a list"), "{}", over[0].message);
}
