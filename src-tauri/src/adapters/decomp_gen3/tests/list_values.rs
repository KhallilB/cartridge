//! What an entry of a C list may hold without stopping an edit, and the reason when one does.

use super::*;

const TABLE: &str = "src/data/trainers.h";

/// What takes the place of the double battle line, the files added, and part of what is said.
/// Nothing said means the edit goes through.
type Row<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)], &'a str);

fn said(folder: &mut Folder) -> String {
    let class = [("trainer_class", text("TRAINER_CLASS_DIVER"))];
    let problems = folder.stage(&update("trainers", "TRAINER_WREN", class));
    let problems = problems.err().into_iter().flatten().map(|p| p.message);
    problems.collect::<Vec<_>>().join(" ")
}

fn check(rows: &[Row<'_>]) {
    let wrong = rows.iter().filter_map(|(what, line, files, want)| {
        let mut folder = emerald();
        folder.edit(TABLE, ".doubleBattle = FALSE", line);
        for (path, text) in *files {
            folder.put(path, *text);
        }
        let said = said(&mut folder);
        let fits = said.is_empty() == want.is_empty() && said.contains(want);
        (!fits).then(|| format!("{what}: {said:?}"))
    });
    let wrong: Vec<_> = wrong.collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn part_of_a_field_is_told_apart_from_the_others() {
    let sets = [("include/a.h", "#define MORE 3, .trainerClass = 2\n")];
    check(&[
        ("one part", ".extra.scale = 3", &[], ""),
        ("one further in", ".extra.size.wide = 3", &[], ""),
        ("one of several", ".extra[0] = 3", &[], ""),
        ("one of several further in", ".extra[1].scale = 3", &[], ""),
        ("two parts", ".extra.scale = 3, .extra.size = 2", &[], ""),
        (
            "part of the one that changes",
            ".trainerClass.low = 3",
            &[],
            ".trainerClass.low = 3, may set trainerClass again",
        ),
        (
            "a part whose macro sets more",
            ".extra.scale = MORE",
            &sets,
            "may set trainerClass again",
        ),
        (
            "a macro that sets another part",
            ".doubleBattle = ODD",
            &[("include/a.h", "#define ODD 1, .extra.scale = 3\n")],
            "",
        ),
        (
            "a macro that sets part of the one that changes",
            ".doubleBattle = ODD",
            &[("include/a.h", "#define ODD 1, .trainerClass.low = 3\n")],
            "may set trainerClass again",
        ),
    ]);
}

#[test]
fn a_field_that_is_only_set_in_parts_is_not_set_whole() {
    let mut folder = emerald();
    let class = ".trainerClass = TRAINER_CLASS_LAMPLIGHTER";
    folder.edit(TABLE, class, ".trainerClass.low = 3");
    let said = said(&mut folder);
    assert!(said.contains("trainerClass is set in parts"), "{said}");
}

#[test]
fn a_name_a_list_macro_makes_is_known() {
    let line = ".doubleBattle = MODE_DOUBLE";
    let modes = "#define ALL_MODES(F) F(ONE) F(DOUBLE)\n#define AS_ENUM(x) MODE_##x,\n";
    let whole = "#define ALL_MODES(F) F(MODE_ONE) F(MODE_DOUBLE)\n#define AS_ENUM(x) x,\n";
    let with = |before: &str| format!("{before}enum {{ ALL_MODES(AS_ENUM) }};\n");
    let (joined, plain) = (with(modes), with(whole));
    let file = "#define MODE(x) x,\nenum {\n#include \"modes.def\"\n};\n";
    let grows = |n: usize| format!("#define G{}(x) G{n}(G{n}(x))\n", n + 1);
    let grows = (0..60).map(grows).collect::<String>();
    let forever = format!("#define G0(x) x, x\n{grows}enum {{ G60(MODE) }};\n");
    check(&[
        (
            "nowhere",
            line,
            &[],
            "Cartridge can't find what it stands for",
        ),
        ("joined", line, &[("include/a.h", &joined)], ""),
        ("whole", line, &[("include/a.h", &plain)], ""),
        (
            "in a file of its own",
            line,
            &[
                ("include/a.h", file),
                ("include/modes.def", "MODE(MODE_ONE)\nMODE(MODE_DOUBLE)\n"),
            ],
            "",
        ),
        (
            "joined outside an enum",
            ".doubleBattle = gModeDouble",
            &[
                ("include/a.h", "#define MODE(x) extern const u8 gMode##x;\n"),
                ("src/a.c", "MODE(Double)\n"),
            ],
            "",
        ),
        (
            "in a list that never ends",
            line,
            &[("include/a.h", &forever)],
            "an enum here couldn't be written out in full",
        ),
    ]);
}

/// Every ordinary way to write an `enum`, a variable or a function that has `MODE_LAMP` in it.
pub(super) const DECLARED: &[&str] = &[
    "enum { MODE_ONE, MODE_LAMP };",
    "enum Mode { MODE_LAMP, MODE_ONE };",
    "enum __attribute__((packed)) { MODE_ONE, MODE_LAMP };",
    "enum __attribute__((packed)) Mode { MODE_ONE, MODE_LAMP };",
    "enum __attribute__((packed, aligned(2))) Mode { MODE_LAMP = 3, MODE_ONE };",
    "enum __attribute__((packed)) __attribute__((aligned(2))) Mode { MODE_LAMP };",
    "enum __attribute__ ((packed)) Mode { MODE_LAMP };",
    "enum __attribute((packed)) Mode { MODE_LAMP };",
    "enum Mode __attribute__((packed)) { MODE_LAMP };",
    "enum Mode { MODE_LAMP } __attribute__((packed));",
    "enum [[gnu::packed]] Mode { MODE_LAMP };",
    "enum PACKED Mode { MODE_LAMP };",
    "enum ALIGNED(2) Mode { MODE_LAMP };",
    "typedef enum { MODE_LAMP } Mode;",
    "typedef enum __attribute__((packed)) { MODE_LAMP } Mode;",
    "typedef enum __attribute__((packed)) Mode { MODE_LAMP } Mode;",
    "enum Mode : u8 { MODE_LAMP };",
    "enum : u8 { MODE_LAMP };",
    "enum __attribute__((packed)) Mode : u8 { MODE_LAMP };",
    "enum Mode // the lamp's\n{\n    MODE_LAMP, // lit\n};",
    "enum __attribute__((packed)) /* small */ Mode\n\n{\n    MODE_LAMP,\n};",
    "enum\n__attribute__((packed))\nMode\n{\n    MODE_LAMP\n};",
    "enum Mode { MODE_LAMP __attribute__((unused)), MODE_ONE };",
    "enum Mode { MODE_ONE, MODE_LAMP __attribute__((unused)) = 2 };",
    "struct Lamp { enum __attribute__((packed)) { MODE_LAMP } mode; };",
    "#define AS_ENUM(x) x,\n#define ALL(F) F(MODE_ONE) F(MODE_LAMP)\nenum __attribute__((packed)) Mode { ALL(AS_ENUM) };",
    "extern u8 MODE_LAMP;",
    "extern const u8 *const MODE_LAMP;",
    "extern const u8 *MODE_LAMP;",
    "extern u8 MODE_ONE, MODE_LAMP;",
    "extern u8 MODE_LAMP, MODE_ONE;",
    "u8 MODE_ONE = 3, MODE_LAMP;",
    "EWRAM_DATA u8 MODE_LAMP;",
    "EWRAM_DATA u8 MODE_LAMP = 0;",
    "extern const u8 MODE_LAMP[];",
    "extern u8 MODE_LAMP __attribute__((aligned(4)));",
    "extern u8 __attribute__((aligned(4))) MODE_LAMP;",
    "extern struct Lamp MODE_LAMP;",
    "static struct { u8 lit; } MODE_LAMP;",
    "typedef u8 MODE_LAMP;",
    "extern void (*MODE_LAMP)(void);",
    "void MODE_LAMP(void);",
    "u8 *MODE_LAMP(u8 lit);",
    "extern bool8 MODE_LAMP(u8 (*lit)(void)) __attribute__((noreturn));",
    "static inline u8 MODE_LAMP(void) { return 1; }",
];

/// Lines with `MODE_LAMP` where it could be a macro.
pub(super) const USED: &[&str] = &[
    "extern u8 MODE_LAMP ALIGNED(4);",
    "extern u8 MODE_LAMP PACKED;",
    "MODE_LAMP;",
    "MODE_LAMP(3);",
    "static MODE_LAMP(3);",
    "extern MODE_LAMP(3);",
    "void MODE_LAMP(3) lightUp(void);",
    "u8 gLamp = MODE_LAMP;",
    "u8 gLamp = 2 * MODE_LAMP;",
    "u8 gLamp = 2 * MODE_LAMP, gOther;",
    "u8 gLamps[] = { 1, MODE_LAMP };",
    "void light(enum Mode mode) { lightAll(1, MODE_LAMP); }",
    "enum Mode light(void) { lightAll(MODE_LAMP, 1); }",
    "enum Mode __attribute__((noinline)) light(void) { lightAll(MODE_LAMP, 1); }",
    "u8 light(void) { return MODE_LAMP; }",
];

#[test]
fn a_name_counts_as_declared_however_the_header_writes_it() {
    let rows = |lines: &'static [&str], want: &'static str| {
        let files = lines.iter().map(|line| [("include/modes.h", *line)]);
        let files: Vec<_> = files.collect();
        let rows = files.iter().zip(lines);
        let rows = rows.map(|(files, line)| (*line, ".doubleBattle = MODE_LAMP", &files[..], want));
        check(&rows.collect::<Vec<_>>());
    };
    rows(
        USED,
        "MODE_LAMP, and Cartridge can't find what it stands for",
    );
    rows(DECLARED, "");
}

#[test]
fn only_a_macro_that_uses_itself_is_said_to_lead_back() {
    let again = "MODE, which leads back to itself";
    let pick = "#define MODE(x) x\n#define BOTH(x) MODE(x)\n";
    check(&[
        (
            "itself",
            ".doubleBattle = MODE(1)",
            &[("include/a.h", "#define MODE(x) MODE(x)\n")],
            again,
        ),
        (
            "through another",
            ".doubleBattle = MODE(1)",
            &[(
                "include/a.h",
                "#define MODE(x) BOTH(x)\n#define BOTH(x) MODE(x)\n",
            )],
            again,
        ),
        (
            "given itself",
            ".doubleBattle = MODE(MODE(1))",
            &[("include/a.h", pick)],
            "",
        ),
        (
            "given another",
            ".doubleBattle = MODE(BOTH(MODE(1)))",
            &[("include/a.h", pick)],
            "",
        ),
        (
            "a macro in some builds",
            ".doubleBattle = MODE(1)",
            &[(
                "include/a.h",
                "#if ODD\n#define MODE(x) x\n#else\n#define MODE 3\n#endif\n",
            )],
            "",
        ),
    ]);
}

#[test]
fn a_flag_from_a_makefile_is_known() {
    let line = ".doubleBattle = HARD_MODE";
    let class = "may set trainerClass again";
    check(&[
        (
            "a number",
            line,
            &[("Makefile", "CPPFLAGS += -DHARD_MODE=1\n")],
            "",
        ),
        (
            "no value",
            line,
            &[("Makefile", "CPPFLAGS += -DHARD_MODE\n")],
            "",
        ),
        (
            "after a space",
            line,
            &[("Makefile", "CPPFLAGS += -D HARD_MODE=1\n")],
            "",
        ),
        (
            "another name",
            line,
            &[("Makefile", "CPPFLAGS += -DHARD_MODES=1\n")],
            "Cartridge can't find what it stands for",
        ),
        (
            "in a comment",
            line,
            &[("Makefile", "# CPPFLAGS += -DHARD_MODE=1\n")],
            "Cartridge can't find what it stands for",
        ),
        (
            "a value nobody can tell",
            line,
            &[("Makefile", "CPPFLAGS += -DHARD_MODE=$(shell ./mode)\n")],
            "",
        ),
        (
            "a value from outside",
            line,
            &[("Makefile", "CPPFLAGS += -DHARD_MODE=$(HARD)\n")],
            "",
        ),
        (
            "a value from a variable",
            line,
            &[("Makefile", "HARD ?= 1\nCPPFLAGS += -DHARD_MODE=${HARD}\n")],
            "",
        ),
        (
            "a name from a variable",
            line,
            &[("Makefile", "MODE := HARD_MODE\nCPPFLAGS += -D$(MODE)\n")],
            "",
        ),
        (
            "in an included file",
            line,
            &[
                ("Makefile", "include config.mk\n"),
                ("config.mk", "FLAGS := -Wall \\\n\t-DHARD_MODE=1\n"),
            ],
            "",
        ),
        (
            "in lower case",
            line,
            &[("makefile", "CPPFLAGS += -DHARD_MODE=1\n")],
            "",
        ),
        (
            "one that sets more",
            line,
            &[(
                "Makefile",
                "CPPFLAGS += -DHARD_MODE='1, .trainerClass = 3'\n",
            )],
            class,
        ),
        (
            "a variable that sets more",
            line,
            &[(
                "Makefile",
                "HARD = 1, .trainerClass = 3\nCPPFLAGS += '-DHARD_MODE=$(HARD)'\n",
            )],
            class,
        ),
        (
            "another name in C",
            line,
            &[
                ("Makefile", "CPPFLAGS += -DHARD_MODE=MORE\n"),
                ("include/a.h", "#define MORE 1, .trainerClass = 3\n"),
            ],
            class,
        ),
    ]);
}

#[test]
fn a_list_that_cannot_be_read_says_why() {
    let open = "gTrainers[] = {";
    let mut wrong = Vec::new();
    for (to, want) in [
        ("gTrainers[] __attribute__((aligned(4))) = {", ""),
        ("gTrainers[] ALIGNED(4) = {", ""),
        ("gOthers[] = {", "there is no list called gTrainers"),
        ("gTrainers[] = MAKE(", "gTrainers isn't followed by a plain"),
    ] {
        let mut folder = emerald();
        folder.edit(TABLE, open, to);
        let said = said(&mut folder);
        if said.is_empty() != want.is_empty() || !said.contains(want) {
            wrong.push(format!("{to}: {said:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Each row changes the file, then one value of a trainer, and gives part of what is said.
fn reasons(base: &Folder, path: &str, rows: &[(&str, &str, &str, FieldValue, &str)]) {
    let wrong = rows.iter().filter_map(|(from, to, field, value, want)| {
        let mut folder = base.clone();
        folder.edit(path, from, to);
        let change = update("trainers", "TRAINER_WREN", [(*field, value.clone())]);
        let problems = folder.stage(&change).err().into_iter().flatten();
        let said: Vec<_> = problems.map(|p| p.message).collect();
        let said = said.join(" ");
        (!said.contains(want)).then(|| format!("{to}: {said:?}"))
    });
    let wrong: Vec<_> = wrong.collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_value_that_cannot_be_replaced_says_what_it_is_not() {
    let off = ".doubleBattle = FALSE";
    let double = || FieldValue::Bool(true);
    let c_class = ".trainerClass = TRAINER_CLASS_LAMPLIGHTER";
    let class = || text("TRAINER_CLASS_DIVER");
    let lined = ".trainerClass =\n#pragma once\n TRAINER_CLASS_DIVER";
    reasons(
        &emerald(),
        TABLE,
        &[
            (
                off,
                ".doubleBattle = 1",
                "double_battle",
                double(),
                "isn't just TRUE or FALSE",
            ),
            (
                c_class,
                ".trainerClass = 2",
                "trainer_class",
                class(),
                "isn't just one name",
            ),
            (
                "_(\"WREN\")",
                "{ 1, 2 }",
                "trainer_name",
                text("DORA"),
                "isn't just text in quotes",
            ),
            (
                c_class,
                lined,
                "trainer_class",
                class(),
                "trainerClass has a #pragma line inside",
            ),
        ],
    );
    let name = "Name: WREN\n";
    let (single, class) = ("Double Battle: No\n", text("TRAINER_CLASS_DIVER"));
    let other = "Name: WREN\nBattle Type: Singles\n";
    let mut shown = expansion();
    shown.edit("src/data/trainers.party", single, "");
    reasons(
        &shown,
        "src/data/trainers.party",
        &[
            (
                name,
                "Name: WREN\nHello\n",
                "trainer_class",
                class,
                "this line has no \"Key: value\"",
            ),
            (
                name,
                other,
                "double_battle",
                double(),
                "TRAINER_WREN has a Battle Type line",
            ),
            (
                name,
                name,
                "double_battle",
                double(),
                "no trainer here says how",
            ),
        ],
    );
}

#[test]
fn flags_whose_brackets_never_close_are_read_within_the_work() {
    let mut folder = emerald();
    folder.put("Makefile", format!("FLAGS = {}\n", "-D(".repeat(10_000)));
    let started = std::time::Instant::now();
    _ = said(&mut folder);
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(10), "took {took:?}");
}
