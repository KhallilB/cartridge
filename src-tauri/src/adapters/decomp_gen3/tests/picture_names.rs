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
        let unknown = "#define OBJ_EVENT_PAL_TAG_FEN sizeof(int)\n";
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
    gone.put("Makefile", "-include more.mk\n");
    let said = ["SHARED_PALETTE_SLOT", "BUILD_RULES_NOT_CHECKED"];
    assert_eq!(notes(stage(&gone)), said);
}

#[test]
fn a_makefile_include_that_cannot_be_followed_is_pointed_out() {
    for include in [
        "include $(DEPENDS)",
        "-include $(DEPENDS)",
        "sinclude $(DEPENDS)",
        "include reeds/*.mk",
        "-include reeds/?.mk",
        "include reeds/[ab].mk",
        "include $(addprefix reeds/, a.mk b.mk) more.mk",
        "include ${DEPENDS}",
        "include more.mk \\\n  $(DEPENDS)",
    ] {
        for path in ["Makefile", "other.mk"] {
            let mut folder = with("more.mk", "more:\n");
            folder.put("Makefile", "include other.mk\n");
            folder.put("other.mk", "");
            folder.put(path, format!("all:\n\ttrue\n{include}\n"));
            let staged = stage(&folder).expect(include);
            let mut said = staged.diagnostics.iter();
            let said = said.find(|d| d.code == "BUILD_RULES_NOT_CHECKED");
            let said = said.unwrap_or_else(|| panic!("nothing said about {path} {include}"));
            assert_eq!(said.severity, DiagnosticSeverity::Warning);
            let place = (&*said.constraints["file"], &*said.constraints["line"]);
            assert_eq!(place, (path, "3"), "{include}");
            let named = format!("Line 3 of {path} ");
            assert!(said.message.starts_with(&named), "{}", said.message);
            // Nothing else asks how a picture is built.
            let look = [("graphics_id", text("OBJ_EVENT_GFX_LAMP_GIRL"))];
            let change = update("map_events", "MAP_HOLLOW_FEN:0", look);
            assert_eq!(notes(folder.stage(&change)), [""; 0]);
        }
    }
    for followed in [
        "# include $(DEPENDS)",
        "include more.mk # $(DEPENDS)",
        "X := $(Y)",
    ] {
        let mut folder = with("more.mk", "more:\n");
        folder.put("Makefile", format!("{followed}\n"));
        assert_eq!(notes(stage(&folder)), ["SHARED_PALETTE_SLOT"], "{followed}");
    }
}
