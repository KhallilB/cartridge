use super::*;
use crate::adapters::decomp_gen3::DecompGen3Adapter;

const DIR: &str = "src/data/object_events";
const PICS: &str = "graphics/object_events/pics/people";
const PALS: &str = "graphics/object_events/palettes";

/// A 4-bit PNG whose every pixel is the same number, in made-up colours.
pub(super) fn sheet(width: u32, height: u32, index: u8) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Indexed);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_palette(
        (0..16_u8)
            .flat_map(|n| [n * 8, 248 - n * 8, n * 16])
            .collect::<Vec<_>>(),
    );
    encoder.set_trns(vec![0]);
    let mut writer = encoder.write_header().expect("header");
    let pixels: Vec<u8> = (0..width * height)
        .map(|n| if n == 1 { 5 } else { index })
        .collect();
    writer.write_image_data(&pixels).expect("pixels");
    writer.finish().expect("finish");
    out
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let chunk = |part: &[u8]| {
        let bits =
            part.iter().fold(0_u32, |all, b| all << 8 | u32::from(*b)) << (8 * (3 - part.len()));
        (0..4)
            .map(move |n| match n <= part.len() {
                true => LETTERS[(bits >> (18 - 6 * n) & 63) as usize] as char,
                false => '=',
            })
            .collect::<String>()
    };
    bytes.chunks(3).map(chunk).collect()
}

pub(crate) fn picture(width: u32, height: u32) -> AssetSpec {
    AssetSpec {
        input: AssetInput::PngBase64(base64(&sheet(width, height, 3))),
        palette_mode: PaletteMode::IndexedExact,
        vram_safe_lz77: true,
    }
}

/// Adds the files that register pictures of people.
pub(crate) fn with_pictures(mut folder: Folder) -> Folder {
    folder.put(&format!("{DIR}/object_event_graphics.h"), format!("const u32 gObjectEventPic_MothKeeper[] = INCBIN_U32(\"{PICS}/moth_keeper.4bpp\");\nconst u32 gObjectEventPic_LampGirl[] = INCBIN_U32(\"{PICS}/lamp_girl.4bpp\");\nconst u16 gObjectEventPal_Marsh[] = INCBIN_U16(\"{PALS}/marsh.gbapal\");\n"));
    folder.put(&format!("{DIR}/object_event_pic_tables.h"), "static const struct SpriteFrameImage sPicTable_MothKeeper[] = {\n    overworld_frame(gObjectEventPic_MothKeeper, 2, 4, 0),\n    overworld_frame(gObjectEventPic_MothKeeper, 2, 4, 1),\n};\n\nstatic const struct SpriteFrameImage sPicTable_LampGirl[] = {\n    overworld_frame(gObjectEventPic_LampGirl, 2, 4, 0),\n};\n");
    let info = |code: &str, anims: &str| {
        format!("const struct ObjectEventGraphicsInfo gObjectEventGraphicsInfo_{code} = {{\n    .paletteTag = OBJ_EVENT_PAL_TAG_MARSH,\n    .reflectionPaletteTag = OBJ_EVENT_PAL_TAG_NONE,\n    .width = 16,\n    .height = 32,\n    .paletteSlot = PALSLOT_NPC_1,\n    .anims = {anims},\n    .images = sPicTable_{code},\n}};\n")
    };
    folder.put(
        &format!("{DIR}/object_event_graphics_info.h"),
        info("MothKeeper", "sAnimTable_Standard") + "\n" + &info("LampGirl", "sAnimTable_Lamp"),
    );
    folder.put(&format!("{DIR}/object_event_graphics_info_pointers.h"), "const struct ObjectEventGraphicsInfo gObjectEventGraphicsInfo_MothKeeper;\nconst struct ObjectEventGraphicsInfo gObjectEventGraphicsInfo_LampGirl;\n\nconst struct ObjectEventGraphicsInfo *const gObjectEventGraphicsInfoPointers[NUM_OBJ_EVENT_GFX] = {\n    [OBJ_EVENT_GFX_MOTH_KEEPER] = &gObjectEventGraphicsInfo_MothKeeper,\n    [OBJ_EVENT_GFX_LAMP_GIRL] =   &gObjectEventGraphicsInfo_LampGirl,\n};\n");
    folder.put("src/event_object_movement.c", "#include \"global.h\"\n\n#define OBJ_EVENT_PAL_TAG_MARSH 0x1103\n#define OBJ_EVENT_PAL_TAG_OTHER 0x1104\n#define OBJ_EVENT_PAL_TAG_NONE  0x11FF\n\nstatic const struct SpritePalette sObjectEventSpritePalettes[] = {\n    {gObjectEventPal_Marsh, OBJ_EVENT_PAL_TAG_MARSH},\n    {}, // } the end\n};\n\nstatic int Slot(void) { return PALSLOT_NPC_SPECIAL; }\n");
    folder.put("spritesheet_rules.mk", "$(OBJEVENTGFXDIR)/people/lamp_girl.4bpp: %.4bpp: %.png\n\t$(GFX) $< $@ -mwidth 2 -mheight 4\n\n$(OBJEVENTGFXDIR)/people/moth_keeper.4bpp: %.4bpp: %.png\n\t$(GFX) $< $@ -mwidth 2 -mheight 4\n");
    folder.put(
        "include/global.fieldmap.h",
        "struct ObjectEventTemplate {\n    u8 localId;\n    u16 graphicsId;\n};\n",
    );
    folder
        .files
        .insert(format!("{PICS}/moth_keeper.png"), sheet(144, 32, 1));
    folder
        .files
        .insert(format!("{PICS}/lamp_girl.png"), sheet(48, 32, 1));
    folder.put(&format!("{PALS}/marsh.pal"), "JASC-PAL\r\n");
    folder
}

