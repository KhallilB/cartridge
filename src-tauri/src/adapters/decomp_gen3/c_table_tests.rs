use super::*;

fn count(text: &str) -> Option<usize> {
    let source = CSource::scan("a.h", text).ok()?;
    let table = Table::find(&source, "gList").ok()?;
    Some(table.list.entries.len())
}

#[test]
fn a_list_is_found_past_its_declaration_and_nested_values() {
    let text =
        "extern int gList[];\n// int gList[] = {\nint gList[N][2] = { [A] = {1, F(2, 3)}, 4, };";
    assert_eq!(count(text), Some(2));
}

#[test]
fn a_list_that_depends_on_the_build_is_refused() {
    for text in [
        "#if A\nint gList[] = { 1 };\n#endif",
        "int gList[] = { 1 };\nint gList[] = { 2 };",
        "int gList[] = {\n  1,\n#if A\n  2 };\n#else\n };\n#endif",
        "int gOther[] = { 1 };",
        "// int gList[] = { 1 };",
        "int gList[] = { (1 };",
    ] {
        assert_eq!(count(text), None, "{text}");
    }
}

#[test]
fn an_entry_that_depends_on_the_build_is_not_found_as_if_it_were_certain() {
    let text = "int gList[] = {\n  [A] = 1,\n#if BIG\n  [B] = 2,\n#endif\n  [C] = 3,\n};";
    let source = CSource::scan("x.h", text).expect("scan");
    let table = Table::find(&source, "gList").expect("list");
    assert!(table.entry("A").expect("plain").is_some());
    let problems = table.entry("B").expect_err("conditional");
    assert!(
        problems[0].message.contains("x.h:4"),
        "{}",
        problems[0].message
    );
}
