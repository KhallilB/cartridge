use super::*;

fn list(names: &[&str]) -> FieldValue {
    FieldValue::List(names.iter().map(|n| text(n)).collect())
}

fn change(field: &str, value: FieldValue) -> AuthoringMutation {
    update("trainers", "TRAINER_WREN", [(field, value)])
}

#[test]
fn trainers_are_listed_and_read_in_every_layout() {
    for folder in [emerald(), expansion(), fire_red()] {
        assert_eq!(ids(&folder, "trainers"), ["TRAINER_NONE", "TRAINER_WREN"]);
        let trainer = read(&folder, "trainers", "TRAINER_WREN");
        assert_eq!(trainer["trainer_name"], text("WREN"));
        every_field_is_in_its_schema(&folder, &["trainers"]);
    }
}

#[test]
fn a_trainer_changes_only_the_named_values() {
    let mut folder = emerald();
    let before = folder.text("src/data/trainers.h").to_string();
    let wren = read(&folder, "trainers", "TRAINER_WREN");
    assert_eq!(wren["trainer_name"], text("WREN"));
    assert_eq!(
        wren["items"],
        FieldValue::List(vec![text("ITEM_LAMP_OIL"), text("ITEM_NONE")])
    );
    let edit = update(
        "trainers",
        "TRAINER_WREN",
        [
            ("trainer_name", text("DORA")),
            ("trainer_class", text("TRAINER_CLASS_DIVER")),
            ("double_battle", FieldValue::Bool(true)),
            (
                "ai_flags",
                FieldValue::List(vec![
                    text("AI_SCRIPT_CHECK_BAD_MOVE"),
                    text("AI_SCRIPT_RISKY"),
                ]),
            ),
        ],
    );
    folder.stage(&edit).expect("stage");
    let want = before
        .replace("_(\"WREN\")", "_(\"DORA\")")
        .replace("= TRAINER_CLASS_LAMPLIGHTER", "= TRAINER_CLASS_DIVER")
        .replace("FALSE", "TRUE")
        .replace(
            ".aiFlags = AI_SCRIPT_CHECK_BAD_MOVE",
            ".aiFlags = AI_SCRIPT_CHECK_BAD_MOVE | AI_SCRIPT_RISKY",
        );
    assert_eq!(folder.text("src/data/trainers.h"), want);
}

#[test]
fn an_expansion_trainer_is_changed_in_its_party_file() {
    let mut folder = expansion();
    let path = "src/data/trainers.party";
    let before = folder.text(path).to_string();
    let wren = read(&folder, "trainers", "TRAINER_WREN");
    assert_eq!(wren["trainer_name"], text("WREN"));
    assert_eq!(wren["trainer_class"], text("TRAINER_CLASS_LAMPLIGHTER"));
    assert_eq!(
        wren["ai_flags"],
        FieldValue::List(vec![text("AI_FLAG_CHECK_BAD_MOVE")])
    );
    let edit = update(
        "trainers",
        "TRAINER_WREN",
        [
            ("trainer_class", text("TRAINER_CLASS_DIVER")),
            (
                "ai_flags",
                FieldValue::List(vec![text("AI_FLAG_CHECK_BAD_MOVE"), text("AI_FLAG_RISKY")]),
            ),
        ],
    );
    folder.stage(&edit).expect("stage");
    let want = before
        .replace("Class: Lamplighter", "Class: Diver")
        .replace("AI: Check Bad Move", "AI: Check Bad Move / Risky");
    assert_eq!(folder.text(path), want);
}

#[test]
fn trainer_text_cannot_leave_its_quotes() {
    for mut folder in [emerald(), expansion()] {
        for bad in [
            "A\"), .x = _(\"",
            "A\\",
            "A\nB",
            "A\r",
            "=== A",
            "{PLAYER}",
            "Aé",
            "ABCDEFGHIAB",
            "",
        ] {
            let edit = update("trainers", "TRAINER_WREN", [("trainer_name", text(bad))]);
            assert!(folder.stage(&edit).is_err(), "{bad:?}");
        }
    }
}

#[test]
fn a_trainer_the_scanner_cannot_place_is_left_alone() {
    let rename = update("trainers", "TRAINER_WREN", [("trainer_name", text("DORA"))]);
    for (from, to) in [
        ("        .trainerName = _(\"WREN\"),\n", "#if BIG\n        .trainerName = _(\"WREN\"),\n#else\n        .trainerName = _(\"DOVE\"),\n#endif\n"),
        ("    [TRAINER_WREN] =\n", "#if BIG\n    [TRAINER_WREN] = {},\n#endif\n    [TRAINER_WREN] =\n"),
        ("const struct Trainer", "#if BIG\nint a;\n#endif\n}\nconst struct Trainer"),
        ("_(\"WREN\")", "WREN_NAME(3)"),
        (".doubleBattle = FALSE,", ".doubleBattle = FALSE, /* never closed"),
    ] {
        let mut folder = emerald();
        folder.edit("src/data/trainers.h", from, to);
        let result = folder.stage(&rename);
        if from.starts_with("const") {
            // An extra brace earlier doesn't hide the list.
            assert!(result.is_ok());
        } else {
            assert_eq!(codes(result), ["UNSUPPORTED_SOURCE_LAYOUT"], "{to}");
        }
    }
}

