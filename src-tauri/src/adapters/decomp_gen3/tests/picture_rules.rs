//! Which picture a new one is copied from, and what stops it from being set up.

use super::sprites::*;
use super::*;

const NEW: &str = "OBJ_EVENT_GFX_FEN_WARDEN";
const PICTURES: &str = "src/data/object_events/object_event_graphics.h";
const FRAMES: &str = "src/data/object_events/object_event_pic_tables.h";
const INFO: &str = "src/data/object_events/object_event_graphics_info.h";
const MOVEMENT: &str = "src/event_object_movement.c";
const RULES: &str = "spritesheet_rules.mk";
const LOOKS: &str = "include/constants/event_objects.h";
const MOTH: &str = "graphics/object_events/pics/people/moth_keeper.png";
const LAMP: &str = "graphics/object_events/pics/people/lamp_girl.png";
const MARSH: &str = "#define OBJ_EVENT_PAL_TAG_MARSH 0x1103\n";
const ROW: &str = "    {gObjectEventPal_Marsh, OBJ_EVENT_PAL_TAG_MARSH},\n";

const NO_TEMPLATE: &str = "UNSUPPORTED_SPRITE_SHEET";
const UNCLEAR: &str = "UNSUPPORTED_SOURCE_LAYOUT";

fn base() -> Folder {
    with_pictures(emerald())
}

fn edited(path: &str, from: &str, to: &str) -> Folder {
    let mut folder = base();
    folder.edit(path, from, to);
    folder
}

fn stage(folder: &Folder, id: &str, width: u32) -> WorkspaceResult<StagedFiles> {
    let spec = picture(width, 32);
    DecompGen3Adapter.stage_asset(folder, "overworld_sprites", Some(&id.into()), &spec)
}

/// The folder with the lamp girl walking like the moth keeper.
fn both_walk() -> Folder {
    edited(INFO, "sAnimTable_Lamp", "sAnimTable_Standard")
}

#[test]
fn pictures_are_listed_with_what_can_be_done_to_them() {
    let mut folder = base();
    let can = |folder: &Folder| {
        let all = DecompGen3Adapter.schemas(folder).expect("schemas");
        let found = all.into_iter().find(|s| s.id == "overworld_sprites");
        found.expect("pictures").operations
    };
    let both = [SchemaOperation::Read, SchemaOperation::Create];
    assert_eq!(can(&folder), both);
    let one = read(&folder, "overworld_sprites", "OBJ_EVENT_GFX_LAMP_GIRL");
    assert_eq!(one["graphics_id"], text("OBJ_EVENT_GFX_LAMP_GIRL"));
    let none = DecompGen3Adapter.read_entity(&folder, "overworld_sprites", &NEW.into());
    assert_eq!(codes(none).len(), 1);
    folder.files.remove("include/constants/flags.h");
    assert_eq!(can(&folder), [SchemaOperation::Read]);
}

#[test]
fn a_pictures_name_can_have_digits_and_forty_letters() {
    let long = |letters: usize| format!("OBJ_EVENT_GFX_{}", "A".repeat(letters));
    for (id, fits) in [
        ("OBJ_EVENT_GFX_WARDEN_2".to_string(), true),
        (long(40), true),
        (long(41), false),
    ] {
        let want: &[&str] = if fits { &[] } else { &["INVALID_ASSET_ID"] };
        assert_eq!(codes(stage(&base(), &id, 144)), want, "{id}");
    }
}

#[test]
fn the_one_copied_is_whoever_has_the_same_sheet_wherever_they_are() {
    let mut folder = both_walk();
    folder.apply(&stage(&folder, NEW, 48).expect("like the lamp girl"));
    let frames =
        "sPicTable_FenWarden[] = {\n    overworld_frame(gObjectEventPic_FenWarden, 2, 4, 0),\n};\n";
    assert!(folder.text(FRAMES).ends_with(frames));
    let rule = "$(OBJEVENTGFXDIR)/people/fen_warden.4bpp: %.4bpp: %.png\n\t$(GFX) $< $@ -mwidth 2 -mheight 4\n\n";
    let rules = format!("{rule}{}", base().text(RULES));
    assert_eq!(folder.text(RULES), rules);

    let problems = stage(&both_walk(), NEW, 96).expect_err("nobody has it");
    assert_eq!(problems[0].code, NO_TEMPLATE);
    assert_eq!(problems[0].constraints["sizes"], "144 by 32, 48 by 32");
}

