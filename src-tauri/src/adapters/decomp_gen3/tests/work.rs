//! How much work an edit takes when a project's macros could go on forever.

use super::event_macros::FULL;
use super::every_use::{folder, HERE, MACROS, UNSURE};
use super::*;
use crate::adapters::decomp_gen3::source::Source;
use crate::adapters::decomp_gen3::stage_records;

const STOPPED: &str = "MACROS_NOT_FOLLOWED";

/// What an edit says, and the share of its work it used.
fn staged(folder: &Folder, change: &AuthoringMutation) -> (Vec<String>, f64) {
    with_only(1.0, folder, change)
}

/// The same with less work to begin with.
fn with_only(left: f64, folder: &Folder, change: &AuthoringMutation) -> (Vec<String>, f64) {
    let source = Source::open_to_edit(folder).expect("source");
    source.budget.leave(left);
    let schema = schema(change);
    let staged = stage_records(&source, schema, change).map(|staged| source.noting(staged));
    let said = match staged {
        Ok(staged) => notes(Ok(staged)),
        Err(problems) => codes::<()>(Err(problems)),
    };
    (said, source.budget.used())
}

fn schema(change: &AuthoringMutation) -> &str {
    match change {
        AuthoringMutation::Update { schema_id, .. }
        | AuthoringMutation::Delete { schema_id, .. } => schema_id,
        other => panic!("not used here: {other:?}"),
    }
}

fn every_edit() -> [AuthoringMutation; 3] {
    let name = [("local_id", text("LOCALID_LAMP"))];
    [
        delete("map_events", "MAP_HOLLOW_FEN:0"),
        delete("map_warps", "MAP_TIDAL_TOWER:1"),
        update("map_events", "MAP_HOLLOW_FEN:1", name),
    ]
}

/// Macros that each call the next, the last with `end` as its body.
fn chain(deep: usize, body: &dyn Fn(usize) -> String, end: &str) -> String {
    let one = |n: usize| format!("\t.macro m{n} x\n{}\t.endm\n", body(n + 1));
    let all: String = (0..deep).map(one).collect();
    all + &format!("\t.macro m{deep} x\n\t{end}\n\t.endm\n")
}

#[test]
fn a_line_that_grows_forever_is_named_and_the_rest_is_checked() {
    let doubles = |next: usize| format!("\tm{next} \\x\\x\n");
    let lines = |next: usize| format!("\tm{next} \\x\n").repeat(2);
    let wide = "\tm0 \\x\n".repeat(20_000);
    let rows = [
        (
            "itself, with twice as much",
            "\t.macro m0 x\n\tm0 \\x\\x\n\t.endm\n".to_string(),
        ),
        (
            "itself twice",
            "\t.macro m0 x\n\tm0 \\x\n\tm0 \\x\n\t.endm\n".to_string(),
        ),
        (
            "itself on 20,000 lines",
            format!("\t.macro m0 x\n{wide}\t.endm\n"),
        ),
        (
            "30 that each double",
            chain(30, &doubles, "removeobject \\x"),
        ),
        ("30 with two lines each", chain(30, &lines, "nop")),
    ];
    for (what, macros) in rows {
        let lines = "\tm0 7\n\tremoveobject 2\n\twarp MAP_TIDAL_TOWER, 1\n";
        let folder = folder(&[(MACROS, &macros), (HERE, lines)]);
        let [person, door, _] = every_edit();
        for (change, used) in [(person, "PERSON_IN_USE"), (door, "DOOR_STILL_USED")] {
            let (said, share) = staged(&folder, &change);
            assert_eq!(said, [used], "{what}");
            assert!(share < 0.05, "{what} took {share}");
        }
        let alone = super::every_use::folder(&[(MACROS, &macros), (HERE, "\tm0 7\n")]);
        let (said, share) = staged(&alone, &delete("map_events", "MAP_HOLLOW_FEN:0"));
        assert_eq!(said, [UNSURE, "IDS_MOVED"], "{what}");
        assert!(share < 0.05, "{what} took {share}");
    }
}