fn stage(folder: &Folder, id: &str, spec: &AssetSpec) -> WorkspaceResult<StagedFiles> {
    DecompGen3Adapter.stage_asset(folder, "overworld_sprites", Some(&id.into()), spec)
}

#[test]
fn a_new_picture_is_set_up_everywhere_one_like_it_is() {
    let mut folder = with_pictures(emerald());
    let before = folder.clone();
    let staged = stage(&folder, "OBJ_EVENT_GFX_FEN_WARDEN", &picture(144, 32)).expect("stage");
    assert_eq!(staged.resolved_id, "OBJ_EVENT_GFX_FEN_WARDEN");
    let [warning] = staged.diagnostics.as_slice() else {
        panic!("{:?}", staged.diagnostics);
    };
    assert_eq!(
        (warning.code.as_str(), warning.severity),
        ("SHARED_PALETTE_SLOT", DiagnosticSeverity::Warning)
    );
    folder.apply(&staged);

    let mut want = before.clone();
    let path = |name: &str| format!("{DIR}/{name}");
    let pics = format!("{PICS}/moth_keeper.4bpp\");\n");
    want.edit(&path("object_event_graphics.h"), &pics, &format!("{pics}const u32 gObjectEventPic_FenWarden[] = INCBIN_U32(\"{PICS}/fen_warden.4bpp\");\n"));
    let pals = format!("{PALS}/marsh.gbapal\");\n");
    want.edit(&path("object_event_graphics.h"), &pals, &format!("{pals}const u16 gObjectEventPal_FenWarden[] = INCBIN_U16(\"{PALS}/fen_warden.gbapal\");\n"));
    let table = before
        .text(&path("object_event_pic_tables.h"))
        .split_inclusive("};\n")
        .next()
        .expect("table")
        .to_string();
    want.edit(
        &path("object_event_pic_tables.h"),
        &table,
        &format!("{table}\n{}", table.replace("MothKeeper", "FenWarden")),
    );
    let info = before
        .text(&path("object_event_graphics_info.h"))
        .split_inclusive("};\n")
        .next()
        .expect("info")
        .to_string();
    let copy = info
        .replace("MothKeeper", "FenWarden")
        .replace("TAG_MARSH", "TAG_FEN_WARDEN")
        .replace("PALSLOT_NPC_1", "PALSLOT_NPC_SPECIAL");
    want.edit(
        &path("object_event_graphics_info.h"),
        &info,
        &format!("{info}\n{copy}"),
    );
    let pointers = path("object_event_graphics_info_pointers.h");
    want.edit(
        &pointers,
        "_MothKeeper;\n",
        "_MothKeeper;\nconst struct ObjectEventGraphicsInfo gObjectEventGraphicsInfo_FenWarden;\n",
    );
    want.edit(
        &pointers,
        "_LampGirl,\n",
        "_LampGirl,\n    [OBJ_EVENT_GFX_FEN_WARDEN] = &gObjectEventGraphicsInfo_FenWarden,\n",
    );
    let movement = "src/event_object_movement.c";
    want.edit(
        movement,
        "#define OBJ_EVENT_PAL_TAG_MARSH",
        "#define OBJ_EVENT_PAL_TAG_FEN_WARDEN 0x1105\n#define OBJ_EVENT_PAL_TAG_MARSH",
    );
    want.edit(
        movement,
        "    {gObj",
        "    {gObjectEventPal_FenWarden, OBJ_EVENT_PAL_TAG_FEN_WARDEN},\n    {gObj",
    );
    want.edit(
        "include/constants/event_objects.h",
        "#define NUM_OBJ_EVENT_GFX         2",
        "#define OBJ_EVENT_GFX_FEN_WARDEN  2\n#define NUM_OBJ_EVENT_GFX         3",
    );
    let rule = "$(OBJEVENTGFXDIR)/people/moth_keeper.4bpp: %.4bpp: %.png\n\t$(GFX) $< $@ -mwidth 2 -mheight 4\n";
    want.edit(
        "spritesheet_rules.mk",
        rule,
        &format!("{}\n{rule}", rule.replace("moth_keeper", "fen_warden")),
    );
    let png = folder
        .files
        .remove(&format!("{PICS}/fen_warden.png"))
        .expect("png");
    let pal = folder
        .files
        .remove(&format!("{PALS}/fen_warden.pal"))
        .expect("pal");
    for (path, bytes) in &folder.files {
        assert_eq!(
            String::from_utf8_lossy(bytes),
            String::from_utf8_lossy(&want.files[path]),
            "{path}"
        );
    }
    assert_eq!(folder.files.len(), want.files.len());

    let mut decoder = png::Decoder::new(std::io::Cursor::new(&png));
    decoder.set_transformations(png::Transformations::IDENTITY);
    let mut reader = decoder.read_info().expect("png");
    let info = reader.info();
    assert_eq!(
        (info.width, info.height, info.bit_depth, info.color_type),
        (144, 32, png::BitDepth::Four, png::ColorType::Indexed)
    );
    let colours = info.palette.as_deref().expect("palette").to_vec();
    assert_eq!(colours.len(), 48);
    let mut rows = vec![0; reader.output_buffer_size().expect("size")];
    reader.next_frame(&mut rows).expect("pixels");
    assert_eq!(rows[0], 0x35);
    assert!(rows[1..].iter().all(|b| *b == 0x33));
    // The build keeps five bits of each colour, so those are what must survive.
    assert_eq!(colours[15].wrapping_div(8), 5);
    let pal = String::from_utf8(pal).expect("text");
    let lines: Vec<_> = pal.split("\r\n").collect();
    assert_eq!(&lines[..3], ["JASC-PAL", "0100", "16"]);
    assert_eq!(
        lines[8],
        format!("{} {} {}", colours[15], colours[16], colours[17])
    );
    assert_eq!(lines.len(), 20);
}

