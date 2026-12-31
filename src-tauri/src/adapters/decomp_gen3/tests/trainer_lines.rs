//! How each trainer value is written back, in the C table and in the expansion's party file.

use super::*;

const TABLE: &str = "src/data/trainers.h";
const PARTIES: &str = "src/data/trainers.party";
const REFUSED: Option<&str> = Some("UNSUPPORTED_SOURCE_LAYOUT");

fn list(names: &[&str]) -> FieldValue {
    FieldValue::List(names.iter().map(|n| text(n)).collect())
}

fn change(field: &str, value: FieldValue) -> AuthoringMutation {
    update("trainers", "TRAINER_WREN", [(field, value)])
}

fn refused(folder: &Folder, change: &AuthoringMutation) -> Option<String> {
    codes(folder.clone().stage(change)).into_iter().next()
}

fn diver() -> AuthoringMutation {
    change("trainer_class", text("TRAINER_CLASS_DIVER"))
}

#[test]
fn a_value_no_trainer_can_have_is_refused_in_every_layout() {
    for folder in [emerald(), expansion()] {
        let schemas = DecompGen3Adapter.schemas(&folder).expect("schemas");
        let schema = schemas.iter().find(|s| s.id == "trainers").expect("schema");
        let both = [SchemaOperation::Read, SchemaOperation::Update];
        assert_eq!(schema.operations, both);
        for (field, value, code) in [
            ("hat", text("red"), "UNKNOWN_FIELD"),
            ("party", text("sParty_Other"), "UNKNOWN_FIELD"),
            ("items", list(&["ITEM_NONE"; 5]), "CONSTRAINT_VIOLATION"),
            (
                "items",
                list(&["ITEM_NONE", "ITEM_MADE_UP"]),
                "UNKNOWN_DECOMP_SYMBOL",
            ),
        ] {
            let found = refused(&folder, &change(field, value));
            assert_eq!(found.as_deref(), Some(code), "{field}");
        }
    }
}

#[test]
fn each_c_value_is_written_the_way_the_table_has_it() {
    let items = "{ITEM_LAMP_OIL, ITEM_NONE}";
    let flags = "= AI_SCRIPT_CHECK_BAD_MOVE";
    let music = "= F_TRAINER_FEMALE | TRAINER_ENCOUNTER_MUSIC_CALM";
    let calm = "TRAINER_ENCOUNTER_MUSIC_CALM";
    for (was, from, to, field, value) in [
        (items, items, "{ITEM_NONE}", "items", list(&["ITEM_NONE"])),
        (
            items,
            "{ITEM_LAMP_OIL, ITEM_NONE,}",
            "{ITEM_NONE, ITEM_LAMP_OIL}",
            "items",
            list(&["ITEM_NONE", "ITEM_LAMP_OIL"]),
        ),
        (items, "{}", "{ITEM_NONE}", "items", list(&["ITEM_NONE"])),
        (flags, flags, "= 0", "ai_flags", list(&[])),
        (
            "= FALSE",
            "= TRUE",
            "= FALSE",
            "double_battle",
            FieldValue::Bool(false),
        ),
        (
            music,
            music,
            "= TRAINER_ENCOUNTER_MUSIC_CALM",
            "encounter_music_gender",
            list(&[calm]),
        ),
    ] {
        let mut folder = emerald();
        folder.edit(TABLE, was, from);
        let want = folder.text(TABLE).replacen(from, to, 1);
        folder.stage(&change(field, value)).expect(to);
        assert_eq!(folder.text(TABLE), want);
    }
}

#[test]
fn music_and_gender_are_read_as_two_names() {
    let wren = read(&emerald(), "trainers", "TRAINER_WREN");
    assert_eq!(
        wren["encounter_music_gender"],
        list(&["F_TRAINER_FEMALE", "TRAINER_ENCOUNTER_MUSIC_CALM"])
    );
}

#[test]
fn a_c_value_that_is_missing_or_not_plain_text_is_not_written_over() {
    let on_none = update(
        "trainers",
        "TRAINER_NONE",
        [("trainer_class", text("TRAINER_CLASS_DIVER"))],
    );
    assert_eq!(refused(&emerald(), &on_none).as_deref(), REFUSED);
    let rename = change("trainer_name", text("DORA"));
    for name in ["_(/* short */ \"WREN\")", "OTHER(\"WREN\")", "_(sName)"] {
        let mut folder = emerald();
        folder.edit(TABLE, "_(\"WREN\")", name);
        assert!(!read(&folder, "trainers", "TRAINER_WREN").contains_key("trainer_name"));
        assert_eq!(refused(&folder, &rename).as_deref(), REFUSED, "{name}");
    }
}

