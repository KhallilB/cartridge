use super::*;
use crate::adapters::decomp_gen3::tests::emerald;

const PATH: &str = "include/constants/made_up.h";

fn added(text: &str) -> Result<String, String> {
    let mut folder = emerald();
    folder.put(PATH, text);
    let source = Source::open(&folder).expect("open");
    add(&source, PATH, "COUNT", "NEW")
        .map(|a| a.text)
        .map_err(|p| p[0].message.clone())
}

#[test]
fn a_name_takes_the_next_number_in_each_way_of_counting() {
    for (before, after) in [
        ("#define A 0\n#define COUNT 1\n", "#define A 0\n#define NEW 1\n#define COUNT 2\n"),
        ("#define COUNT      0x1F // all\r\n", "#define NEW        0x1F\r\n#define COUNT      0x20 // all\r\n"),
        ("#define A 6\n#define COUNT (A + 1)\n", "#define A 6\n#define NEW (A + 1)\n#define COUNT (NEW + 1)\n"),
        ("#define OLD_COUNT 3\n#define COUNT OLD_COUNT\n#define AFTER (COUNT + 2)\n", "#define NEW 3\n#define OLD_COUNT 4\n#define COUNT OLD_COUNT\n#define AFTER (COUNT + 2)\n"),
        ("enum Kind {\n    A,\n    COUNT_OLD,\n    COUNT = COUNT_OLD,\n    Z = COUNT,\n};\n", "enum Kind {\n    A,\n    NEW,\n    COUNT_OLD,\n    COUNT = COUNT_OLD,\n    Z = COUNT,\n};\n"),
        ("enum { A, COUNT };\n", "enum { A, NEW, COUNT };\n"),
        ("enum { A, COUNT };\nint gAll[] = { A, COUNT };\n", "enum { A, NEW, COUNT };\nint gAll[] = { A, COUNT };\n"),
    ] {
        assert_eq!(added(before).as_deref(), Ok(after));
    }
}

#[test]
fn a_count_that_cannot_be_followed_is_refused() {
    for text in [
        "#define COUNT (A * 2)\n",
        "#define COUNT COUNT\n",
        "#if X\n#define COUNT 1\n#else\n#define COUNT 2\n#endif\n",
        "enum { A, COUNT = 9 };\n",
        "#ifdef X\n#define COUNT 1\n#endif\n",
        "// #define COUNT 1\n",
        "enum { A, #if X\n B,\n#endif\n COUNT };\n",
        "enum { B = UNKNOWN, COUNT };\n",
    ] {
        assert!(added(text).is_err(), "{text}");
    }
}

#[test]
fn a_name_another_file_also_counts_is_not_added() {
    for other in ["#define NEW 7\n", "#define COUNT 1\n"] {
        let mut folder = emerald();
        folder.put(PATH, "#define COUNT 1\n");
        folder.put("include/constants/other.h", other);
        let source = Source::open(&folder).expect("open");
        assert!(add(&source, PATH, "COUNT", "NEW").is_err(), "{other}");
    }
}