#[test]
fn a_picture_that_cannot_be_set_up_safely_is_refused() {
    let base = with_pictures(emerald());
    let refused = |folder: &Folder, id: &str, spec: &AssetSpec| codes(stage(folder, id, spec));
    let good = "OBJ_EVENT_GFX_FEN_WARDEN";
    for id in [
        "OBJ_EVENT_GFX_../../X",
        "FEN",
        "OBJ_EVENT_GFX_",
        "OBJ_EVENT_GFX_fen",
        "OBJ_EVENT_GFX_VAR_9",
        "OBJ_EVENT_GFX_A__B",
    ] {
        assert_eq!(
            refused(&base, id, &picture(144, 32)),
            ["INVALID_ASSET_ID"],
            "{id}"
        );
    }
    assert_eq!(
        refused(&base, "OBJ_EVENT_GFX_LAMP_GIRL", &picture(144, 32)),
        ["SPRITE_NAME_TAKEN"]
    );
    // Only the walking sheet's size is known; the lamp's own animation isn't copied.
    assert_eq!(
        refused(&base, good, &picture(48, 32)),
        ["UNSUPPORTED_SPRITE_SHEET"]
    );

    let with = |path: &str, from: &str, to: &str| {
        let mut folder = base.clone();
        folder.edit(path, from, to);
        folder
    };
    let narrow = with(
        "include/global.fieldmap.h",
        "u16 graphicsId",
        "u8 graphicsId",
    );
    assert!(refused(&narrow, good, &picture(144, 32)).is_empty());
    let mut full = narrow.clone();
    full.edit(
        "include/constants/event_objects.h",
        "GFX         2",
        "GFX         239",
    );
    assert_eq!(
        refused(&full, good, &picture(144, 32)),
        ["NO_SPRITE_NUMBERS_LEFT"]
    );
    let clash = with(
        "include/constants/event_objects.h",
        "#define NUM_",
        "#define OBJ_EVENT_GFX_BIG 2\n#define NUM_",
    );
    assert_eq!(
        refused(&clash, good, &picture(144, 32)),
        ["NO_SPRITE_NUMBERS_LEFT"]
    );
    let no_slot = with("src/event_object_movement.c", "PALSLOT_NPC_SPECIAL", "0");
    assert_eq!(
        refused(&no_slot, good, &picture(144, 32)),
        ["UNSUPPORTED_SOURCE_LAYOUT"]
    );
    let no_tags = with("src/event_object_movement.c", "0x11FF", "0x1105");
    assert_eq!(
        refused(&no_tags, good, &picture(144, 32)),
        ["UNSUPPORTED_SOURCE_LAYOUT"]
    );
    let mut taken = base.clone();
    taken.put(&format!("{PALS}/fen_warden.pal"), "mine");
    assert_eq!(
        refused(&taken, good, &picture(144, 32)),
        ["SPRITE_NAME_TAKEN"]
    );
}

