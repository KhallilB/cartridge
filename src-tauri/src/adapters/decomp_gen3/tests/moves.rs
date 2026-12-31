use super::*;

pub(super) const NUMBERS: &str = "include/constants/moves.h";
pub(super) const INFO: &str = "src/data/moves_info.h";
pub(super) const ANIMS: &str = "data/battle_anim_scripts.s";
pub(super) const EXTERNS: &str = "include/battle_anim_scripts.h";
pub(super) const STATS: &str = "src/data/battle_moves.h";
pub(super) const NAMES: &str = "src/data/text/move_names.h";
pub(super) const TEXTS: &str = "src/data/text/move_descriptions.h";

/// What moves and their animations share in every layout.
fn with_battle_names(mut folder: Folder) -> Folder {
    for (path, text) in [
        ("include/constants/battle_move_effects.h", "#define EFFECT_HIT 0\n#define EFFECT_SOAK 1\n"),
        ("include/constants/pokemon.h", "#define TYPE_PLAIN 0\n#define TYPE_MARSH 1\n#define FLAG_TOUCHES (1 << 0)\n#define FLAG_ECHOES (1 << 1)\n#define DAMAGE_CATEGORY_BODY 0\n#define DAMAGE_CATEGORY_MIND 1\n"),
        ("include/constants/battle.h", "#define MOVE_TARGET_SELECTED 0\n#define MOVE_TARGET_BOTH 8\n"),
        ("include/constants/battle_anim.h", "#define ANIM_TAG_REEDS 10001\n#define ANIM_TAG_LAMP 10002\n#define ANIM_ATTACKER 0\n#define ANIM_TARGET 1\n#define SOUND_PAN_TARGET 63\n#define BG_FOG 3\n"),
        ("asm/macros.inc", "\t.include \"asm/macros/battle_anim_script.inc\"\n"),
        ("asm/macros/battle_anim_script.inc", "\t.macro loadspritegfx tag:req\n\t.endm\n\t.macro createsprite template:req, anim_battler:req, subpriority_offset:req, argv:vararg\n\t.endm\n\t.macro createvisualtask addr:req, priority:req, argv:vararg\n\t.endm\n\t.macro delay frames:req\n\t.endm\n\t.macro waitforvisualfinish\n\t.endm\n\t.macro playsewithpan se:req, pan:req\n\t.endm\n\t.macro call address:req\n\t.endm\n\t.macro goto address:req\n\t.endm\n\t.macro return\n\t.endm\n\t.macro end\n\t.endm\n"),
    ] {
        folder.put(path, text);
    }
    folder
}