#[test]
fn an_edit_that_runs_out_says_so_and_gives_no_other_reason() {
    let grows = "\t.macro grow x\n\tgrow \\x\\x\n\t.endm\n";
    let lines = "\tgrow 1\n\tgrow 2\n\tremoveobject 2\n\twarp MAP_TIDAL_TOWER, 1\n";
    let folder = folder(&[(MACROS, grows), (HERE, lines)]);
    let [person, door, _] = every_edit();
    for (change, want) in [
        (person, &["IDS_MOVED", STOPPED] as &[&str]),
        (door, &[STOPPED]),
    ] {
        let (said, _) = with_only(0.001, &folder, &change);
        assert_eq!(said, want);
    }
}

#[test]
fn an_ending_behind_macros_with_many_meanings_is_found_once() {
    let next = |next: usize| format!("\tm{next}\n");
    let all = chain(15, &next, "end").repeat(20);
    let lines = "\tm0\nOther::\n\tm0\nLast::\n\tremoveobject 9\n\tm0\n";
    let folder = folder(&[(MACROS, &all), (HERE, lines)]);
    let source = Source::open_to_edit(&folder).expect("source");
    let macros = source.macros().expect("macros");
    assert!(macros.stops("m0"));
    let (_, share) = staged(&folder, &delete("map_events", "MAP_HOLLOW_FEN:0"));
    assert!(share < 0.05, "took {share}");
}

#[test]
fn a_long_chain_to_an_ending_is_followed_to_its_end() {
    let next = |next: usize| format!("\tm{next}\n");
    let folder = folder(&[(MACROS, &chain(20_000, &next, "end"))]);
    let source = Source::open_to_edit(&folder).expect("source");
    assert!(source.macros().expect("macros").stops("m0"));
}

#[test]
fn brackets_that_are_never_closed_are_read_once() {
    let rename = &every_edit()[2];
    for (what, header, code) in [
        (
            "a macro that joins",
            "#define CAT(a, b) a##b\n",
            "CAT(a ".repeat(100_000),
        ),
        (
            "a macro with one letter",
            "#define a(b, c) b##c\n",
            "a(".repeat(100_000),
        ),
    ] {
        let folder = folder(&[("include/a.h", header), ("src/a.c", &code)]);
        let (said, share) = staged(&folder, rename);
        assert_eq!(said, [] as [&str; 0], "{what}");
        assert!(share < 0.05, "{what} took {share}");
    }
    let half = [
        ("include/a.h", "#define CAT(a, b) a##b\n"),
        ("src/a.c", "int a = CAT(LOCALID_, GIRL;\n"),
    ];
    assert_eq!(staged(&folder(&half), rename).0, ["NAME_MAY_BE_JOINED"]);
}

#[test]
fn thousands_of_macros_that_join_are_looked_up_together() {
    let rename = &every_edit()[2];
    let picks = |n: usize| -> String {
        let one = |n| format!("#define PICK_{n}(x) CAT(sPick{n}_, x)\n");
        "#define CAT(a, b) a##b\n".to_string() + &(0..n).map(one).collect::<String>()
    };
    let uses = |n: usize| {
        (0..n)
            .map(|n| format!("int PICK_{n}(a);\n"))
            .collect::<String>()
    };
    let took = |n: usize| {
        let folder = folder(&[("include/a.h", &picks(n)), ("src/a.c", &uses(n))]);
        let (said, share) = staged(&folder, rename);
        assert_eq!(said, [] as [&str; 0]);
        share
    };
    let (some, many) = (took(300), took(3_000));
    assert!(many < 0.05, "took {many}");
    assert!(
        many < some * 12.0,
        "{some} for 300, {many} for ten times as many"
    );
}

#[test]
fn a_line_of_a_million_minus_signs_is_read_once() {
    let signs = "-".repeat(1_000_000);
    let line = format!("\tremoveobject {signs}9\n");
    let folder = folder(&[(HERE, &line)]);
    let (_, share) = staged(&folder, &delete("map_events", "MAP_HOLLOW_FEN:0"));
    assert!(share < 0.05, "took {share}");
}

