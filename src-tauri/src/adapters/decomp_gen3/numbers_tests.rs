use super::*;

fn symbols(text: &str) -> Symbols {
    let mut all = Symbols::default();
    all.add(&CSource::scan(text).expect("scan"));
    all
}

#[test]
fn numbers_follow_sums_and_enums_and_stay_unknown_otherwise() {
    let all = symbols(
        "#define A 5 // five\n#define B (A + 0x10)\n#define C B - 1\n#define D (1 << 3)\n#define F(x) x\n#define G\n#define H H\n\
         #if X\n#define I 1\n#else\n#define I 2\n#endif\n\
         enum Kind { K0, K1 = 7, K2, /* K9 */ K3 = (K2 + 1), K_END };",
    );
    for (name, number) in [
        ("A", 5),
        ("B", 21),
        ("C", 20),
        ("K0", 0),
        ("K1", 7),
        ("K2", 8),
        ("K3", 9),
        ("K_END", 10),
    ] {
        assert_eq!(all.number(name), Some(number), "{name}");
    }
    for name in ["D", "H", "I"] {
        assert!(all.has(name));
        assert_eq!(all.number(name), None, "{name}");
    }
    for name in ["F", "G", "K9", "Kind"] {
        assert!(!all.has(name), "{name}");
    }
}

#[test]
fn a_long_enum_is_counted() {
    let names: Vec<_> = (0..3000).map(|n| format!("M{n}")).collect();
    let all = symbols(&format!(
        "enum {{ {} }};\n#define NEXT (M2999 + 2)",
        names.join(", ")
    ));
    assert_eq!(all.number("NEXT"), Some(3001));
}

#[test]
fn names_that_multiply_are_given_up_on() {
    let mut text = String::from("#define A0 1\n");
    for n in 1..=8 {
        let sum = vec![format!("A{}", n - 1); 8].join(" + ");
        text.push_str(&format!("#define A{n} {sum}\n"));
    }
    let all = symbols(&text);
    let started = std::time::Instant::now();
    assert_eq!(all.number("A3"), Some(512));
    assert_eq!(all.number("A8"), None);
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
}

#[test]
fn numbers_are_read_as_c_reads_them() {
    for (word, number) in [
        ("010", Some(8)),
        ("0", Some(0)),
        ("0x1F", Some(31)),
        ("7u", Some(7)),
        ("08", None),
        ("0x-5", None),
        ("0x+5", None),
        ("-5", None),
        ("+5", None),
        ("", None),
    ] {
        assert_eq!(parse_number(word), number, "{word}");
    }
}

#[test]
fn numbers_after_a_name_some_builds_lack_are_unknown_until_one_is_set() {
    let all = symbols(
        "enum { A, B,\n#ifdef X\n C,\n#endif\n D, E, F = 9, G,\n#ifdef Y\n H = 20,\n#endif\n I, J = E + 1 };\n#define K (D + 1)\n",
    );
    for (name, number) in [
        ("A", Some(0)),
        ("B", Some(1)),
        ("D", None),
        ("E", None),
        ("F", Some(9)),
        ("G", Some(10)),
        ("H", Some(20)),
        ("I", None),
        ("J", None),
        ("K", None),
    ] {
        assert_eq!(all.number(name), number, "{name}");
    }
}

#[test]
fn asking_for_the_same_number_again_does_not_take_long() {
    let names: Vec<_> = (0..3000).map(|n| format!("M{n}")).collect();
    let all = symbols(&format!("enum {{ {} }};", names.join(", ")));
    let started = std::time::Instant::now();
    for _ in 0..12_000 {
        assert_eq!(all.number("M2999"), Some(2999));
    }
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(2), "{took:?}");
}