pub(crate) fn expansion_with_moves() -> Folder {
    let mut folder = with_battle_names(expansion());
    folder.put(
        "include/config/battle.h",
        "#define SET_2 7\n#define SET_3 8\n#define B_NEW_NUMBERS SET_3\n",
    );
    folder.put(
        "include/string_util.h",
        "#define COMPOUND_STRING(text) (const u8[]) _(text)\n",
    );
    folder.put(NUMBERS, "enum __attribute__((packed)) Move\n{\n    MOVE_NONE = 0,\n    MOVE_MIST_GLOW = 1,\n    MOVE_FEN_SLAP = 2,\n    MOVES_COUNT_FIRST_SET,\n    MOVES_COUNT = MOVES_COUNT_FIRST_SET,\n    MOVE_GRAND_SLAP = MOVES_COUNT,\n    MOVES_COUNT_ALL,\n};\n");
    folder.put(INFO, "const struct MoveInfo gMovesInfo[MOVES_COUNT_ALL] =\n{\n    [MOVE_NONE] =\n    {\n        .name = COMPOUND_STRING(\"-\"),\n        .description = COMPOUND_STRING(\"\"),\n    },\n\n    [MOVE_MIST_GLOW] =\n    {\n        .name = COMPOUND_STRING(\"Mist Glow\"), // } not the end\n        .description = COMPOUND_STRING(\n            \"Glows in the\\n\"\n            \"mist.\"),\n        .effect = EFFECT_SOAK,\n        .power = B_NEW_NUMBERS >= SET_2 ? 50 : 40,\n        .type = TYPE_MARSH,\n        .accuracy = 90,\n        .pp = 15,\n        .target = MOVE_TARGET_SELECTED,\n        .priority = -1,\n        .category = DAMAGE_CATEGORY_MIND,\n        .echoes = TRUE,\n    #if B_NEW_NUMBERS >= SET_3\n        .extra = 1,\n    #endif\n        .battleAnimScript = gBattleAnimMove_MistGlow,\n    },\n\n    [MOVE_FEN_SLAP] =\n    {\n        .name = COMPOUND_STRING(\"Fen Slap\"),\n        .description = COMPOUND_STRING(\"Slaps.\"),\n        .effect = EFFECT_HIT,\n        .power = 60,\n        .type = TYPE_PLAIN,\n        .accuracy = 100,\n        .pp = 20,\n        .target = MOVE_TARGET_SELECTED,\n        .priority = 0,\n        .category = DAMAGE_CATEGORY_BODY,\n        .touches = TRUE,\n        .echoes = B_NEW_NUMBERS >= SET_2,\n        .battleAnimScript = gBattleAnimMove_FenSlap,\n    },\n};\n");
    folder.put(ANIMS, "\t.include \"asm/macros.inc\"\n\n\t.section .rodata\n\ngBattleAnimMove_MistGlow::\n\tloadspritegfx ANIM_TAG_LAMP\n\tcreatevisualtask AnimTask_Fade, 2, 1, 2\n\tcall DimTheLights\n\twaitforvisualfinish\n\tend\n\ngBattleAnimMove_FenSlap::\n\tloadspritegfx ANIM_TAG_REEDS @ : not a label\n\tcreatesprite gReedSpriteTemplate, ANIM_TARGET, 2, 0, 0, SLAP_SLOW\n\tend\n\nDimTheLights:\n\tdelay 2\n\treturn\n");
    folder.put(EXTERNS, "#ifndef GUARD_BATTLE_ANIM_SCRIPTS_H\n#define GUARD_BATTLE_ANIM_SCRIPTS_H\n\nextern const u8 gBattleAnimMove_MistGlow[];\nextern const u8 gBattleAnimMove_FenSlap[];\n\nextern const u8 gBattleAnimGeneral_Rain[];\n\n#endif\n");
    folder
}

pub(crate) fn emerald_with_moves() -> Folder {
    let mut folder = with_battle_names(emerald());
    folder.put(NUMBERS, "#define MOVE_NONE 0\n#define MOVE_MIST_GLOW 1\n#define MOVE_FEN_SLAP 2\n\n#define MOVES_COUNT 3\n");
    folder.put(STATS, "const struct BattleMove gBattleMoves[MOVES_COUNT] =\n{\n    [MOVE_NONE] =\n    {\n        .effect = EFFECT_HIT,\n    },\n\n    [MOVE_MIST_GLOW] =\n    {\n        .effect = EFFECT_SOAK,\n        .power = 40,\n        .type = TYPE_MARSH,\n        .accuracy = 90,\n        .pp = 15,\n        .secondaryEffectChance = 10,\n        .target = MOVE_TARGET_SELECTED,\n        .priority = 0,\n        .flags = FLAG_TOUCHES | FLAG_ECHOES,\n    },\n\n    [MOVE_FEN_SLAP] =\n    {\n        .effect = EFFECT_HIT,\n        .power = 60,\n        .type = TYPE_PLAIN,\n        .accuracy = 100,\n        .pp = 20,\n        .secondaryEffectChance = 0,\n        .target = MOVE_TARGET_SELECTED,\n        .priority = 0,\n        .flags = 0,\n    },\n};\n");
    folder.put(NAMES, "const u8 gMoveNames[MOVES_COUNT][MOVE_NAME_LENGTH + 1] =\n{\n    [MOVE_NONE] = _(\"-$$$$$$\"),\n    [MOVE_MIST_GLOW] = _(\"MIST GLOW\"),\n    [MOVE_FEN_SLAP] = _(\"FEN SLA\"),\n};\n");
    folder.put(TEXTS, "static const u8 sNullDescription[] = _(\"\");\n\nstatic const u8 sMistGlowDescription[] = _(\n    \"Glows in the\\n\"\n    \"mist.\");\n\nstatic const u8 sSlapsDescription[] = _(\n    \"Slaps.\");\n\n// MOVE_NONE has none\nconst u8 *const gMoveDescriptionPointers[MOVES_COUNT - 1] =\n{\n    [MOVE_MIST_GLOW - 1] = sMistGlowDescription,\n    [MOVE_FEN_SLAP - 1] = sSlapsDescription,\n};\n");
    folder.put(ANIMS, "\t.include \"asm/macros.inc\"\n\n\t.section .rodata\n\n\t.align 2\ngBattleAnims_Moves::\n\t.4byte Move_NONE\n\t.4byte Move_MIST_GLOW\n\t.4byte Move_FEN_SLAP\n\t.4byte Move_COUNT @ never used\n\n\t.align 2\ngBattleAnims_General::\n\t.4byte General_Rain\n\nMove_NONE:\nMove_COUNT:\n\tend\n\nMove_MIST_GLOW:\n\tloadspritegfx ANIM_TAG_LAMP\n\tcreatevisualtask AnimTask_Fade, 2, 1, 2\n\tend\n\nMove_FEN_SLAP:\n\tcreatesprite gReedSpriteTemplate, ANIM_TARGET, 2, 0, 0, 1\n\tend\n\nGeneral_Rain:\n\tend\n");
    folder
}

