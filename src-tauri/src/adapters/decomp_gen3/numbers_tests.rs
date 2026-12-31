use super::*;

fn symbols(text: &str) -> Symbols {
    let mut all = Symbols::default();
    all.add(&CSource::scan("a.h", text).expect("scan"));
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
        ("D", 8),
        ("K0", 0),
        ("K1", 7),
        ("K2", 8),
        ("K3", 9),
        ("K_END", 10),
    ] {
        assert_eq!(all.number(name), Some(number), "{name}");
    }
    for name in ["H", "I"] {
        assert!(all.has(name));
        assert_eq!(all.number(name), None, "{name}");
    }
    for name in ["F", "G", "K9", "Kind"] {
        assert!(!all.has(name), "{name}");
    }
}

#[test]
fn a_number_is_worked_out_as_c_does() {
    let all = symbols("#define A 5\n#define MIX 4 ^ 2\n#define MIXED MIX\n#define UP A + 1\nenum { WHOLE = MIX };\n#if X\n#define TWO 2\n#else\n#define TWO 3\n#endif\n");
    for (text, number) in [
        ("(2 | 1)", Some(3)),
        ("(1 << 1 | 1)", Some(3)),
        ("((u16)3)", Some(3)),
        ("(u8)(300)", None),
        ("(unsigned int)A + 1", Some(6)),
        ("2 + 3 * 4 - 6 / 2", Some(11)),
        ("2 * (3 + 4) % 5", Some(4)),
        ("-(1 - 4)", Some(3)),
        ("~0 & 0x0F", Some(15)),
        ("6 ^ 5", Some(3)),
        ("1 ? 3 : 4", Some(3)),
        ("0 ? 3 : 1 ? 5 : 6", Some(5)),
        ("NOBODY ? 3 : 3", Some(3)),
        ("NOBODY ? 3 : 4", None),
        ("A == 5 && A != 4 || NOBODY", None),
        ("A > 4", Some(1)),
        ("A <= 4", Some(0)),
        ("!A", Some(0)),
        ("TWO - TWO", None),
        ("1 / 0", None),
        ("MIXED", Some(6)),
        ("-MIXED", None),
        ("MIX - 3", None),
        ("4 >= MIX", None),
        ("1 + UP | MIX", Some(7)),
        ("UP - 3", Some(3)),
        ("9 - UP", None),
        ("UP * 2", None),
        ("WHOLE - 3", Some(3)),
        ("3u > -1", None),
        ("65536 * 65536 + 3", None),
        ("1 << 99", None),
        ("sizeof(A)", None),
        ("(A) 3", None),
        ("1 +", None),
        ("(1", None),
        ("1)", None),
        ("1 2", None),
        ("", None),
    ] {
        assert_eq!(all.written(text), number, "{text}");
    }
    let deep = format!("{}3{}", "(".repeat(200_000), ")".repeat(200_000));
    assert_eq!(all.written(&deep), Some(3));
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
fn names_that_multiply_are_worked_out_once() {
    let mut text = String::from("#define A0 1\n");
    for n in 1..=8 {
        let sum = vec![format!("A{}", n - 1); 8].join(" + ");
        text.push_str(&format!("#define A{n} {sum}\n"));
    }
    let all = symbols(&text);
    let started = std::time::Instant::now();
    assert_eq!(all.number("A3"), Some(512));
    assert_eq!(all.number("A8"), Some(1 << 24));
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
}

#[test]
fn names_nobody_can_work_out_are_tried_once() {
    // Far past what is followed, and just inside it.
    for deep in [40, 14] {
        let mut text = String::from("#define A0 NOBODY\n");
        for n in 1..=deep {
            let sum = vec![format!("A{}", n - 1); 8].join(" + ");
            text.push_str(&format!("#define A{n} {sum}\n"));
        }
        let all = symbols(&text);
        for n in (0..=deep).rev() {
            assert_eq!(all.number(&format!("A{n}")), None);
        }
        let share = all.budget.used();
        assert!(share < 0.001, "{deep} took {share}");
    }
}

#[test]
fn a_name_too_far_from_one_question_is_still_known_to_the_next() {
    let mut text = String::from("#define A0 1\n");
    for n in 1..=20 {
        text.push_str(&format!("#define A{n} A{} * 1\n", n - 1));
    }
    let all = symbols(&text);
    assert_eq!(all.number("A20"), None);
    assert_eq!(all.written("A4 + 1"), Some(2));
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

#[test]
fn numbers_after_a_macro_call_in_an_enum_are_unknown_until_one_is_set() {
    for (list, known) in [
        ("A, PAIR(X) B, C = 7, D", [Some(0), None, Some(7), Some(8)]),
        (
            "A, PAIR(X, Y), B, C = 7, D",
            [Some(0), None, Some(7), Some(8)],
        ),
        (
            "A, PAIR(X = 3) B, C = 7, D",
            [Some(0), None, Some(7), Some(8)],
        ),
        ("A, MORE B, C = 7, D", [Some(0), None, Some(7), Some(8)]),
        (
            "A, B\n#ifdef Z\n= 5\n#endif\n, C, D",
            [Some(0), None, None, None],
        ),
        (
            "A,\n#if 0\nPAIR(X)\n#endif\nB, C\n#ifdef Z\n#endif\n, D",
            [Some(0), Some(1), Some(2), Some(3)],
        ),
    ] {
        let all = symbols(&format!("enum {{ {list} }};"));
        assert_eq!(
            ["A", "B", "C", "D"].map(|name| all.number(name)),
            known,
            "{list}"
        );
        for inside in ["X", "PAIR", "MORE"] {
            assert_eq!(all.number(inside), None, "{inside} in {list}");
        }
    }
}

#[test]
fn a_minus_before_a_negative_number_adds_it() {
    let all = symbols(
        "#define A 5\n#define B A - -3\n#define C (A - - -3)\n#define D -A\n#define E (A) - (-3)\n",
    );
    let numbers = ["B", "C", "D", "E"].map(|name| all.number(name));
    assert_eq!(numbers, [Some(8), Some(2), Some(-5), Some(8)]);
}

#[test]
fn asking_for_every_number_in_a_long_list_does_not_take_long() {
    let list: String = (0..10_000).map(|n| format!("M{n:05},\n")).collect();
    let lines = (1..10_000).map(|n| format!("#define M{n:05} (M{:05} + 1)\n", n - 1));
    let lines = "#define M00000 0\n".to_string() + &lines.collect::<String>();
    for text in [format!("enum {{ {list} }};"), lines] {
        let all = symbols(&text);
        let started = std::time::Instant::now();
        for (n, name) in all.starting_with("M").enumerate() {
            assert_eq!(all.number(name), Some(n as i64));
        }
        let took = started.elapsed();
        assert!(took < std::time::Duration::from_secs(2), "{took:?}");
    }
}

#[test]
fn numbers_with_nothing_or_too_much_between_them_are_unknown() {
    let all = symbols(
        "#define A 5 6\n#define B 3\n#define C B B\n#define D 1 + * 2\n#define E 4 +\n\
         #define F (5 + 1)\nenum { G = 4 2, H };\n",
    );
    for name in ["A", "C", "D", "E", "G", "H"] {
        assert_eq!(all.number(name), None, "{name}");
    }
    assert_eq!(all.number("F"), Some(6));
}

#[test]
fn names_that_only_lead_to_each_other_have_no_number() {
    let all = symbols("#define A (B + 1)\n#define B (A + 1)\n");
    assert_eq!(all.number("A"), None);
    assert_eq!(all.number("B"), None);
}

#[test]
fn a_name_is_counted_however_far_it_is_from_the_first() {
    let lines = (1..=5_000).map(|n| format!("#define M{n} (M{} + 1)\n", n - 1));
    let all = symbols(&("#define M0 0\n".to_string() + &lines.collect::<String>()));
    assert_eq!(all.number("M5000"), Some(5_000));
}

#[test]
fn a_search_that_went_too_deep_does_not_decide_the_names_on_the_way() {
    let lines = (1..=30).map(|n| format!("#define M{n} M{} + 2\n", n - 1));
    let all = symbols(&("#define M0 0\n".to_string() + &lines.collect::<String>()));
    assert_eq!(all.number("M30"), None);
    assert_eq!(all.number("M15"), Some(30));
}

#[test]
fn a_name_some_builds_lack_leaves_each_number_the_next_can_have() {
    let all = symbols("enum { A,\n#ifdef X\n B,\n#endif\n C, D };\n");
    assert_eq!(all.numbers("C"), Some(Numbers(vec![(1, 2)])));
    assert_eq!(all.numbers("D"), Some(Numbers(vec![(2, 3)])));
    let far = symbols("enum { A,\n#ifdef X\n B = 8,\n#endif\n C };\n");
    assert_eq!(far.numbers("C"), Some(Numbers(vec![(1, 1), (9, 9)])));
    let unsure = symbols("enum { A = OTHER,\n#ifdef X\n B = 4,\n#endif\n C };\n");
    assert_eq!(unsure.numbers("C"), None);
}

#[test]
fn a_condition_around_a_whole_list_does_not_change_its_numbers() {
    let all =
        symbols("#ifdef X\nenum { A, B, C };\n#endif\nenum { D,\n#if 1\n E,\n#endif\n F };\n");
    let numbers = ["A", "B", "C", "D", "E", "F"].map(|name| all.number(name));
    assert_eq!(numbers, [0, 1, 2, 0, 1, 2].map(Some));
}

#[test]
fn a_name_counted_up_from_another_is_never_the_same_number() {
    // C is 1 or 2.
    let list = "enum { A,\n#ifdef X\n B,\n#endif\n C };\n";
    for (more, name, same) in [
        ("#define D (C + 1)\n", "D", false),
        ("#define D C\n", "D", true),
        ("#define Z -1\n#define D (Z + C + 1)\n", "D", true),
        (
            "#ifdef Y\n#define D (C + 1)\n#else\n#define D 1\n#endif\n",
            "D",
            true,
        ),
        ("enum { P,\n#ifdef X\n Q,\n#endif\n R, D };\n", "D", true),
        (
            "enum { P,\n#ifdef Y\n Q = C + 5,\n#endif\n D };\n",
            "D",
            true,
        ),
        (
            "enum { P,\n#ifdef Y\n D = C + 1,\n#endif\n Q };\n",
            "D",
            false,
        ),
        ("enum { P, D = C + 1, Q };\n", "Q", false),
        ("enum { P, D = C, Q };\n", "Q", false),
    ] {
        let all = symbols(&format!("{list}{more}"));
        assert_eq!(all.are_same(name, "C"), Some(same), "{more}");
        assert_eq!(all.are_same("C", name), Some(same), "{more}");
    }
    // D starts the count again at a number C can have.
    let all = symbols("enum { A,\n#ifdef X\n B,\n#endif\n C, D = 1, E };\n");
    assert_eq!(all.are_same("C", "D"), Some(true));
}