#[test]
fn a_value_that_would_lose_part_of_itself_can_only_be_left_alone() {
    let flags = || list(&["AI_SCRIPT_RISKY"]);
    for (from, to, field, new) in [
        (
            "= AI_SCRIPT_CHECK_BAD_MOVE",
            "= AI_SCRIPT_CHECK_BAD_MOVE | (1 << 9) | 0x40",
            "ai_flags",
            flags(),
        ),
        (
            "= AI_SCRIPT_CHECK_BAD_MOVE",
            "= AI_SCRIPT_CHECK_BAD_MOVE | 0x40",
            "ai_flags",
            flags(),
        ),
        (
            "= AI_SCRIPT_CHECK_BAD_MOVE",
            "= AI_SCRIPT_CHECK_BAD_MOVE & ~AI_SCRIPT_RISKY",
            "ai_flags",
            flags(),
        ),
        (
            "= AI_SCRIPT_CHECK_BAD_MOVE",
            "= AI_SCRIPT_CHECK_BAD_MOVE /* why */ | AI_SCRIPT_RISKY",
            "ai_flags",
            flags(),
        ),
        (
            "{ITEM_LAMP_OIL, ITEM_NONE}",
            "{ITEM_LAMP_OIL, 7}",
            "items",
            list(&["ITEM_NONE"]),
        ),
        (
            "= TRAINER_CLASS_LAMPLIGHTER",
            "= BIG ? TRAINER_CLASS_DIVER : TRAINER_CLASS_LAMPLIGHTER",
            "trainer_class",
            text("TRAINER_CLASS_DIVER"),
        ),
        ("= FALSE", "= BIG", "double_battle", FieldValue::Bool(true)),
        (
            "_(\"WREN\")",
            "_(\"WR\" MIDDLE \"EN\")",
            "trainer_name",
            text("DORA"),
        ),
    ] {
        let mut folder = emerald();
        folder.edit("src/data/trainers.h", from, to);
        let shown = read(&folder, "trainers", "TRAINER_WREN");
        assert!(!shown.contains_key(field), "{to}");
        assert_eq!(
            codes(folder.stage(&change(field, new))),
            ["UNSUPPORTED_SOURCE_LAYOUT"],
            "{to}"
        );
    }
}

#[test]
fn a_party_file_value_that_is_not_understood_is_left_alone() {
    let mut folder = expansion();
    folder.edit(
        PARTIES,
        "AI: Check Bad Move",
        "AI: Check Bad Move / Something New",
    );
    assert!(!read(&folder, "trainers", "TRAINER_WREN").contains_key("ai_flags"));
    let new = change("ai_flags", list(&["AI_FLAG_RISKY"]));
    assert_eq!(codes(folder.stage(&new)), ["UNSUPPORTED_SOURCE_LAYOUT"]);
}

const PARTIES: &str = "src/data/trainers.party";

#[test]
fn a_line_no_trainer_here_has_is_not_made_up() {
    let mut folder = expansion();
    let double = change("double_battle", FieldValue::Bool(true));
    folder.edit(PARTIES, "Double Battle: No\n", "Battle Type: Singles\n");
    assert!(!read(&folder, "trainers", "TRAINER_WREN").contains_key("double_battle"));
    assert_eq!(codes(folder.stage(&double)), ["UNSUPPORTED_SOURCE_LAYOUT"]);
    folder.edit(PARTIES, "Battle Type: Singles\n", "");
    folder.edit(
        PARTIES,
        "=== TRAINER_NONE ===\n",
        "=== TRAINER_NONE ===\nDouble Battle: No\n",
    );
    folder
        .stage(&double)
        .expect("another trainer has this line");
    assert!(folder
        .text(PARTIES)
        .contains("AI: Check Bad Move\nDouble Battle: Yes\n"));
}

#[test]
fn a_line_inside_a_comment_is_not_a_value() {
    let mut folder = expansion();
    folder.edit(
        PARTIES,
        "AI: Check Bad Move",
        "/*\nAI: Risky\n*/\nAI: Check Bad Move",
    );
    assert_eq!(
        read(&folder, "trainers", "TRAINER_WREN")["ai_flags"],
        list(&["AI_FLAG_CHECK_BAD_MOVE"])
    );
}

#[test]
fn reading_every_trainer_at_once_reads_the_file_once() {
    let one = |n: usize| format!("=== TRAINER_T{n} ===\nName: WREN\nClass: Diver\n\n");
    let mut folder = expansion();
    let all: String = (0..20_000).map(one).collect();
    folder.put("src/data/trainers.party", all);
    let started = std::time::Instant::now();
    let found = DecompGen3Adapter.read_entities(&folder, "trainers");
    assert_eq!(found.expect("trainers").len(), 20_000);
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(5), "took {took:?}");
}