#[test]
fn a_person_can_use_a_picture_and_script_made_just_before() {
    let mut folder = with_pictures(expansion());
    let staged = stage(&folder, "OBJ_EVENT_GFX_FEN_WARDEN", &picture(144, 32)).expect("picture");
    folder.apply(&staged);
    let script = super::scripts::program(vec![
        ScriptOp::Message {
            text: "Hello.".into(),
        },
        ScriptOp::End,
    ]);
    let id: EntityId = "MAP_HOLLOW_FEN:Fen_Warden".into();
    let script = DecompGen3Adapter
        .stage_script(&folder, "map_scripts", Some(&id), &script)
        .expect("script");
    folder.apply(&script);
    let person = create(
        "map_npcs",
        [
            ("map_id", text("MAP_HOLLOW_FEN")),
            ("sprite", FieldValue::EntityRef(staged.resolved_id)),
            ("script", FieldValue::EntityRef(script.resolved_id)),
            ("x", FieldValue::U8(1)),
            ("y", FieldValue::U8(1)),
        ],
    );
    let id = folder.stage(&person).expect("person").resolved_id;
    let person = read(&folder, "map_events", &id);
    assert_eq!(
        person["graphics_id"],
        FieldValue::EntityRef("OBJ_EVENT_GFX_FEN_WARDEN".into())
    );
    assert_eq!(person["script"], FieldValue::EntityRef("Fen_Warden".into()));
}