#[test]
fn words_in_a_party_file_are_read_however_they_are_spaced() {
    for (from, to) in [
        ("AI: Check Bad Move", "AI: check - bad  move"),
        ("AI: Check Bad Move", "AI: Check Bad Move /"),
        ("AI: Check Bad Move", "AI:\t(Check Bad Move)"),
    ] {
        let mut folder = expansion();
        folder.edit(PARTIES, from, to);
        let wren = read(&folder, "trainers", "TRAINER_WREN");
        assert_eq!(wren["ai_flags"], list(&["AI_FLAG_CHECK_BAD_MOVE"]), "{to}");
    }
}

#[test]
fn a_party_file_line_is_filled_in_or_turned_off_in_place() {
    for (from, to, edit) in [
        ("Class:\n", "Class: Diver\n", diver()),
        (
            "Double Battle: Yes\n",
            "Double Battle: No\n",
            change("double_battle", FieldValue::Bool(false)),
        ),
    ] {
        let mut folder = expansion();
        let old = if from.starts_with("Class") {
            "Class: Lamplighter\n"
        } else {
            "Double Battle: No\n"
        };
        folder.edit(PARTIES, old, from);
        let want = folder.text(PARTIES).replacen(from, to, 1);
        folder.stage(&edit).expect(to);
        assert_eq!(folder.text(PARTIES), want);
    }
}

#[test]
fn a_party_file_line_that_would_lose_something_is_left_alone() {
    let rename = change("trainer_name", text("DORA"));
    for (from, to, edit) in [
        ("Name: WREN", "Name: WREN // was DOVE", &rename),
        ("Name: WREN", "Name: WREN /* was DOVE */", &rename),
        ("Name: WREN", "Name: WREN\nName: DOVE", &rename),
        // The words for this name would be read back as another one.
        (
            "Name: WREN",
            "Name: WREN",
            &change("trainer_class", text("TRAINER_CLASS_SEA__FARER")),
        ),
    ] {
        let mut folder = expansion();
        folder.put(
            "include/constants/made_up_classes.h",
            "#define TRAINER_CLASS_SEA__FARER 9\n",
        );
        folder.edit(PARTIES, from, to);
        assert_eq!(refused(&folder, edit).as_deref(), REFUSED, "{to}");
    }
}

#[test]
fn a_party_file_line_is_added_only_where_the_file_shows_how() {
    let double = change("double_battle", FieldValue::Bool(true));
    let mut folder = expansion();
    folder.edit(PARTIES, "Double Battle: No\n", "");
    assert_eq!(
        refused(&folder, &double).as_deref(),
        REFUSED,
        "nobody has it"
    );
    folder.edit(
        PARTIES,
        "=== TRAINER_NONE ===\n",
        "=== TRAINER_NONE ===\nDouble Battle: No\n",
    );
    assert_eq!(refused(&folder, &double), None);
    folder.edit(PARTIES, "Music: Calm\n", "Battle Type: Singles\n");
    assert_eq!(
        refused(&folder, &double).as_deref(),
        REFUSED,
        "this one says it another way"
    );
}

#[test]
fn a_line_added_at_the_very_end_of_a_party_file_starts_a_new_one() {
    let mut folder = expansion();
    let short = "=== TRAINER_NONE ===\nClass: Diver\n\n=== TRAINER_WREN ===\nName: WREN";
    folder.put(PARTIES, short);
    folder.stage(&diver()).expect("stage");
    assert_eq!(folder.text(PARTIES), format!("{short}\nClass: Diver\n"));
}

#[test]
fn a_party_file_part_that_a_build_or_a_comment_splits_is_left_alone() {
    let class = "Class: Lamplighter\n";
    let shown = "=== TRAINER_NONE ===\nClass: Diver\n";
    for (from, to) in [
        // Whether the class still belongs to this trainer is up to the file's tool.
        (class, "/* was\n\nClass: Diver */\nClass: Lamplighter\n"),
        (class, "/* was\nDiver */ Class: Lamplighter\n"),
        (class, "  Class: Lamplighter\n"),
        (class, "#ifdef DARK\nClass: Lamplighter\n#endif\n"),
        (class, "#ifdef DARK\nMusic: Calm\n\n#endif\n"),
        (
            "=== TRAINER_WREN ===\nName: WREN\n",
            "#if DARK\n=== TRAINER_WREN ===\nName: WREN\n",
        ),
        ("Mothling\nLevel: 5\n", "Mothling\nLevel: 5\n\n/* oops\n"),
    ] {
        let mut folder = expansion();
        folder.edit(PARTIES, "=== TRAINER_NONE ===\n", shown);
        // The first copy of these lines is inside the comment at the top.
        let whole = folder.text(PARTIES).to_string();
        let at = whole.rfind(from).expect("there");
        let (head, tail) = whole.split_at(at);
        folder.put(PARTIES, head.to_string() + &tail.replacen(from, to, 1));
        assert_eq!(refused(&folder, &diver()).as_deref(), REFUSED, "{to}");
    }
    let mut folder = expansion();
    folder.edit(PARTIES, class, "/* was\nDiver */\nClass: Lamplighter\n");
    assert_eq!(refused(&folder, &diver()), None, "no empty line");
}