#[test]
fn long_chains_of_names_are_followed_once() {
    let backwards =
        |n: usize, one: &dyn Fn(usize) -> String| -> String { (0..n).rev().map(one).collect() };
    let names = |n: usize| {
        let all = backwards(n, &|n| format!("#define WHO_{} WHO_{n}\n", n + 1));
        format!("{all}#define WHO_0 VAR_LAST_TALKED\n")
    };
    let sums = |n: usize| {
        let all = backwards(n, &|n| format!("#define WHO_{} (WHO_{n} + 1)\n", n + 1));
        format!("{all}#define WHO_0 VAR_LAST_TALKED\n")
    };
    let copies = |n: usize| {
        let all = backwards(n, &|n| format!("\tcopyvar WHO_{}, WHO_{n}\n", n + 1));
        format!("{all}\tcopyvar WHO_0, VAR_LAST_TALKED\n")
    };
    let took = |n: usize, header: &str, script: &str| {
        let lines = format!("{script}\tcompare WHO_{n}, 2\n");
        let folder = folder(&[("include/who.h", header), (HERE, &lines)]);
        let (said, share) = staged(&folder, &delete("map_events", "MAP_HOLLOW_FEN:0"));
        assert_eq!(said, [UNSURE, "IDS_MOVED"]);
        share
    };
    type Made<'a> = &'a dyn Fn(usize) -> String;
    let nothing: Made<'_> = &|_| String::new();
    let rows: [(&str, Made<'_>, Made<'_>); 3] = [
        ("names", &names, nothing),
        ("sums", &sums, nothing),
        ("copies", nothing, &copies),
    ];
    for (what, header, script) in rows {
        let of = |n: usize| took(n, &header(n), &script(n));
        let (some, many) = (of(2_000), of(20_000));
        assert!(many > 0.0002, "{what}: the work isn't counted");
        assert!(many < some * 12.0, "{what}: {some}, then {many}");
    }
}

#[test]
fn a_name_with_thousands_of_meanings_is_taken_from_the_work() {
    let many = |one: &dyn Fn(usize) -> String| (0..30_000).map(one).collect::<String>();
    let macros = many(&|n| format!("\t.macro m\n\tnop{n}\n\t.endm\n"));
    let lines = "\tm\n".repeat(30_000);
    let args = many(&|n| format!("a{n}, "));
    let wide = format!("\t.macro m {args}z\n\tnop\n\t.endm\n");
    let named = format!("\tm {}\n", many(&|n| format!("a{n}=1, "))).repeat(20);
    for (what, macros, lines) in [("meanings", &macros, &lines), ("arguments", &wide, &named)] {
        let folder = folder(&[(MACROS, macros), (HERE, lines)]);
        let (said, _) = with_only(0.05, &folder, &every_edit()[1]);
        assert!([STOPPED, UNSURE].contains(&&*said[0]), "{what}: {said:?}");
    }
}

#[test]
fn a_line_after_one_that_never_ends_still_says_where_it_goes() {
    let forever = "\t.macro grow x\n\tgrow \\x\\x\n\t.endm\n";
    let far = "Far::\n\tremoveobject 2\n\tend\n";
    let folder = folder(&[
        (MACROS, forever),
        ("data/scripts/far.inc", far),
        ("data/scripts/next.inc", "\t.set NEXT, Far\n"),
        (HERE, "\tgrow 7\n\tcall NEXT\n"),
    ]);
    let (said, _) = staged(&folder, &delete("map_events", "MAP_HOLLOW_FEN:0"));
    assert_eq!(said, ["PERSON_IN_USE"]);
}

#[test]
fn an_ordinary_project_uses_little_of_it() {
    let lines = "\tlock\n\tmsgbox Fen_Text, 4\n\tswitch VAR_FEN_STATE\n\tcase 2, Fen_Dry\n\twarp MAP_HOLLOW_FEN, 0, 2, 2\n\tgiveitem ITEM_LAMP_OIL, 2\n".repeat(200);
    let mut folder = folder(&[(HERE, &lines)]);
    folder.put(MACROS, FULL);
    for change in every_edit() {
        let (said, share) = staged(&folder, &change);
        assert!(!said.iter().any(|code| code == STOPPED), "{said:?}");
        assert!(share < 0.01, "{change:?} took {share}");
    }
}