pub(super) fn verb(name: &str, args: &[&str]) -> ScriptOp {
    let number = |a: &str| a.parse().map(ScriptArgValue::Int);
    let args = args.iter().map(|a| match a.strip_prefix('=') {
        Some(n) => number(n).expect("a number"),
        None => ScriptArgValue::Text((*a).into()),
    });
    ScriptOp::Verb {
        name: name.into(),
        args: args.collect(),
    }
}

/// Numbers that are always numbers start with `=`.
pub(super) fn dart() -> ScriptProgram {
    scripts::program(vec![
        verb("loadspritegfx", &["ANIM_TAG_REEDS"]),
        verb("playsewithpan", &["SE_CHIRP", "SOUND_PAN_TARGET"]),
        verb(
            "createsprite",
            &["gReedSpriteTemplate", "ANIM_TARGET", "=2", "4", "-3", "1"],
        ),
        verb("delay", &["=6"]),
        verb("waitforvisualfinish", &[]),
        ScriptOp::End,
    ])
}

pub(super) fn animate(
    folder: &mut Folder,
    id: &str,
    program: &ScriptProgram,
) -> WorkspaceResult<StagedFiles> {
    let staged =
        DecompGen3Adapter.stage_script(folder, "battle_anims", Some(&id.into()), program)?;
    folder.apply(&staged);
    Ok(staged)
}

pub(super) fn new_move(id: &str, extra: &[(&str, FieldValue)]) -> AuthoringMutation {
    let mut all = fields([
        ("name", text("Fen Dart")),
        ("description", text("Darts from\nthe reeds.")),
        ("effect", text("EFFECT_HIT")),
        ("power", FieldValue::U8(70)),
        ("move_type", text("TYPE_MARSH")),
        ("accuracy", FieldValue::U8(95)),
        ("pp", FieldValue::U8(10)),
    ]);
    all.extend(extra.iter().map(|(k, v)| (k.to_string(), v.clone())));
    AuthoringMutation::Create {
        schema_id: "moves".into(),
        id: Some(id.into()),
        fields: all,
    }
}

pub(super) fn flags(all: &[&str]) -> FieldValue {
    FieldValue::List(all.iter().map(|f| text(f)).collect())
}

/// Lines only in `after`, then how many lines of `before` are gone.
fn added(before: &str, after: &str) -> (Vec<String>, usize) {
    let mut old: Vec<_> = before.split_inclusive('\n').collect();
    let mut new = Vec::new();
    for line in after.split_inclusive('\n') {
        match old.iter().position(|o| *o == line) {
            Some(at) => drop(old.remove(at)),
            None => new.push(line.trim_end().to_string()),
        }
    }
    (new, old.len())
}

