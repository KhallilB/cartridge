use super::*;

fn appended(text: &str, item: &str) -> Result<String, String> {
    let source = CSource::scan("a.h", text).map_err(|e| e.1.to_string())?;
    let table = Table::find(&source, "gList").map_err(|e| e[0].message.clone())?;
    let mut edits = Edits::default();
    table
        .append(&mut edits, item)
        .map_err(|e| e[0].message.clone())?;
    edits.apply(text).ok_or("overlap".into())
}

#[test]
fn an_item_goes_after_the_last_one_in_the_lists_own_style() {
    for (before, after) in [
        (
            "int gList[] = {\n\t[A] = 1, // one\n};",
            "int gList[] = {\n\t[A] = 1, // one\n\t[B] = 2,\n};",
        ),
        (
            "int gList[] = {\r\n  [A] = 1\r\n};",
            "int gList[] = {\r\n  [A] = 1,\r\n  [B] = 2,\r\n};",
        ),
        (
            "int gList[] = { [A] = 1, };",
            "int gList[] = { [A] = 1, [B] = 2 };",
        ),
        (
            "int gList[] = { [A] = 1 };",
            "int gList[] = { [A] = 1, [B] = 2 };",
        ),
        (
            "extern int gList[];\nint gList[N][2] = {};",
            "extern int gList[];\nint gList[N][2] = { [B] = 2 };",
        ),
    ] {
        assert_eq!(appended(before, "[B] = 2").as_deref(), Ok(after));
    }
}

