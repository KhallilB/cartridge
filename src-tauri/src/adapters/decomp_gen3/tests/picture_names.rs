//! What a new picture may be called and numbered, going by every file that could say.

use super::sprites::{picture, with_pictures};
use super::*;

const NEW: &str = "OBJ_EVENT_GFX_FEN_WARDEN";
const MOVEMENT: &str = "src/event_object_movement.c";
const RULES: &str = "spritesheet_rules.mk";

fn stage(folder: &Folder) -> WorkspaceResult<StagedFiles> {
    let spec = picture(144, 32);
    DecompGen3Adapter.stage_asset(folder, "overworld_sprites", Some(&NEW.into()), &spec)
}

fn with(path: &str, text: &str) -> Folder {
    let mut folder = with_pictures(emerald());
    folder.put(path, text);
    folder
}

#[test]
fn a_name_any_c_file_has_is_taken() {
    for name in [
        NEW,
        "OBJ_EVENT_PAL_TAG_FEN_WARDEN",
        "gObjectEventPic_FenWarden",
        "gObjectEventPal_FenWarden",
        "sPicTable_FenWarden",
        "gObjectEventGraphicsInfo_FenWarden",
    ] {
        for path in ["src/fen.c", "include/fen.h", "include/constants/fen/a.h"] {
            let found = stage(&with(path, &format!("extern const int {name};\n")));
            assert_eq!(codes(found), ["SPRITE_NAME_TAKEN"], "{name} {path}");
            stage(&with(path, &format!("// {name}\n"))).expect(name);
        }
    }
}

#[test]
fn numbers_other_files_give_count_too() {
    let palette = |folder: &Folder| {
        let mut after = folder.clone();
        after.apply(&stage(folder).expect("stage"));
        let text = after.text(MOVEMENT).to_string();
        let line = text.lines().find(|l| l.contains("TAG_FEN_WARDEN 0x"));
        line.expect("line").to_string()
    };
    for path in ["src/fen.c", "include/fen.h", "include/constants/fen/a.h"] {
        let one = "#define OBJ_EVENT_PAL_TAG_FEN 0x1105\n";
        assert!(palette(&with(path, one)).ends_with("0x1106"), "{path}");
        let unknown = "#define OBJ_EVENT_PAL_TAG_FEN (1 << 3)\n";
        let hidden = "#define OBJ_EVENT_PAL_TAG_FEN 0x1105\n/* open\n";
        for text in [unknown, hidden] {
            let found = codes(stage(&with(path, text)));
            assert_eq!(found, ["UNSUPPORTED_SOURCE_LAYOUT"], "{path} {text}");
        }
        let same = codes(stage(&with(path, "#define OBJ_EVENT_GFX_BIG 2\n")));
        assert_eq!(same, ["NO_SPRITE_NUMBERS_LEFT"], "{path}");
    }
}

#[test]
fn the_tile_rule_is_found_in_any_makefile_the_build_includes() {
    let rule = with_pictures(emerald()).text(RULES).to_string();
    let include = "include more.mk # more\n";
    for (main, path) in [(include, "more.mk"), ("all:\n", "Makefile")] {
        let mut folder = with(RULES, "");
        folder.put("Makefile", main);
        let text = if path == "Makefile" { main } else { "" };
        folder.put(path, format!("{text}{rule}"));
        let staged = stage(&folder).expect(path);
        folder.apply(&staged);
        let text = folder.text(path);
        assert!(text.contains("/fen_warden.4bpp:"), "{path} {text}");
    }
    let mut gone = with(RULES, "");
    gone.put("Makefile", include);
    assert_eq!(codes(stage(&gone)), ["UNSUPPORTED_SOURCE_LAYOUT"]);
    for skipped in ["-include more.mk\n", "include $(DEPENDS)\n"] {
        gone.put("Makefile", skipped);
        stage(&gone).expect(skipped);
    }
}