#[test]
fn a_c_value_that_something_below_may_set_again_is_not_changed() {
    let last = "        .party = NO_ITEM_DEFAULT_MOVES(sParty_Wren),\n";
    let first = "        .partyFlags = 0,\n";
    let whole = "    },\n};\n";
    let plain = ".trainerPic = TRAINER_PIC_LAMPLIGHTER,";
    let below = |line: &str| format!("{last}        {line}\n");
    for (from, to, blocker) in [
        (last, below("DEEP_DIVER"), Some("DEEP_DIVER")),
        (last, below("DEEP_DIVER(1),"), Some("DEEP_DIVER")),
        (last, below("#include \"diver.h\""), Some("diver.h")),
        (
            last,
            below("\n#if DARK\nDEEP_DIVER\n#endif"),
            Some("DEEP_DIVER"),
        ),
        (last, below(".items[0] = ITEM_NONE,"), Some(".items[0]")),
        (last, below(".extra = 1 DEEP_DIVER"), Some("DEEP_DIVER")),
        (last, below(".extra = F(1) DEEP_DIVER"), Some("DEEP_DIVER")),
        (last, below(".extra = (u8) DIVER | (u8) A,"), None),
        (last, below(".extra = A | F(B) | C,"), None),
        (plain, format!("{plain} DEEP_DIVER,"), Some("DEEP_DIVER")),
        // The value below these wins.
        (first, format!("{first}        DEEP_DIVER,\n"), None),
        (first, format!("#include \"diver.h\"\n{first}"), None),
        (last, below("#define DIVER 1"), None),
        (last, below(".extra = DEEP_DIVER(1, 2),"), None),
        // The same for the whole trainer.
        (
            whole,
            "    },\n    ALL_DIVERS\n};\n".into(),
            Some("ALL_DIVERS"),
        ),
        (
            whole,
            "    },\n#include \"more.h\"\n};\n".into(),
            Some("more.h"),
        ),
        (
            whole,
            "    },\n    [TRAINER_NONE ... TRAINER_WREN] = {0},\n};\n".into(),
            Some("..."),
        ),
        (whole, "    },\n    [5] = {0},\n};\n".into(), None),
    ] {
        let mut folder = emerald();
        let known = "#define A 1\n#define B 1\n#define C 1\n#define DIVER 1\n#define F(x) x\n#define DEEP_DIVER(a, b) a\n";
        folder.put("include/known.h", known);
        folder.edit(TABLE, from, &to);
        let lines = folder.text(TABLE).lines().map(String::from);
        let line = blocker.and_then(|b| lines.into_iter().position(|l| l.contains(b)));
        let found = folder.stage(&diver()).err().unwrap_or_default();
        let said: Vec<_> = found
            .iter()
            .map(|p| p.constraints["line"].clone())
            .collect();
        let want: Vec<_> = line.iter().map(|n| (n + 1).to_string()).collect();
        assert_eq!(said, want, "{to} {found:?}");
        // It can still be looked at.
        read(&folder, "trainers", "TRAINER_WREN");
    }
}

/// Which line a change is refused for, by a word on it.
fn refused_for(folder: &Folder, change: &AuthoringMutation, path: &str, word: Option<&str>) {
    let mut lines = folder.text(path).lines();
    let want = word.and_then(|word| lines.position(|line| line.contains(word)));
    let found = folder.clone().stage(change).err().unwrap_or_default();
    let said: Vec<_> = found
        .iter()
        .map(|p| p.constraints["line"].clone())
        .collect();
    let want: Vec<_> = want.iter().map(|n| (n + 1).to_string()).collect();
    assert_eq!(said, want, "{word:?} {found:?}");
}

