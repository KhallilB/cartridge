use super::*;

fn charmap(letters: &str, escapes: &str) -> Charmap {
    Charmap {
        letters: letters.chars().collect(),
        escapes: escapes.chars().collect(),
        codes: ["HERO", "SHADE"].map(String::from).into(),
    }
}

#[test]
fn text_is_written_only_with_what_the_folder_defines() {
    let all = charmap("ab \u{201c}\u{201d}\t$}", "np");
    for (text, want) in [
        ("a b", Ok("a b")),
        ("a\nb", Ok("a\\nb")),
        ("a\\pb", Ok("a\\pb")),
        ("a\\lb", Err(("\\", 1))),
        ("a\\", Err(("\\", 1))),
        ("\"a\" \"b\"", Ok("\u{201c}a\u{201d} \u{201c}b\u{201d}")),
        ("{HERO}a", Ok("{HERO}a")),
        ("a{SHADE b 2}b", Ok("a{SHADE b 2}b")),
        ("{SHADE  b}", Err(("{", 0))),
        ("{SHADE }", Err(("{", 0))),
        ("{SHADE \"}", Err(("{", 0))),
        ("{OTHER}", Err(("{", 0))),
        ("{HERO", Err(("{", 0))),
        ("a}", Err(("}", 1))),
        ("a$", Err(("$", 1))),
        ("a\tb", Err(("\t", 1))),
        ("ac", Err(("c", 1))),
    ] {
        let found = all.encode("/fields/text", text);
        match want {
            Ok(want) => assert_eq!(found.ok().as_deref(), Some(want), "{text:?}"),
            Err((letter, at)) => {
                let problems = found.expect_err(text);
                assert_eq!(problems[0].code, "UNENCODABLE_TEXT_CHAR", "{text:?}");
                assert_eq!(problems[0].constraints["char"], letter, "{text:?}");
                assert_eq!(problems[0].constraints["index"], at.to_string());
            }
        }
    }
    let plain = charmap("ab", "");
    for text in ["a\nb", "\"a\""] {
        assert!(plain.encode("/fields/text", text).is_err(), "{text:?}");
    }
}

#[test]
fn a_name_is_one_line_of_plain_letters() {
    let all = charmap("ab", "n");
    assert_eq!(
        all.encode_name("/fields/name", "abab", 4).ok().as_deref(),
        Some("abab")
    );
    for (name, what) in [("a\nb", "\n"), ("a\\nb", "\\"), ("{HERO}", "{")] {
        let problems = all.encode_name("/fields/name", name, 10).expect_err(name);
        assert_eq!(problems[0].constraints["char"], what);
    }
    for name in ["", "ababa"] {
        let problems = all.encode_name("/fields/name", name, 4).expect_err(name);
        assert_eq!(problems[0].code, "NAME_LENGTH");
    }
}

#[test]
fn only_what_is_between_quotes_is_read_as_text() {
    for (literals, want) in [
        ("\"ab\"", "ab"),
        ("\"a\"\n    \"b\"", "ab"),
        ("\"a\\nb\\pc\"", "a\nb\\pc"),
        ("\"\"", ""),
    ] {
        assert_eq!(decode(literals), want);
    }
}
