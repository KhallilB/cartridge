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

#[test]
fn a_list_is_not_confused_with_one_inside_a_function() {
    let text = "void F(void) { int gList[] = { 1 }; }\nint gList[] = { 2, 3 };";
    let source = CSource::scan("x.h", text).expect("scan");
    let table = Table::find(&source, "gList").expect("list");
    assert_eq!(table.list.entries.len(), 2);
}

#[test]
fn an_entry_is_found_only_by_its_whole_key_and_only_once() {
    let text = "int gList[] = { [A + 1] = 1, [B] 2 + 3, [C] = 4, [D] = 5, [D] = 6 };";
    let source = CSource::scan("x.h", text).expect("scan");
    let table = Table::find(&source, "gList").expect("list");
    assert!(table.entry("A").expect("not there").is_none());
    assert!(table.entry("A + 1").expect("plain").is_some());
    assert!(table.entry("B").expect("not there").is_none());
    let entry = table.entry("C").expect("plain").expect("there");
    assert_eq!(table.text(entry), "4");
    assert!(table.entry("D").is_err(), "set twice");
}

#[test]
fn a_value_with_more_around_its_list_or_a_condition_inside_is_refused() {
    let text = "int gList[] = {\n [A] = { .x = 1 } + 2,\n [B] = { .x = 1\n#if BIG\n + 2\n#endif\n , .y = 3 },\n [C] = 7 };";
    let source = CSource::scan("x.h", text).expect("scan");
    let table = Table::find(&source, "gList").expect("list");
    let entry = |key: &str| table.entry(key).expect("plain").expect("there").clone();
    assert!(table.fields(&entry("A")).is_err());
    assert!(table.fields(&entry("C")).is_err());
    let fields = table.fields(&entry("B")).expect("a list");
    assert!(find_entry(&source, &fields, "x").is_err());
    assert!(find_entry(&source, &fields, "y").expect("plain").is_some());
}
