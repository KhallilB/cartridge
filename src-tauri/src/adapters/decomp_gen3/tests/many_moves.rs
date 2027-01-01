//! Lists in a move's files that are thousands of lines long are each gone through once.

use super::moves::*;
use super::*;

const MANY: usize = 5_000;

fn lines(one: &dyn Fn(usize) -> String) -> String {
    (0..MANY).map(one).collect()
}

/// How long it takes, whatever it says.
fn took(what: &str, run: &mut dyn FnMut()) {
    let started = std::time::Instant::now();
    run();
    let took = started.elapsed();
    assert!(
        took < std::time::Duration::from_secs(10),
        "{what}: {took:?}"
    );
}

#[test]
fn many_labels_on_one_animation_are_looked_for_together() {
    let mut folder = expansion_with_moves();
    let label = "gBattleAnimMove_FenSlap::\n";
    let above = lines(&|n| format!("gBattleAnimMove_Too{n}::\n"));
    folder.edit(ANIMS, label, &format!("{above}{label}"));
    let glow = ".battleAnimScript = gBattleAnimMove_MistGlow";
    folder.edit(INFO, glow, ".battleAnimScript = gBattleAnimMove_Too7");
    // Looking for one label at a time would go through all of these for each.
    let text = folder.text(INFO).to_string();
    let entry = |n: usize| format!("    [MOVE_T{n}] = {{ .power = {n} }},\n");
    let more: String = (0..MANY / 2).map(entry).collect();
    let end = text.rfind("};").expect("end");
    folder.put(INFO, format!("{}{more}{}", &text[..end], &text[end..]));
    took("labels", &mut || {
        let staged = animate(&mut folder.clone(), "gBattleAnimMove_FenSlap", &dart());
        assert_eq!(notes(staged), ["SHARED_ANIMATION"]);
    });
    let odd = lines(&|n| format!("extern const u8 gBattleAnimMove_Odd{n}[2];\n"));
    folder = expansion_with_moves();
    folder.put(EXTERNS, odd);
    took("declarations", &mut || {
        let staged = animate(&mut folder.clone(), "gBattleAnimMove_FenDart", &dart());
        assert_eq!(codes(staged), ["UNSUPPORTED_SOURCE_LAYOUT"]);
    });
}

#[test]
fn many_descriptions_and_switches_are_gone_through_once() {
    let mut folder = emerald_with_moves();
    let texts = lines(&|n| format!("static const u8 sText{n}[] = OTHER(\"\");\n"));
    let list = lines(&|n| format!("    [MOVE_T{n}] = sText{n},\n"));
    let start = "const u8 *const gMoveDescriptionPointers[] = {\n";
    folder.put(TEXTS, format!("{texts}{start}{list}}};\n"));
    let link = FieldValue::EntityRef("Move_FEN_SLAP".into());
    let add = new_move("MOVE_FEN_DART", &[("animation", link)]);
    took("descriptions", &mut || {
        let staged = folder.clone().stage(&add);
        assert_eq!(codes(staged), ["UNSUPPORTED_SOURCE_LAYOUT"]);
    });
    took("reading", &mut || {
        let all = DecompGen3Adapter.read_entities(&folder, "moves");
        assert_eq!(all.expect("moves").len(), 3);
    });
    let mut folder = expansion_with_moves();
    let on = lines(&|n| format!("        .on{n} = TRUE,\n"));
    folder.edit(INFO, "        .touches = TRUE,\n", &on);
    took("switches", &mut || {
        let change = update("moves", "MOVE_FEN_SLAP", [("flags", flags(&["on7"]))]);
        folder.clone().stage(&change).expect("stage");
    });
}