#[test]
fn a_palette_slot_only_mentioned_in_a_comment_or_unbuilt_code_is_not_there() {
    let slot = "static int Slot(void) { return PALSLOT_NPC_SPECIAL; }\n";
    for gone in [
        "// PALSLOT_NPC_SPECIAL\n".to_string(),
        format!("#if 0\n{slot}#endif\n"),
    ] {
        let mut folder = with_pictures(emerald());
        folder.edit("src/event_object_movement.c", slot, &gone);
        let staged = stage(&folder, "OBJ_EVENT_GFX_FEN_WARDEN", &picture(144, 32));
        assert_eq!(codes(staged), ["UNSUPPORTED_SOURCE_LAYOUT"], "{gone}");
    }
}

#[test]
fn a_palette_slot_only_some_builds_have_is_pointed_out() {
    let slot = "static int Slot(void) { return PALSLOT_NPC_SPECIAL; }\n";
    let mut folder = with_pictures(emerald());
    let maybe = format!("#ifdef EXTRA\n{slot}#endif\n");
    folder.edit("src/event_object_movement.c", slot, &maybe);
    let staged = stage(&folder, "OBJ_EVENT_GFX_FEN_WARDEN", &picture(144, 32)).expect("stage");
    let codes: Vec<_> = staged.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["SHARED_PALETTE_SLOT", "NAME_DEPENDS_ON_BUILD"]);
}

#[test]
fn a_new_palette_does_not_take_a_number_some_builds_use() {
    let other = "#define OBJ_EVENT_PAL_TAG_OTHER 0x1104\n";
    for (lines, want) in [
        (format!("#ifdef EXTRA\n{other}#endif\n"), "0x1105"),
        (format!("#if 0\n{other}#endif\n"), "0x1104"),
    ] {
        let mut folder = with_pictures(emerald());
        folder.edit("src/event_object_movement.c", other, &lines);
        let staged = stage(&folder, "OBJ_EVENT_GFX_FEN_WARDEN", &picture(144, 32));
        folder.apply(&staged.expect("stage"));
        let line = format!("#define OBJ_EVENT_PAL_TAG_FEN_WARDEN {want}\n");
        let text = folder.text("src/event_object_movement.c");
        assert!(text.contains(&line), "{text}");
    }
}

#[test]
fn a_new_picture_can_follow_one_only_some_builds_have() {
    let path = "include/constants/event_objects.h";
    let mut folder = with_pictures(emerald());
    let start = "#define OBJ_EVENT_GFX_MOTH_KEEPER 0\n#define OBJ_EVENT_GFX_LAMP_GIRL   1\n#define NUM_OBJ_EVENT_GFX         2\n";
    let listed = "enum {\n    OBJ_EVENT_GFX_MOTH_KEEPER,\n    OBJ_EVENT_GFX_LAMP_GIRL,\n#ifdef EXTRA\n    OBJ_EVENT_GFX_EXTRA,\n#endif\n    NUM_OBJ_EVENT_GFX,\n};\n";
    folder.edit(path, start, listed);
    let staged = stage(&folder, "OBJ_EVENT_GFX_FEN_WARDEN", &picture(144, 32)).expect("stage");
    folder.apply(&staged);
    let after = "#endif\n    OBJ_EVENT_GFX_FEN_WARDEN,\n    NUM_OBJ_EVENT_GFX,\n";
    assert!(folder.text(path).contains(after), "{}", folder.text(path));
}