#[test]
fn a_new_expansion_move_brings_its_own_animation() {
    let mut folder = expansion_with_moves();
    let before = folder.clone();
    let anim = animate(&mut folder, "gBattleAnimMove_FenDart", &dart()).expect("animation");
    assert_eq!(anim.resolved_id, "gBattleAnimMove_FenDart");
    let link = FieldValue::EntityRef(anim.resolved_id);
    let extra = [
        ("animation", link),
        ("category", text("DAMAGE_CATEGORY_BODY")),
        ("flags", flags(&["touches"])),
    ];
    let staged = folder
        .stage(&new_move("MOVE_FEN_DART", &extra))
        .expect("move");
    assert_eq!(staged.resolved_id, "MOVE_FEN_DART");

    assert!(folder.text(ANIMS).starts_with(before.text(ANIMS)));
    assert!(folder.text(ANIMS).ends_with("\ngBattleAnimMove_FenDart::\n\tloadspritegfx ANIM_TAG_REEDS\n\tplaysewithpan SE_CHIRP, SOUND_PAN_TARGET\n\tcreatesprite gReedSpriteTemplate, ANIM_TARGET, 2, 4, -3, 1\n\tdelay 6\n\twaitforvisualfinish\n\tend\n"), "{}", folder.text(ANIMS));
    let externs = folder.text(EXTERNS);
    assert!(
        externs
            .contains("gBattleAnimMove_FenSlap[];\nextern const u8 gBattleAnimMove_FenDart[];\n"),
        "{externs}"
    );
    assert!(folder
        .text(NUMBERS)
        .contains("    MOVE_FEN_SLAP = 2,\n    MOVE_FEN_DART,\n    MOVES_COUNT_FIRST_SET,\n"));
    let row = "    [MOVE_FEN_DART] =\n    {\n        .name = COMPOUND_STRING(\"Fen Dart\"),\n        .description = COMPOUND_STRING(\n            \"Darts from\\n\"\n            \"the reeds.\"),\n        .effect = EFFECT_HIT,\n        .power = 70,\n        .type = TYPE_MARSH,\n        .accuracy = 95,\n        .pp = 10,\n        .target = MOVE_TARGET_SELECTED,\n        .priority = 0,\n        .category = DAMAGE_CATEGORY_BODY,\n        .touches = TRUE,\n        .battleAnimScript = gBattleAnimMove_FenDart,\n    },\n};\n";
    assert!(folder.text(INFO).ends_with(row), "{}", folder.text(INFO));
    for path in [NUMBERS, INFO, EXTERNS, ANIMS] {
        assert_eq!(
            added(before.text(path), folder.text(path)).1,
            0,
            "{path} lost a line"
        );
    }
    let made = read(&folder, "moves", "MOVE_FEN_DART");
    assert_eq!(made["description"], text("Darts from\nthe reeds."));
    assert_eq!(
        (&made["power"], &made["flags"]),
        (&FieldValue::U8(70), &flags(&["touches"]))
    );
}

#[test]
fn a_new_move_in_the_older_layout_is_added_to_every_table() {
    let mut folder = emerald_with_moves();
    let before = folder.clone();
    let anim = animate(&mut folder, "Move_FEN_DART", &dart())
        .expect("animation")
        .resolved_id;
    let extra = [
        ("animation", text(&anim)),
        ("flags", flags(&["FLAG_TOUCHES", "FLAG_ECHOES"])),
        ("effect_chance", FieldValue::U8(20)),
    ];
    folder
        .stage(&new_move("MOVE_FEN_DART", &extra))
        .expect("move");
    assert!(
        folder.text(NUMBERS).ends_with(
            "#define MOVE_FEN_SLAP 2\n\n#define MOVE_FEN_DART 3\n#define MOVES_COUNT 4\n"
        ),
        "{}",
        folder.text(NUMBERS)
    );
    assert!(folder.text(STATS).ends_with("    [MOVE_FEN_DART] =\n    {\n        .effect = EFFECT_HIT,\n        .power = 70,\n        .type = TYPE_MARSH,\n        .accuracy = 95,\n        .pp = 10,\n        .secondaryEffectChance = 20,\n        .target = MOVE_TARGET_SELECTED,\n        .priority = 0,\n        .flags = FLAG_TOUCHES | FLAG_ECHOES,\n    },\n};\n"), "{}", folder.text(STATS));
    assert!(folder
        .text(NAMES)
        .ends_with("    [MOVE_FEN_DART] = _(\"Fen Dart\"),\n};\n"));
    let texts = folder.text(TEXTS);
    assert!(texts.contains("static const u8 sFenDartDescription[] = _(\n    \"Darts from\\n\"\n    \"the reeds.\");\n"), "{texts}");
    assert!(
        texts.ends_with("    [MOVE_FEN_DART - 1] = sFenDartDescription,\n};\n"),
        "{texts}"
    );
    assert!(folder.text(ANIMS).contains(
        "\t.4byte Move_FEN_SLAP\n\t.4byte Move_FEN_DART\n\t.4byte Move_COUNT @ never used\n"
    ));
    for path in [STATS, NAMES, TEXTS, ANIMS] {
        assert_eq!(
            added(before.text(path), folder.text(path)).1,
            0,
            "{path} lost a line"
        );
    }
    let made = read(&folder, "moves", "MOVE_FEN_DART");
    assert_eq!(
        (&made["name"], &made["animation"]),
        (
            &text("Fen Dart"),
            &FieldValue::EntityRef("Move_FEN_DART".into())
        )
    );
}

