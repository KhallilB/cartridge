use super::*;

fn found<'a>(text: &'a str, blocks: &'a [Block]) -> Vec<(&'a str, &'a str)> {
    let part = |b: &'a Block| (b.label.as_str(), text.get(b.span.clone()).expect("inside"));
    blocks.iter().map(part).collect()
}

#[test]
fn comments_and_quoted_text_are_blank_and_the_rest_stays_in_place() {
    for (text, want) in [
        ("a /* b\r\nc */ d\n", "a     \r\n     d\n"),
        ("a @ b\nc # d\ne // f\n", "a    \nc    \ne     \n"),
        ("a \"b\\\"c\" d\n", "a        d\n"),
        ("a \"\" b\n", "a    b\n"),
        ("a \"b\nc \"d\"\n", "a   \nc    \n"),
        ("a /* b", "a     "),
    ] {
        assert_eq!(mask_asm(text), want, "{text:?}");
    }
    let accented = "x \"\u{e9}\\\u{e9}\" y\n";
    assert_eq!(mask_asm(accented), "x         y\n");
}

#[test]
fn a_block_ends_at_its_last_line_before_the_next_label() {
    let text = ":\nFen_A::\n\tlock @ Not_This:\n\n\t.align 2\n@ about B\nFen_B:\n.Linside:\n\t.align 2\n\tend\n\n";
    assert_eq!(
        found(text, &asm_blocks(text)),
        [
            ("Fen_A", "Fen_A::\n\tlock @ Not_This:\n"),
            ("Fen_B", "Fen_B:\n.Linside:\n\t.align 2\n\tend\n"),
        ]
    );
}

#[test]
fn poryscript_blocks_are_found_with_their_keyword_and_brackets() {
    let text = "const X = 1\nscript Fen_A { if (x) { lock } }\nscript(local) Fen_B { end }\n\
        text Fen_C { \"}\" }\nraw `\nFen_D::\n\tend\n`\nother Fen_E { }\nraw `Fen_H::\n\tend\n`\n{ }\nFen_F { }\nmart Fen_G { }\n";
    assert_eq!(
        found(text, &pory_blocks(text)),
        [
            ("Fen_A", "script Fen_A { if (x) { lock } }"),
            ("Fen_B", "script(local) Fen_B { end }"),
            ("Fen_C", "text Fen_C { \"}\" }"),
            ("Fen_D", "Fen_D::\n\tend\n"),
            ("Fen_H", "Fen_H::\n\tend\n"),
            ("Fen_G", "mart Fen_G { }"),
        ]
    );
}

#[test]
fn a_label_is_found_with_its_own_block() {
    let text = "Fen_A::\n\tlock\nFen_B::\n\tend\n";
    let file = ScriptFile {
        path: "a.inc".into(),
        text: text.into(),
        blocks: asm_blocks(text),
    };
    let all = ScriptFiles {
        files: vec![file],
        labels: ["Fen_A", "Fen_B"].map(|label| (label.into(), 0)).into(),
    };
    let (_, block) = all.find("Fen_B").expect("there");
    assert_eq!(text.get(block.span.clone()), Some("Fen_B::\n\tend\n"));
    assert!(all.find("Fen_C").is_none());
}