const NUMBERS: &str = "#define TRAINER_WREN_B TRAINER_WREN\n#define TRAINER_OTHER 2\n#define TRAINER_ODD (TRAINER_WREN * 2)\n#ifdef DARK\n#define TRAINER_SHIFTS 1\n#else\n#define TRAINER_SHIFTS 2\n#endif\n";

#[test]
fn a_trainer_listed_again_under_another_name_is_not_changed() {
    for (key, same) in [
        ("TRAINER_WREN_B", true),
        ("1", true),
        ("TRAINER_NONE + 1", true),
        ("(TRAINER_WREN)", true),
        ("TRAINER_SHIFTS", true),
        // Nobody can say which number these are.
        ("TRAINER_ODD", true),
        ("TRAINER_NOWHERE", true),
        ("TRAINER_OTHER", false),
        ("TRAINER_WREN + 1", false),
        ("5", false),
    ] {
        let mut folder = emerald();
        folder.put("include/constants/more.h", NUMBERS);
        let entry = format!("    [{key}] = {{ .trainerClass = TRAINER_CLASS_LAMPLIGHTER }},\n");
        folder.edit(TABLE, "\n};\n", &format!("\n{entry}}};\n"));
        let below = format!("[{key}] =");
        refused_for(&folder, &diver(), TABLE, same.then_some(&below));
        read(&folder, "trainers", "TRAINER_WREN");
        // C keeps the last one, so an earlier one changes nothing.
        let mut above = emerald();
        above.put("include/constants/more.h", NUMBERS);
        above.edit(
            TABLE,
            "    [TRAINER_NONE]",
            &format!("{entry}    [TRAINER_NONE]"),
        );
        refused_for(&above, &diver(), TABLE, None);
    }
    for (name, same) in [
        ("TRAINER_WREN_B", true),
        ("TRAINER_NOWHERE", true),
        ("TRAINER_OTHER", false),
    ] {
        let mut folder = expansion();
        folder.put("include/constants/more.h", NUMBERS);
        let again = format!("\n=== {name} ===\nName: WREN\nClass: Lamplighter\n");
        folder.put(PARTIES, folder.text(PARTIES).to_string() + &again);
        refused_for(&folder, &diver(), PARTIES, same.then_some(name));
    }
    let mut more = expansion();
    more.put(
        PARTIES,
        more.text(PARTIES).to_string() + "\n#include \"more.party\"\n",
    );
    refused_for(&more, &diver(), PARTIES, Some("more.party"));
}

#[test]
fn a_macro_that_sets_the_same_field_after_a_comma_is_noticed() {
    let class = "TRAINER_CLASS_LAMPLIGHTER";
    for (define, value, blocks) in [
        ("STUFF 0, .trainerClass = CLASS", "STUFF", true),
        ("STUFF(n) n, .trainerClass = CLASS", "STUFF(1)", true),
        (
            "STUFF 0, MORE\n#define MORE 1, .trainerClass = CLASS",
            "STUFF",
            true,
        ),
        ("STUFF (0), [1] = {0}", "STUFF", true),
        ("STUFF 0, UNKNOWN", "STUFF", true),
        ("STUFF 0, .trainerClass = CLASS", "ID(STUFF)", true),
        // Others next to it are how many of these tables are written.
        ("STUFF(p) { .a = p }, .partySize = 1", "STUFF(1)", false),
        ("STUFF F(0, 1)", "STUFF", false),
        ("STUFF {0, 1}", "STUFF", false),
        ("STUFF 0, .trainerClass = CLASS", "{ STUFF }", false),
        // Nothing says what this one is.
        ("OTHER 0", "STUFF", true),
    ] {
        let define = format!("#define {}\n", define.replace("CLASS", class));
        for header in [None, Some("include/constants/stuff.h")] {
            let mut folder = emerald();
            let ai = ".aiFlags = AI_SCRIPT_CHECK_BAD_MOVE";
            folder.edit(TABLE, ai, &format!(".aiFlags = {value}"));
            match header {
                Some(header) => folder.put(header, define.clone()),
                None => folder.edit(TABLE, "const struct", &format!("{define}const struct")),
            }
            let word = format!(".aiFlags = {value}");
            refused_for(&folder, &diver(), TABLE, blocks.then_some(&word));
        }
    }
    // Writing over the macro would lose the rest of it.
    let mut own = emerald();
    own.edit(
        TABLE,
        "const struct",
        "#define TRAINER_CLASS_ODD 1, .extra = 2\nconst struct",
    );
    own.edit(TABLE, &format!("= {class}"), "= TRAINER_CLASS_ODD");
    refused_for(&own, &diver(), TABLE, Some("= TRAINER_CLASS_ODD"));
    // One trainer's value can hold the whole of the next one.
    let mut next = emerald();
    let define = "#define PAIR { 0 }, [TRAINER_WREN] = { 0 }\nconst struct";
    next.edit(TABLE, "const struct", define);
    next.put("include/constants/more.h", NUMBERS);
    next.edit(TABLE, "\n};\n", "\n    [TRAINER_OTHER] = PAIR,\n};\n");
    refused_for(&next, &diver(), TABLE, Some("[TRAINER_OTHER]"));
}