#[test]
fn two_people_with_the_same_sheet_must_be_cut_the_same_way() {
    let mut folder = both_walk();
    folder.files.insert(LAMP.into(), sheet(144, 32, 1));
    assert_eq!(notes(stage(&folder, NEW, 144)), ["SHARED_PALETTE_SLOT"]);
    let second = folder.text(INFO).replacen(".width = 16", ".width = 32", 1);
    folder.put(INFO, second);
    assert_eq!(codes(stage(&folder, NEW, 144)), [NO_TEMPLATE]);
}

#[test]
fn someone_set_up_in_a_way_that_cannot_be_followed_is_not_copied() {
    let twice = format!("{ROW}{ROW}");
    let maybe = format!("#ifdef EXTRA\n{ROW}#endif\n");
    let inside =
        "    {gObjectEventPal_Marsh,\n#if 1\n    OBJ_EVENT_PAL_TAG_MARSH\n#endif\n    },\n";
    for (path, from, to) in [
        (MOVEMENT, ROW, twice.as_str()),
        (MOVEMENT, ROW, &maybe),
        (MOVEMENT, ROW, inside),
        (FRAMES, "Pic_MothKeeper, 2, 4, 1", "Pic_NightMoth, 2, 4, 1"),
        (
            PICTURES,
            "moth_keeper.4bpp\"",
            "moth_keeper.4bpp\", \"b.4bpp\"",
        ),
    ] {
        let folder = edited(path, from, to);
        assert_eq!(codes(stage(&folder, NEW, 144)), [NO_TEMPLATE], "{to}");
    }
    let mut folder = base();
    folder.files.get_mut(MOTH).expect("sheet")[0] = 0;
    assert_eq!(codes(stage(&folder, NEW, 144)), [NO_TEMPLATE], "not a PNG");
}

#[test]
fn a_name_the_folder_uses_for_something_else_is_taken() {
    let more = "const u32 gObjectEventPic_FenWarden[] = INCBIN_U32(\"b.4bpp\");\n";
    let mut folder = base();
    let all = format!("{}{more}", folder.text(PICTURES));
    folder.put(PICTURES, all);
    assert_eq!(codes(stage(&folder, NEW, 144)), ["SPRITE_NAME_TAKEN"]);

    let tag = "#define OBJ_EVENT_PAL_TAG_FEN_WARDEN 0x1110\n";
    let folder = edited(MOVEMENT, MARSH, &format!("{tag}{MARSH}"));
    assert_eq!(codes(stage(&folder, NEW, 144)), ["SPRITE_NAME_TAKEN"]);
}

#[test]
fn a_palette_number_goes_where_the_others_are() {
    let mut folder = base();
    let tags = "#define OBJ_EVENT_PAL_TAG_MARSH 0x1103\n#define OBJ_EVENT_PAL_TAG_OTHER 0x1104\n#define OBJ_EVENT_PAL_TAG_NONE  0x11FF\n";
    folder.edit(MOVEMENT, tags, "");
    let first = "#define OBJ_EVENT_GFX_MOTH_KEEPER 0\n";
    folder.edit(LOOKS, first, &format!("{tags}{first}"));
    folder.apply(&stage(&folder, NEW, 144).expect("stage"));
    let new = format!("#define OBJ_EVENT_PAL_TAG_FEN_WARDEN 0x1105\n{tags}{first}");
    assert!(folder.text(LOOKS).contains(&new));

    let maybe = format!("#ifdef EXTRA\n{MARSH}#endif\n");
    let folder = edited(MOVEMENT, MARSH, &maybe);
    assert_eq!(codes(stage(&folder, NEW, 144)), [UNCLEAR]);
}

#[test]
fn the_shared_palette_slot_may_be_a_constant_or_already_in_use() {
    let mut folder = edited(MOVEMENT, "PALSLOT_NPC_SPECIAL", "0");
    let mut used = folder.clone();
    used.edit(INFO, "PALSLOT_NPC_1", "PALSLOT_NPC_SPECIAL");
    assert_eq!(notes(stage(&used, NEW, 144)), ["SHARED_PALETTE_SLOT"]);
    let slots = "#define PALSLOT_NPC_SPECIAL 10\n";
    folder.put("include/constants/slots.h", slots);
    assert_eq!(notes(stage(&folder, NEW, 144)), ["SHARED_PALETTE_SLOT"]);
}