#[test]
fn reading_a_move_leaves_out_what_a_build_setting_decides() {
    let glow = read(&expansion_with_moves(), "moves", "MOVE_MIST_GLOW");
    assert_eq!(glow["name"], text("Mist Glow"));
    assert_eq!(glow["description"], text("Glows in the\nmist."));
    assert_eq!(glow["priority"], FieldValue::I8(-1));
    assert_eq!(glow["flags"], flags(&["echoes"]));
    assert!(!glow.contains_key("power"));
    assert!(
        matches!(&glow["set_by_config"], FieldValue::Text(t) if t.contains("power = B_NEW_NUMBERS >= SET_2 ? 50 : 40"))
    );
    let old = read(&emerald_with_moves(), "moves", "MOVE_MIST_GLOW");
    assert_eq!(
        (&old["power"], &old["effect_chance"]),
        (&FieldValue::U8(40), &FieldValue::U8(10))
    );
    assert_eq!(old["flags"], flags(&["FLAG_TOUCHES", "FLAG_ECHOES"]));
    assert_eq!(
        old["animation"],
        FieldValue::EntityRef("Move_MIST_GLOW".into())
    );
}

#[test]
fn changing_a_move_touches_only_the_values_asked_for() {
    for crlf in [false, true] {
        let mut folder = expansion_with_moves();
        if crlf {
            let text = folder.text(INFO).replace('\n', "\r\n");
            folder.put(INFO, text);
        }
        let before = folder.text(INFO).to_string();
        folder
            .stage(&update(
                "moves",
                "MOVE_FEN_SLAP",
                [
                    ("power", FieldValue::U8(65)),
                    ("description", text("Slaps\nagain.")),
                ],
            ))
            .expect("change");
        let (new, gone) = added(&before, folder.text(INFO));
        assert_eq!(
            (new, gone),
            (
                vec![
                    "        .description = COMPOUND_STRING(".into(),
                    "            \"Slaps\\n\"".into(),
                    "            \"again.\"),".into(),
                    "        .power = 65,".into()
                ],
                2
            )
        );
        assert_eq!(
            folder.text(INFO).matches("\r\n").count(),
            if crlf {
                folder.text(INFO).matches('\n').count()
            } else {
                0
            }
        );
    }
    let mut folder = emerald_with_moves();
    let before = folder.clone();
    let staged = folder
        .stage(&update(
            "moves",
            "MOVE_FEN_SLAP",
            [
                ("name", text("SLAM")),
                ("description", text("Slams.")),
                ("animation", text("Move_MIST_GLOW")),
                ("flags", flags(&["FLAG_ECHOES"])),
            ],
        ))
        .expect("change");
    assert_eq!(staged.patches.len(), 4);
    for (path, line) in [
        (STATS, "        .flags = FLAG_ECHOES,"),
        (NAMES, "    [MOVE_FEN_SLAP] = _(\"SLAM\"),"),
        (TEXTS, "    \"Slams.\");"),
        (ANIMS, "\t.4byte Move_MIST_GLOW"),
    ] {
        assert_eq!(
            added(before.text(path), folder.text(path)),
            (vec![line.to_string()], 1),
            "{path}"
        );
    }
}

#[test]
fn replacing_a_value_a_build_setting_decides_is_done_with_a_warning() {
    let mut folder = expansion_with_moves();
    let staged = folder
        .stage(&update(
            "moves",
            "MOVE_MIST_GLOW",
            [
                ("power", FieldValue::U8(45)),
                ("flags", flags(&["touches"])),
            ],
        ))
        .expect("change");
    let codes: Vec<_> = staged
        .diagnostics
        .iter()
        .map(|d| (d.code.as_str(), d.severity))
        .collect();
    assert_eq!(
        codes,
        [("CONFIG_VALUE_REPLACED", DiagnosticSeverity::Warning)]
    );
    let text = folder.text(INFO);
    assert!(
        text.contains(".power = 45,")
            && text.contains(".echoes = FALSE,")
            && text.contains("        .touches = TRUE,\n    },\n\n    [MOVE_FEN_SLAP]"),
        "{text}"
    );
}

