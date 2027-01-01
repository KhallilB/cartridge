use super::*;
use TokenKind::*;

#[test]
fn braces_in_comments_text_and_directives_are_not_code() {
    let text = "/* { */ a // {\n\"{\\\"{\" '{' '\\'' {\n#define B \\\n  {\n#error don't\n}";
    let source = CSource::scan(text).expect("scan");
    let kinds: Vec<_> = source.tokens.iter().map(|t| t.kind).collect();
    assert_eq!(
        kinds,
        [
            Name,
            Text,
            Char,
            Char,
            Mark(b'{'),
            Directive,
            Directive,
            Mark(b'}')
        ]
    );
}

#[test]
fn an_include_guard_is_not_a_condition_but_other_ifs_are() {
    let inside = |text: &str| {
        let source = CSource::scan(text).expect("scan");
        source
            .tokens
            .iter()
            .filter(|t| t.kind == Name)
            .map(|t| t.conditions)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        inside("#ifndef A\n#define A\nx\n#if B\ny\n#endif\n#endif\n"),
        [0, 1]
    );
    assert_eq!(
        inside("#ifndef A\n#define A\nx\n#else\ny\n#endif\n"),
        [1, 1]
    );
    assert_eq!(inside("#ifndef A\n#define A\nx\n#endif\ny\n"), [1, 0]);
}

#[test]
fn unfinished_code_is_an_error() {
    for text in ["/* a", "\"a\n\"", "'a", "#if A\n", "#endif", "\"a\\"] {
        assert!(CSource::scan(text).is_err(), "{text:?}");
    }
}

#[test]
fn conditions_inside_conditions_do_not_take_long() {
    let text = "#if A\n".repeat(40_000) + "x\n" + &"#endif\n".repeat(40_000);
    let started = std::time::Instant::now();
    let source = CSource::scan(&text).expect("scan");
    assert!(source.tokens.iter().any(|t| t.built == Built::Maybe));
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(2), "{took:?}");
}