#[test]
fn a_list_that_depends_on_the_build_is_refused() {
    for text in [
        "#if A\nint gList[] = { 1 };\n#endif",
        "int gList[] = { 1 };\nint gList[] = { 2 };",
        "int gList[] = {\n  1,\n#if A\n  2,\n#endif\n};",
        "int gList[] = {\n  1,\n#if A\n  2 };\n#else\n };\n#endif",
        "int gOther[] = { 1 };",
        "// int gList[] = { 1 };",
        "int gList[] = { (1 };",
    ] {
        assert!(appended(text, "3").is_err(), "{text}");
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

#[test]
fn an_item_goes_before_a_note_that_ends_the_list_but_not_after_a_condition() {
    let noted = "int gList[] = {\n\t[A] = 1,\n/* the end */ };";
    let want = "int gList[] = {\n\t[A] = 1, [B] = 2\n/* the end */ };";
    assert_eq!(appended(noted, "[B] = 2").as_deref(), Ok(want));
    let empty = "int gList[] = {\n\t1,\n#if X\n#endif\n};";
    let why = appended(empty, "2").expect_err("refused");
    assert!(why.contains("ends inside #if"), "{why}");
    let more = "int gList[] = {\n\t1,\n#include \"more.h\"\n};";
    let why = appended(more, "2").expect_err("refused");
    assert!(why.contains("ends with a #include line"), "{why}");
    let part = "struct A gList = {\n\t.a = 1,\n\t.b.c = 2,\n};";
    let want = "struct A gList = {\n\t.a = 1,\n\t.b.c = 2,\n\t.d = 3,\n};";
    assert_eq!(appended(part, ".d = 3").as_deref(), Ok(want));
}

#[test]
fn a_statement_is_the_whole_one_that_declares_or_defines_the_name() {
    for (text, defines, want) in [
        ("#include \"b.h\"\nint gA = 1;", true, "int gA = 1;"),
        (
            "int gB;\nint gA =\n#define Z 1\n Z;",
            true,
            "int gA =\n#define Z 1\n Z;",
        ),
        (
            "struct {\n#if X\n int a;\n#endif\n int b; } gA = { 1 };",
            true,
            "struct {\n#if X\n int a;\n#endif\n int b; } gA = { 1 };",
        ),
        (
            "struct { int gA; } b = { 1 };\nint gA = 1;",
            true,
            "int gA = 1;",
        ),
        ("int gB = gA;\nint gA = 1;", true, "int gA = 1;"),
        (
            "extern int gA[];\nint gA[] = { 1 };",
            true,
            "int gA[] = { 1 };",
        ),
        (
            "extern int gA[];\nint gA[] = { 1 };",
            false,
            "extern int gA[];",
        ),
    ] {
        let source = CSource::scan("x.h", text).expect("scan");
        let span = statement(&source, "gA", defines).expect(text);
        assert_eq!(&text[span], want);
    }
}

#[test]
fn a_function_right_above_is_not_part_of_a_statement() {
    let made = "struct __attribute__((packed)) { int a; } gA = { 1 };";
    for (above, whole) in [
        ("void F(void) { int x = 1; }\n", "int gA[] = { 1 };"),
        (
            "void F(void) { }\nint G(int b) { return b; }\n",
            "int gA = 1;",
        ),
        ("struct B *F(int (*g)(void)) { return 0; }\n", "int gA = 1;"),
        ("", "struct A { int a; } gA = { 1 };"),
        ("", "struct ALIGNED(4) { int a; } gA = { 1 };"),
        ("", "struct B gA = (struct B) { 1 };"),
        ("", made),
    ] {
        let text = format!("{above}{whole}");
        let source = CSource::scan("x.h", &text).expect("scan");
        let span = statement(&source, "gA", true).expect(whole);
        assert_eq!(&text[span], whole);
    }
    let text = "void gA(void) { int x = 1; }\nextern int gB;\nextern int gA[];";
    let source = CSource::scan("x.h", text).expect("scan");
    let span = statement(&source, "gA", false).expect("the last one");
    assert_eq!(&text[span], "extern int gA[];");
}

#[test]
fn nothing_is_added_after_a_macro_that_may_end_the_list() {
    for list in [
        "int gList[] = {\n\t[A] = 1,\n\tMORE\n};",
        "int gList[] = {\n\t[A] = 1,\n\tMORE(2),\n};",
        "int gList[] = { MORE };",
    ] {
        let why = appended(list, "[B] = 2").expect_err(list);
        assert!(why.contains("macro"), "{why}");
    }
    let why = appended("int gList[] = { 1 };", "[B] = 2").expect_err("refused");
    assert!(why.contains("an item without a name"), "{why}");
    let braces = appended("int gList[] = { { 1 } };", "[B] = { 2 }");
    assert_eq!(
        braces.as_deref(),
        Ok("int gList[] = { { 1 }, [B] = { 2 } };")
    );
    let plain = appended("int gList[] = { ONE };", "TWO");
    assert_eq!(plain.as_deref(), Ok("int gList[] = { ONE, TWO };"));
}

#[test]
fn a_statement_that_is_not_whole_is_refused_for_what_is_wrong_with_it() {
    for (text, why) in [
        (
            "#if X\nconst int\n#else\nint\n#endif\ngA[] = { 1 };",
            "line goes through it",
        ),
        (
            "int\n#if X\nconst\n#endif\ngA[] = { 1 };",
            "line goes through it",
        ),
        (
            "int gA[] = { 1\n#if X\n};\n#else\n, 2 };\n#endif",
            "gA depends on #if",
        ),
        ("#if X\nint gA[] = { 1 };\n#endif", "gA depends on #if"),
        ("int gA[] = { 1 };\nint gA[] = { 2 };", "gA is here 2 times"),
        ("int gB[] = { gA };", "gA isn't here"),
    ] {
        let source = CSource::scan("x.h", text).expect("scan");
        let found = statement(&source, "gA", true).expect_err(text);
        assert!(
            found[0].message.contains(why),
            "{text}: {}",
            found[0].message
        );
    }
    let text = "CHECK(1)\n#define B 2\nint gA[] = { B };";
    let source = CSource::scan("x.h", text).expect("scan");
    let span = statement(&source, "gA", true).expect("a macro's call is whole");
    assert_eq!(&text[span], "int gA[] = { B };");
}

#[test]
fn brackets_closed_over_and_over_are_read_once() {
    let text = format!("{}\nint gA = 1;", ") {} ".repeat(60_000));
    let source = CSource::scan("x.h", &text).expect("scan");
    let started = std::time::Instant::now();
    let _ = statement(&source, "gA", true);
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(2), "took {took:?}");
}