#[test]
fn a_build_rule_is_copied_only_when_its_name_is_all_that_changes() {
    let mut folder = base();
    let rules = folder.text(RULES).trim_end().to_string();
    folder.put(RULES, rules.clone());
    folder.apply(&stage(&folder, NEW, 144).expect("no last line end"));
    let start = rules.find("$(OBJEVENTGFXDIR)/people/moth").expect("rule");
    let rule = &rules[start..];
    let copy = rule.replace("moth_keeper", "fen_warden");
    let want = format!("{}{copy}\n\n{rule}", &rules[..start]);
    assert_eq!(folder.text(RULES), want);

    let named = "/people/moth_keeper.4bpp: graphics/people/moth_keeper.png\n";
    let folder = edited(RULES, "/people/moth_keeper.4bpp: %.4bpp: %.png\n", named);
    assert_eq!(codes(stage(&folder, NEW, 144)), [UNCLEAR]);
}

#[test]
fn a_number_that_is_taken_says_by_whom_and_how_surely() {
    let count = "#define NUM_OBJ_EVENT_GFX         2\n";
    let sure = format!("#define OBJ_EVENT_GFX_BIG 2\n{count}");
    let either =
        "#ifdef C\n#define OBJ_EVENT_GFX_BIG 2\n#else\n#define OBJ_EVENT_GFX_BIG 7\n#endif\n";
    let unsure = format!("{either}{count}");
    for (lines, want) in [
        (sure, "2, already belongs to OBJ_EVENT_GFX_BIG."),
        (
            unsure,
            "In some builds the new picture could get the same number as OBJ_EVENT_GFX_BIG.",
        ),
    ] {
        let problems = stage(&edited(LOOKS, count, &lines), NEW, 144).expect_err("taken");
        assert!(problems[0].message.ends_with(want), "{:?}", problems[0]);
    }
    let plain = "#define OBJ_EVENT_GFX_MOTH_KEEPER 0\n#define OBJ_EVENT_GFX_LAMP_GIRL   1\n";
    let list = "enum {\n    OBJ_EVENT_GFX_MOTH_KEEPER,\n    OBJ_EVENT_GFX_LAMP_GIRL,\n#ifdef A\n    OBJ_EVENT_GFX_P,\n#endif\n    NUM_OBJ_EVENT_GFX,\n};\n#define OBJ_EVENT_GFX_BIG 2\n";
    let folder = edited(LOOKS, &format!("{plain}{count}"), list);
    let problems = stage(&folder, NEW, 144).expect_err("2 in some builds");
    let message = &problems[0].message;
    assert!(message.starts_with("In some builds"), "{message}");
}

#[test]
fn a_picture_number_over_one_byte_needs_room_everywhere_it_is_kept() {
    let mut folder = edited(LOOKS, "GFX         2", "GFX         300");
    assert_eq!(notes(stage(&folder, NEW, 144)), ["SHARED_PALETTE_SLOT"]);
    let path = "include/global.fieldmap.h";
    let more = "struct Other {\n    u16 graphicsId;\n};\n";
    let wide = format!("{}{more}", folder.text(path));
    folder.put(path, wide.clone());
    assert_eq!(notes(stage(&folder, NEW, 144)), ["SHARED_PALETTE_SLOT"]);
    let narrow = more.replace("u16", "u8");
    folder.put(path, wide.replace(more, &narrow));
    let refused = codes(stage(&folder, NEW, 144));
    assert_eq!(refused, ["NO_SPRITE_NUMBERS_LEFT"]);
}

#[test]
fn a_function_above_the_copied_set_up_stays_where_it_is() {
    let function = "static int Tall(void) { return 32; }\n";
    let first = "const struct ObjectEventGraphicsInfo gObjectEventGraphicsInfo_MothKeeper = {";
    let mut folder = edited(INFO, first, &format!("{function}{first}"));
    folder.apply(&stage(&folder, NEW, 144).expect("stage"));
    let info = folder.text(INFO);
    assert_eq!(info.matches("Tall").count(), 1, "{info}");
    assert!(info.contains(&first.replace("MothKeeper", "FenWarden")));
}