/// One row for each place a macro a trainer uses can be defined, or not be found at all.
#[test]
fn a_macro_that_may_set_the_class_again_is_found_wherever_it_is() {
    let sets = "#define PARTY_OF(x) x, .trainerClass = TRAINER_CLASS_LAMPLIGHTER\n";
    let does_not = "#define PARTY_OF(x) { .NoItemDefaultMoves = x }\n";
    let party = "NO_ITEM_DEFAULT_MOVES(sParty_Wren)";
    let answer = |to: &str, path: &str, text: &str| {
        let mut folder = emerald();
        folder.edit(TABLE, party, to);
        if !path.is_empty() {
            let old = folder.files.get(path).cloned().unwrap_or_default();
            folder.put(path, String::from_utf8(old).expect("text") + text);
        }
        refused(&folder, &diver())
    };
    let used = "PARTY_OF(sParty_Wren)";
    let mut wrong = Vec::new();
    for (what, to, path, text, stops) in [
        ("nothing new", party, "", "", false),
        (
            "in the constants",
            used,
            "include/constants/a.h",
            sets,
            true,
        ),
        (
            "in a folder in the constants",
            used,
            "include/constants/more/a.h",
            sets,
            true,
        ),
        ("in another header", used, "include/data.h", sets, true),
        (
            "in a header beside the C code",
            used,
            "src/data/a.h",
            sets,
            true,
        ),
        (
            "in the C file with the table",
            used,
            "src/data.c",
            &format!("{sets}#include \"data/trainers.h\"\n"),
            true,
        ),
        (
            "over two lines",
            used,
            "include/data.h",
            "#define PARTY_OF(x) x, \\\n  .trainerClass = 1\n",
            true,
        ),
        (
            "through another macro",
            used,
            "include/data.h",
            &format!(
                "{}#define PARTY_OF(x) INNER(x)\n",
                sets.replace("PARTY_OF", "INNER")
            ),
            true,
        ),
        (
            "one that sets nothing more",
            used,
            "include/data.h",
            does_not,
            false,
        ),
        (
            "in a C file of its own",
            party,
            "src/other.c",
            &sets.replace("PARTY_OF", "NO_ITEM_DEFAULT_MOVES"),
            false,
        ),
        ("nowhere", used, "", "", true),
        ("nowhere, without brackets", "PARTY_OF_WREN", "", "", true),
        ("a variable", "sParty_Wren", "", "", false),
        (
            "a name an enum has",
            "PARTY_OF_WREN",
            "include/data.h",
            "enum { PARTY_OF_WREN };\n",
            false,
        ),
    ] {
        let got = answer(to, path, text);
        if got.is_some() != stops {
            wrong.push(format!("{what}: {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_party_file_whose_words_could_mean_something_else_is_not_changed() {
    let macros = "#define Lamplighter Diver\n";
    let block = "=== TRAINER_WREN ===\nName: WREN\n";
    let mut wrong = Vec::new();
    for (what, from, to, stops) in [
        ("nothing new", block, block.to_string(), false),
        ("its own #define", "/*\n", format!("{macros}/*\n"), true),
        (
            "a #define of the new word",
            "/*\n",
            "#define Diver 1\n/*\n".into(),
            true,
        ),
        (
            "a #define of another word",
            "/*\n",
            "#define Heron 1\n/*\n".into(),
            false,
        ),
        (
            "a header with one",
            "/*\n",
            "#include \"party.h\"\n/*\n".into(),
            true,
        ),
        (
            "a line that isn't a value",
            block,
            format!("{block}SOME_MACRO\n"),
            true,
        ),
    ] {
        let mut folder = expansion();
        folder.put("include/party.h", macros);
        let whole = folder.text(PARTIES).to_string();
        let at = if from == block {
            whole.rfind(block)
        } else {
            Some(0)
        };
        let (head, tail) = whole.split_at(at.expect("there"));
        folder.put(PARTIES, head.to_string() + &tail.replacen(from, &to, 1));
        let got = refused(&folder, &diver());
        if got.is_some() != stops {
            wrong.push(format!("{what}: {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