#[test]
fn a_description_two_moves_share_is_not_changed_for_both() {
    let mut folder = emerald_with_moves();
    folder.edit(TEXTS, "= sSlapsDescription", "= sMistGlowDescription");
    folder
        .stage(&update(
            "moves",
            "MOVE_FEN_SLAP",
            [("description", text("Slams."))],
        ))
        .expect("change");
    assert_eq!(
        read(&folder, "moves", "MOVE_MIST_GLOW")["description"],
        text("Glows in the\nmist.")
    );
    assert_eq!(
        read(&folder, "moves", "MOVE_FEN_SLAP")["description"],
        text("Slams.")
    );
}

#[test]
fn a_table_that_cannot_be_placed_exactly_is_refused() {
    let refused = ["UNSUPPORTED_SOURCE_LAYOUT"];
    let extra = [("animation", text("Move_MIST_GLOW"))];
    for (path, from, to) in [
        (
            ANIMS,
            "\t.4byte Move_MIST_GLOW\n",
            "\t.if 1\n\t.4byte Move_MIST_GLOW\n\t.endif\n",
        ),
        (ANIMS, "\t.4byte Move_MIST_GLOW\n", ""),
        (
            ANIMS,
            "\t.4byte Move_NONE\n",
            "\t.4byte Move_NONE, Move_NONE\n",
        ),
        (
            STATS,
            "    [MOVE_FEN_SLAP] =",
            "#ifdef MORE\n    [MOVE_FEN_SLAP] =",
        ),
        (NAMES, "gMoveNames[MOVES_COUNT]", "gOtherNames[MOVES_COUNT]"),
        (
            NUMBERS,
            "#define MOVES_COUNT 3",
            "#define MOVES_COUNT (LAST * 2)",
        ),
    ] {
        let mut folder = emerald_with_moves();
        folder.edit(path, from, to);
        if to.contains("#ifdef") {
            folder.edit(
                path,
                "        .flags = 0,\n    },\n",
                "        .flags = 0,\n    },\n#endif\n",
            );
        }
        assert_eq!(
            codes(folder.stage(&new_move("MOVE_FEN_DART", &extra))),
            refused,
            "{path}: {to}"
        );
    }
    let mut folder = emerald_with_moves();
    folder.edit(NUMBERS, "#define MOVES_COUNT 3", "#define MOVES_COUNT 512");
    assert_eq!(
        codes(folder.stage(&new_move("MOVE_FEN_DART", &extra))),
        ["NO_MOVE_NUMBERS_LEFT"]
    );
}

#[test]
fn every_wrong_value_in_a_move_is_named_at_once() {
    let mut folder = expansion_with_moves();
    let extra = [
        ("effect", text("EFFECT_HITT")),
        ("accuracy", FieldValue::U8(101)),
        ("animation", text("gBattleAnimMove_FenSlab")),
        ("flags", flags(&["bites"])),
        ("mood", text("calm")),
        ("description", text("\"); } evil(\\q")),
    ];
    let problems = folder
        .stage(&new_move("MOVE_FEN_DART", &extra))
        .expect_err("refused");
    let mut found: Vec<_> = problems
        .iter()
        .map(|p| (p.code.as_str(), p.field_path.as_deref().unwrap_or_default()))
        .collect();
    found.sort_unstable();
    found.dedup();
    assert_eq!(
        found,
        [
            ("CONSTRAINT_VIOLATION", "/fields/accuracy"),
            ("MISSING_FIELD", "/fields/category"),
            ("SCRIPT_NOT_FOUND", "/fields/animation"),
            ("UNENCODABLE_TEXT_CHAR", "/fields/description"),
            ("UNKNOWN_DECOMP_SYMBOL", "/fields/effect"),
            ("UNKNOWN_FIELD", "/fields/mood"),
            ("UNKNOWN_MOVE_FLAG", "/fields/flags"),
        ]
    );
    for (id, code) in [
        ("MOVE_FEN_SLAP", "MOVE_NAME_TAKEN"),
        ("FEN_DART", "INVALID_MOVE_ID"),
        ("MOVE_A] = {0}, [B", "INVALID_MOVE_ID"),
        ("MOVES_COUNT", "INVALID_MOVE_ID"),
    ] {
        let ready = [
            ("animation", text("gBattleAnimMove_FenSlap")),
            ("category", text("DAMAGE_CATEGORY_BODY")),
        ];
        assert_eq!(codes(folder.stage(&new_move(id, &ready))), [code], "{id}");
    }
}