#[test]
fn a_name_or_number_in_a_header_that_cannot_be_read_still_counts() {
    let odd = |line: &str| {
        let mut folder = base();
        let text = format!("{line}\n#if 0\ndon't\n#endif\n");
        folder.put("include/constants/odd.h", text);
        stage(&folder, NEW, 144)
    };
    let own = format!("#define {NEW} 77");
    assert_eq!(codes(odd(&own)), ["SPRITE_NAME_TAKEN"]);
    let unknown = ["SHARED_PALETTE_SLOT", "SPRITE_NUMBER_UNKNOWN"];
    assert_eq!(notes(odd("#define OBJ_EVENT_GFX_OLD 2")), unknown);
    let palette = "#define OBJ_EVENT_PAL_TAG_OLD 0x1105";
    assert_eq!(codes(odd(palette)), [UNCLEAR]);
    let other = "#define FLAG_OLD 2";
    assert_eq!(notes(odd(other)), ["SHARED_PALETTE_SLOT"]);
}

#[test]
fn a_new_palette_does_not_take_a_number_written_another_way_or_elsewhere() {
    let third = |value: &str| format!("#define OBJ_EVENT_PAL_TAG_THIRD {value}\n");
    let sum = third("(OBJ_EVENT_PAL_TAG_OTHER + 1)");
    let mut elsewhere = base();
    elsewhere.put("include/constants/tags.h", third("0x1105"));
    for mut folder in [edited(MOVEMENT, MARSH, &format!("{sum}{MARSH}")), elsewhere] {
        folder.apply(&stage(&folder, NEW, 144).expect("the next one"));
        let line = "#define OBJ_EVENT_PAL_TAG_FEN_WARDEN 0x1106\n";
        assert!(folder.text(MOVEMENT).contains(line));
    }
    let unknown = format!("{}{MARSH}", third("sizeof(int)"));
    let folder = edited(MOVEMENT, MARSH, &unknown);
    assert_eq!(codes(stage(&folder, NEW, 144)), [UNCLEAR]);
}

#[test]
fn a_build_rule_is_copied_to_its_end_or_not_at_all() {
    let name = "$(OBJEVENTGFXDIR)/people/moth_keeper.4bpp";
    let rule = format!("{name}: %.4bpp: %.png\n\t$(GFX) $< $@ -mwidth 2 -mheight 4\n");
    for whole in [
        rule.replace(": %.png", ": \\\n    %.png"),
        rule.replace(" -mwidth", " \\\n    -mwidth"),
        rule.replace("4bpp: %.png\n", "4bpp: %.png \\\r\n  tools\n"),
    ] {
        let mut folder = edited(RULES, &rule, &whole);
        folder.apply(&stage(&folder, NEW, 144).expect("stage"));
        let copy = whole.replace("moth_keeper", "fen_warden");
        let want = format!("{copy}\n{whole}");
        assert!(
            folder.text(RULES).ends_with(&want),
            "{}",
            folder.text(RULES)
        );
    }
    let two = rule.replacen(": ", " $(OBJEVENTGFXDIR)/people/other.4bpp: ", 1);
    let two_last = format!("$(OBJEVENTGFXDIR)/people/other.4bpp {rule}");
    let listed = format!(
        "TALL := \\\n  {name}\n{}",
        rule.replacen(name, "$(TALL)", 1)
    );
    for unclear in [two, two_last, listed] {
        let folder = edited(RULES, &rule, &unclear);
        assert_eq!(codes(stage(&folder, NEW, 144)), [UNCLEAR], "{unclear}");
    }
    let mentioned = format!("# {name} is tall\nall.bin: {name}\n{rule}");
    let folder = edited(RULES, &rule, &mentioned);
    assert_eq!(notes(stage(&folder, NEW, 144)), ["SHARED_PALETTE_SLOT"]);
}

#[test]
fn a_declaration_an_if_cuts_in_two_is_not_copied() {
    let split = "#if WIDE\nconst u32\n#else\nconst u8\n#endif\ngObjectEventPic_MothKeeper";
    let folder = edited(PICTURES, "const u32 gObjectEventPic_MothKeeper", split);
    assert_eq!(codes(stage(&folder, NEW, 144)), [NO_TEMPLATE]);
}