const LOOKS: &str = "include/constants/event_objects.h";
const PLAIN: &str = "#define OBJ_EVENT_GFX_MOTH_KEEPER 0\n#define OBJ_EVENT_GFX_LAMP_GIRL   1\n#define NUM_OBJ_EVENT_GFX         2\n";

#[test]
fn a_number_another_picture_may_have_is_not_given_to_a_new_one() {
    let listed = |more: &str, after: &str| {
        let mut folder = with_pictures(emerald());
        let list = format!("enum {{\n    OBJ_EVENT_GFX_MOTH_KEEPER,\n    OBJ_EVENT_GFX_LAMP_GIRL,\n{more}    NUM_OBJ_EVENT_GFX,\n}};\n{after}");
        folder.edit(LOOKS, PLAIN, &list);
        stage(&folder, "OBJ_EVENT_GFX_FEN_WARDEN", &picture(144, 32))
    };
    let one = "#ifdef A\n    OBJ_EVENT_GFX_P,\n#endif\n";
    let two = "#ifdef A\n    OBJ_EVENT_GFX_P,\n#endif\n#ifdef B\n    OBJ_EVENT_GFX_Q,\n#endif\n";
    let jump = "#ifdef A\n    OBJ_EVENT_GFX_P = 9,\n#endif\n";
    let either =
        "#ifdef C\n#define OBJ_EVENT_GFX_BIG 2\n#else\n#define OBJ_EVENT_GFX_BIG 7\n#endif\n";
    for (more, after) in [
        (one, "#define OBJ_EVENT_GFX_BIG 2\n"),
        (one, "#define OBJ_EVENT_GFX_BIG 3\n"),
        (two, "#define OBJ_EVENT_GFX_BIG (2 + 1)\n"),
        (jump, "#define OBJ_EVENT_GFX_BIG 2\n"),
        (jump, "#define OBJ_EVENT_GFX_BIG 10\n"),
        ("", either),
    ] {
        assert_eq!(
            codes(listed(more, after)),
            ["NO_SPRITE_NUMBERS_LEFT"],
            "{more}{after}"
        );
    }
    for (more, after) in [
        (one, "#define OBJ_EVENT_GFX_BIG 4\n"),
        (two, "#define OBJ_EVENT_GFX_BIG 5\n"),
        (jump, "#define OBJ_EVENT_GFX_BIG 5\n"),
        (two, "#define OBJ_EVENT_GFX_BIG (NUM_OBJ_EVENT_GFX + 1)\n"),
        ("    OBJ_EVENT_GFX_R = 4,\n    OBJ_EVENT_GFX_S,\n", ""),
    ] {
        assert_eq!(
            notes(listed(more, after)),
            ["SHARED_PALETTE_SLOT"],
            "{more}{after}"
        );
    }
    let unknown = listed("", "#define OBJ_EVENT_GFX_BIG sizeof(int)\n");
    assert_eq!(
        notes(unknown),
        ["SHARED_PALETTE_SLOT", "SPRITE_NUMBER_UNKNOWN"]
    );
}

#[test]
fn a_new_picture_after_many_others_does_not_take_long() {
    let mut folder = with_pictures(emerald());
    let many: String = (0..10_000)
        .map(|n| format!("    OBJ_EVENT_GFX_Z{n},\n"))
        .collect();
    let list = format!("enum {{\n    OBJ_EVENT_GFX_MOTH_KEEPER,\n    OBJ_EVENT_GFX_LAMP_GIRL,\n{many}    NUM_OBJ_EVENT_GFX,\n}};\n");
    folder.edit(LOOKS, PLAIN, &list);
    let started = std::time::Instant::now();
    let staged = stage(&folder, "OBJ_EVENT_GFX_FEN_WARDEN", &picture(144, 32));
    assert_eq!(notes(staged), ["SHARED_PALETTE_SLOT"]);
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(4), "{took:?}");
}