#[test]
fn an_animation_can_use_only_what_the_folder_is_known_to_have() {
    let one = |op: ScriptOp| scripts::program(vec![op, ScriptOp::End]);
    let mut folder = expansion_with_moves();
    for (op, code) in [
        (
            verb("loadspritegfx", &["ANIM_TAG_REED"]),
            "UNKNOWN_DECOMP_SYMBOL",
        ),
        (
            verb(
                "createsprite",
                &["gReadSpriteTemplate", "ANIM_TARGET", "=2", "0", "0", "0"],
            ),
            "UNKNOWN_ANIM_PART",
        ),
        (
            verb(
                "createsprite",
                &["gReedSpriteTemplate", "ANIM_TARGET", "=2", "0"],
            ),
            "ANIM_VALUE_COUNT",
        ),
        (
            verb(
                "createvisualtask",
                &["AnimTask_Fade", "=2", "1", "2\n\tend"],
            ),
            "UNKNOWN_DECOMP_SYMBOL",
        ),
        (
            verb(
                "createvisualtask",
                &["AnimTask_Fade", "=2", "SLAP_SLOW", "RGB"],
            ),
            "UNKNOWN_DECOMP_SYMBOL",
        ),
        (verb("delay", &["=900"]), "CONSTRAINT_VIOLATION"),
        (verb("blendoff", &[]), "SCRIPT_COMMAND_MISSING"),
        (verb("call_shared", &["DimTheLight"]), "UNKNOWN_ANIM_PART"),
        (verb("dance", &[]), "UNKNOWN_SCRIPT_VERB"),
        (ScriptOp::FacePlayer, "NOT_AN_ANIM_STEP"),
    ] {
        assert_eq!(
            codes(animate(
                &mut folder,
                "gBattleAnimMove_FenDart",
                &one(op.clone())
            )),
            [code],
            "{op:?}"
        );
    }
    let open = scripts::program(vec![verb("call_shared", &["DimTheLights"])]);
    assert_eq!(
        codes(animate(&mut folder, "gBattleAnimMove_FenDart", &open)),
        ["UNTERMINATED_SCRIPT_BLOCK"]
    );
    for id in ["gBattleAnimMove_Fen Dart", "HollowFen_EventScript_Keeper"] {
        assert_eq!(
            animate(&mut folder, id, &dart())
                .expect_err("refused")
                .len(),
            1,
            "{id}"
        );
    }
}

#[test]
fn numbers_in_an_animation_are_written_as_they_were_checked() {
    let mut folder = expansion_with_moves();
    let sprite = |values: [&str; 3]| {
        let [a, b, c] = values;
        let args = ["gReedSpriteTemplate", "ANIM_TARGET", "=2", a, b, c];
        scripts::program(vec![verb("createsprite", &args), ScriptOp::End])
    };
    let id = "gBattleAnimMove_FenDart";
    animate(&mut folder, id, &sprite(["010", "0x1F", "-0x5"])).expect("numbers");
    let line = "\tcreatesprite gReedSpriteTemplate, ANIM_TARGET, 2, 8, 31, -5\n";
    assert!(folder.text(ANIMS).contains(line), "{}", folder.text(ANIMS));
    for wrong in ["0x-5", "08", "--1", "- 1", "+1", "1 ", "70000"] {
        assert_eq!(
            codes(animate(&mut folder, id, &sprite([wrong, "0", "0"]))),
            ["UNKNOWN_DECOMP_SYMBOL"],
            "{wrong}"
        );
    }
}

