//! One row for each way a new picture's name can be taken, and each way the old one can be built.

use super::every_use::Added;
use super::sprites::{picture, with_pictures};
use super::*;

const NEW: &str = "OBJ_EVENT_GFX_FEN_WARDEN";
const RULES: &str = "spritesheet_rules.mk";
const OWN: &str = "$(OBJEVENTGFXDIR)/people/moth_keeper.4bpp: %.4bpp: %.png\n\t$(GFX) $< $@ -mwidth 2 -mheight 4\n";
const CUT: &str = "\t$(GFX) $< $@ -mwidth 2 -mheight 4\n";
const SHARED: &str = "SHARED_PALETTE_SLOT";
const RULE: &str = "BUILD_RULES_NOT_CHECKED";
const EXTRA: &str = "data/extra.s";

/// Runs every row before failing, so one run shows each form that is missed.
fn check(own: &str, rows: &[(&str, Added<'_>, &[&str])]) {
    let wrong = rows.iter().filter_map(|(what, added, want)| {
        let mut folder = with_pictures(emerald());
        folder.edit(RULES, OWN, own);
        for (path, text) in *added {
            let old = folder.files.get(*path).cloned().unwrap_or_default();
            folder.put(path, String::from_utf8(old).expect("text") + text);
        }
        let spec = picture(144, 32);
        let id = NEW.into();
        let got = DecompGen3Adapter.stage_asset(&folder, "overworld_sprites", Some(&id), &spec);
        let got = match got {
            Ok(staged) => notes(Ok(staged)),
            Err(problems) => codes::<()>(Err(problems)),
        };
        (got != *want).then(|| format!("{what}: {got:?}, not {want:?}"))
    });
    let wrong: Vec<_> = wrong.collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
#[rustfmt::skip]
fn every_way_the_old_picture_can_be_built_counts() {
    let (fine, unsure): (&[&str], &[&str]) = (&[SHARED], &[SHARED, RULE]);
    let list = format!("TALL := moth_keeper\n$(TALL:%=$(PICS)/%.4bpp): %.4bpp: %.png\n{CUT}");
    let folder = format!("$(PEOPLE)/moth_keeper.4bpp: %.4bpp: %.png\n{CUT}");
    let whole = format!("$(OBJEVENTGFXDIR)/people/%.4bpp: %.png\n{CUT}");
    check(OWN, &[("a rule of its own", &[], fine)]);
    check("", &[
        ("no rule", &[], unsure),
        ("a variable folder", &[(RULES, &folder)], unsure),
        ("a list in a variable", &[(RULES, &list)], unsure),
        ("a call", &[(RULES, "$(eval $(call TALL,people/moth_keeper))\n")], unsure),
        ("one rule for the folder", &[(RULES, &whole)], fine),
    ]);
}

#[test]
#[rustfmt::skip]
fn every_way_a_new_pictures_name_can_be_taken_counts() {
    let taken: &[&str] = &["SPRITE_NAME_TAKEN"];
    let (fine, unsure): (&[&str], &[&str]) = (&[SHARED], &[SHARED, RULE]);
    let left = format!("$(OBJEVENTGFXDIR)/people/fen_warden.4bpp: %.4bpp: %.png\n{CUT}");
    let folder = format!("$(PEOPLE)/fen_warden.4bpp: %.4bpp: %.png\n{CUT}");
    let label = "gObjectEventPic_FenWarden::\n\t.space 4\n";
    check(OWN, &[
        ("a leftover rule", &[(RULES, &left)], taken),
        ("a leftover rule in the makefile", &[("Makefile", &left)], taken),
        ("a leftover rule in a variable folder", &[(RULES, &folder)], unsure),
        ("a list", &[(RULES, "TALL := bog_child \\\n  fen_warden\n")], unsure),
        ("a call", &[(RULES, "$(eval $(call TALL,fen_warden))\n")], unsure),
        ("a comment", &[(RULES, "# fen_warden is gone\n")], fine),
        ("another folder's rule", &[(RULES, "graphics/items/fen_warden.4bpp: a.png\n\ttrue\n")], fine),
        ("in a built file", &[(EXTRA, label)], taken),
        ("in a file a built file includes", &[(EXTRA, "\t.include \"data/more/a.inc\"\n"), ("data/more/a.inc", label)], taken),
        ("in asm", &[("asm/extra.s", label)], taken),
        ("joined in C", &[("src/fen.c", "#define PIC(x) const u32 gObjectEventPic_##x[1]\nPIC(FenWarden);\n")], &[SHARED, "NAME_MAY_BE_JOINED"]),
        ("another name joined in C", &[("src/fen.c", "#define PIC(x) const u32 gObjectEventPic_##x[1]\nPIC(BogChild);\n")], fine),
        ("numbered in assembly", &[("asm/extra.s", "\t.set OBJ_EVENT_PAL_TAG_FEN_WARDEN, 1\n")], taken),
    ]);
}