#[test]
fn replacing_an_animation_leaves_every_other_one_alone() {
    let mut folder = expansion_with_moves();
    let before = folder.clone();
    folder.edit(
        INFO,
        "= gBattleAnimMove_MistGlow",
        "= gBattleAnimMove_FenSlap",
    );
    let staged = animate(&mut folder, "gBattleAnimMove_FenSlap", &dart()).expect("replace");
    assert_eq!(staged.patches.len(), 1);
    assert_eq!(staged.diagnostics[0].code, "SHARED_ANIMATION");
    let after = folder.text(ANIMS);
    let old = before.text(ANIMS);
    let start = old.find("gBattleAnimMove_FenSlap").expect("label");
    assert!(
        after.starts_with(&old[..start])
            && after.ends_with(&old[old.find("\nDimTheLights").expect("label")..]),
        "{after}"
    );

    // `Move_FEN` with a block called `SLAP` would be `Move_FEN_SLAP`, which is another move's.
    let mut folder = emerald_with_moves();
    folder.edit(
        ANIMS,
        "General_Rain:\n",
        "Move_FEN:\n\tend\n\nGeneral_Rain:\n",
    );
    let mut two = scripts::program(vec![ScriptOp::Jump {
        target: "SLAP".into(),
    }]);
    two.blocks.push(ScriptBlock {
        label: "SLAP".into(),
        ops: vec![ScriptOp::End],
    });
    assert_eq!(
        codes(animate(&mut folder, "Move_FEN", &two)),
        ["SCRIPT_LABEL_IN_USE"]
    );
}

#[test]
fn a_folder_without_move_tables_still_reads_everything_else() {
    let folder = expansion();
    let schemas = DecompGen3Adapter.schemas(&folder).expect("schemas");
    assert!(schemas.iter().any(|s| s.id == "moves"));
    let problems = DecompGen3Adapter
        .list_entities(&folder, "moves")
        .expect_err("missing");
    assert_eq!(problems[0].code, "SOURCE_FILE_MISSING");
}

#[test]
fn reading_every_move_at_once_does_not_take_long() {
    for (mut folder, path, entry) in [
        (expansion_with_moves(), INFO, "MOVE_FEN_SLAP"),
        (emerald_with_moves(), STATS, "MOVE_FEN_SLAP"),
    ] {
        let text = folder.text(path).to_string();
        let start = text.find(&format!("    [{entry}]")).expect("entry");
        let end = text.rfind("};").expect("end");
        let more: String = (0..900)
            .map(|n| text[start..end].replacen(entry, &format!("MOVE_MADE_UP_{n}"), 1))
            .collect();
        folder.put(path, format!("{}{more}{}", &text[..end], &text[end..]));
        let started = std::time::Instant::now();
        let all = DecompGen3Adapter
            .read_entities(&folder, "moves")
            .expect("moves");
        assert_eq!(all.len(), 903);
        let took = started.elapsed();
        assert!(took < std::time::Duration::from_secs(5), "{path}: {took:?}");
    }
}

#[test]
fn fire_reds_own_description_file_is_used() {
    let mut folder = emerald_with_moves();
    for (path, bytes) in fire_red().files {
        folder.files.entry(path).or_insert(bytes);
    }
    folder.files.remove("src/battle_pyramid.c");
    folder.files.remove("src/contest.c");
    let text = folder.text(TEXTS).to_string();
    folder.files.remove(TEXTS);
    let text = text
        .replace("static const u8 s", "const u8 gMoveDescription_")
        .replace("= s", "= gMoveDescription_")
        .replace("Description[]", "[]")
        .replace("Description,", ",");
    folder.put("src/move_descriptions.c", text);
    let extra = [("animation", super::text("Move_FEN_SLAP"))];
    folder
        .stage(&new_move("MOVE_FEN_DART", &extra))
        .expect("move");
    let after = folder.text("src/move_descriptions.c");
    assert!(
        after.contains("\n\nconst u8 gMoveDescription_FenDart[] = _("),
        "{after}"
    );
    assert!(
        after.contains("[MOVE_FEN_DART - 1] = gMoveDescription_FenDart,"),
        "{after}"
    );
}

#[test]
fn a_list_of_animations_is_never_replaced_as_if_it_were_one() {
    let mut folder = emerald_with_moves();
    for list in ["gBattleAnims_Moves", "gBattleAnims_General"] {
        assert_eq!(
            codes(animate(&mut folder, list, &dart())),
            ["INVALID_SCRIPT_LABEL"]
        );
    }
}

#[test]
fn every_field_of_a_move_is_in_its_schema() {
    for folder in [emerald_with_moves(), expansion_with_moves()] {
        every_field_is_in_its_schema(&folder, &["overworld_sprites", "moves", "battle_anims"]);
    }
}
