//! Telling the layouts apart, reading maps, and changing their settings.

use super::*;

fn matched(folder: &Folder) -> Option<String> {
    match DecompGen3Adapter.detect(folder) {
        ProfileMatch::Matched { profile_id, .. } => Some(profile_id),
        ProfileMatch::DowngradedToLayer1 { reason } => {
            assert!(!reason.is_empty());
            None
        }
    }
}

fn can(folder: &Folder, kind: CapabilityKind) -> bool {
    let all = DecompGen3Adapter.capabilities(folder);
    all.iter().any(|c| c.kind == kind && c.available)
}

#[test]
fn each_layout_is_told_apart_by_its_files_and_a_mix_matches_none() {
    assert_eq!(matched(&emerald()).as_deref(), Some("pokeemerald"));
    assert_eq!(
        matched(&expansion()).as_deref(),
        Some("pokeemerald-expansion")
    );
    assert_eq!(matched(&fire_red()).as_deref(), Some("pokefirered"));
    let mut both = expansion();
    both.put("src/fame_checker.c", "");
    both.put("src/help_system.c", "");
    assert_eq!(matched(&both).as_deref(), Some("pokeemerald-expansion"));

    let mut mixed = emerald();
    mixed.put("src/fame_checker.c", "");
    mixed.put("src/help_system.c", "");
    assert_eq!(matched(&mixed), None);
    let mut half = expansion();
    half.files.remove("include/config/battle.h");
    assert_eq!(matched(&half), None);
    let mut maps_only = emerald();
    maps_only.files.retain(|path, _| path.starts_with("data/"));
    assert_eq!(matched(&maps_only), None);
}

#[test]
fn a_folder_missing_a_file_edits_are_checked_against_is_read_only() {
    let mut folder = emerald();
    folder.files.remove("include/constants/flags.h");
    assert_eq!(matched(&folder).as_deref(), Some("pokeemerald"));
    assert!(can(&folder, CapabilityKind::EntityRead));
    assert!(!can(&folder, CapabilityKind::EntityEdit));
    assert_eq!(
        read(&folder, "maps", "MAP_HOLLOW_FEN")["music"],
        text("MUS_FEN")
    );
    let edit = update("maps", "MAP_HOLLOW_FEN", [("music", text("MUS_TOWER"))]);
    assert_eq!(codes(folder.stage(&edit)), ["WORKSPACE_READ_ONLY"]);
}

#[test]
fn maps_are_listed_and_read_in_every_layout() {
    for folder in [emerald(), expansion(), fire_red()] {
        assert_eq!(ids(&folder, "maps"), ["MAP_HOLLOW_FEN", "MAP_TIDAL_TOWER"]);
        let music = &read(&folder, "maps", "MAP_HOLLOW_FEN")["music"];
        assert_eq!(music, &text("MUS_FEN"));
        every_field_is_in_its_schema(&folder, &["maps"]);
    }
}

#[test]
fn a_map_name_from_the_folder_cannot_leave_it() {
    let mut folder = emerald();
    folder.edit(
        "data/maps/map_groups.json",
        "\"TidalTower\"",
        "\"../../../secrets\"",
    );
    let listed = DecompGen3Adapter.list_entities(&folder, "maps");
    assert_eq!(codes(listed), ["UNSUPPORTED_SOURCE_LAYOUT"]);
    assert!(folder
        .reads
        .borrow()
        .iter()
        .all(|path| !path.contains("..")));
}

#[test]
fn a_map_setting_is_checked_and_changed_in_place() {
    let mut folder = emerald();
    let before = folder.text(HOLLOW).to_string();
    let edit = update(
        "maps",
        "MAP_HOLLOW_FEN",
        [
            ("music", text("MUS_TOWER")),
            ("requires_flash", FieldValue::Bool(true)),
        ],
    );
    folder.stage(&edit).expect("stage");
    let want = before
        .replace("MUS_FEN", "MUS_TOWER")
        .replace("\"requires_flash\": false", "\"requires_flash\": true");
    assert_eq!(folder.text(HOLLOW), want);
    let sound = update("maps", "MAP_HOLLOW_FEN", [("music", text("SE_CHIRP"))]);
    assert_eq!(codes(folder.stage(&sound)), ["UNKNOWN_DECOMP_SYMBOL"]);
}

#[test]
fn a_map_id_that_is_not_a_name_is_refused() {
    let mut folder = emerald();
    folder.edit(
        TOWER,
        "\"MAP_TIDAL_TOWER\"",
        "\"MAP_X\\n\\tcallnative Anything\"",
    );
    let all = DecompGen3Adapter.list_entities(&folder, "maps");
    assert_eq!(codes(all), ["UNSUPPORTED_SOURCE_LAYOUT"]);
}

#[test]
fn a_name_left_out_of_the_build_is_not_known_and_one_that_may_be_is_warned_about() {
    let play = |song: &str| update("maps", "MAP_HOLLOW_FEN", [("music", text(song))]);
    let mut folder = emerald();
    let more = "#if 0\n#define MUS_GONE 0x22\n#if NEVER\n#define MUS_DEEP 0x23\n#endif\n#else\n#define MUS_HERE 0x24\n#endif\n// #define MUS_NOTE 0x25\n#ifdef EXTRA\n#define MUS_MAYBE 0x26\n#endif\n#if 1\n#define MUS_SURE 0x27\n#else\n#define MUS_NEVER 0x28\n#endif\n";
    let songs = folder.text("include/constants/songs.h").to_string() + more;
    folder.put("include/constants/songs.h", songs);
    for gone in ["MUS_GONE", "MUS_DEEP", "MUS_NOTE", "MUS_NEVER"] {
        assert_eq!(
            codes(folder.stage(&play(gone))),
            ["UNKNOWN_DECOMP_SYMBOL"],
            "{gone}"
        );
    }
    for (song, warned) in [
        ("MUS_HERE", false),
        ("MUS_SURE", false),
        ("MUS_MAYBE", true),
        ("MUS_TOWER", false),
    ] {
        let staged = folder.stage(&play(song)).expect(song);
        let found = staged
            .diagnostics
            .iter()
            .any(|d| d.code == "NAME_DEPENDS_ON_BUILD");
        assert_eq!(found, warned, "{song}");
    }
}

#[test]
fn a_name_every_build_has_is_not_warned_about() {
    let play = |song: &str| update("maps", "MAP_HOLLOW_FEN", [("music", text(song))]);
    let more = "#ifdef BIG\n#define MUS_BOTH 1\n#define MUS_ONE 2\n#else\n#define MUS_BOTH 3\n#endif\n\
#ifndef MUS_OWN\n#define MUS_OWN 4\n#endif\n#if !defined(MUS_OTHER)\n#define MUS_OTHER 5\n#define MUS_BESIDE 6\n#endif\n\
#if A\n#define MUS_ALL 7\n#elif B\n#if C\n#define MUS_ALL 8\n#else\n#define MUS_ALL 9\n#endif\n#else\n#define MUS_ALL 10\n#endif\n\
#if A\n#define MUS_GAP 1\n#elif B\n#define MUS_GAP 2\n#endif\n#ifndef MUS_NOT\n#define MUS_LONE 3\n#endif\n";
    for guarded in [false, true] {
        let mut folder = emerald();
        let path = "include/constants/songs.h";
        let all = folder.text(path).to_string() + more;
        let guard = format!("#ifndef GUARD_SONGS\n#define GUARD_SONGS\n{all}#endif\n");
        folder.put(path, if guarded { guard } else { all });
        for (song, warned) in [
            ("MUS_BOTH", false),
            ("MUS_ONE", true),
            ("MUS_OWN", false),
            ("MUS_OTHER", false),
            ("MUS_BESIDE", true),
            ("MUS_ALL", false),
            ("MUS_GAP", true),
            ("MUS_LONE", true),
        ] {
            let found = notes(folder.stage(&play(song)));
            assert_eq!(found == ["NAME_DEPENDS_ON_BUILD"], warned, "{song}");
        }
    }
}

#[test]
fn one_file_of_another_project_is_enough_to_match_none() {
    for stray in ["src/battle_pyramid.c", "src/contest.c"] {
        let mut folder = fire_red();
        folder.put(stray, "");
        assert_eq!(matched(&folder), None, "{stray}");
    }
    for stray in ["src/fame_checker.c", "src/help_system.c"] {
        let mut folder = emerald();
        folder.put(stray, "");
        assert_eq!(matched(&folder), None, "{stray}");
    }
}

#[test]
fn a_map_setting_that_is_not_there_cannot_be_changed() {
    let mut folder = emerald();
    let before = folder.text(HOLLOW).to_string();
    for (name, value) in [
        ("tide", text("HIGH")),
        ("folder", text("TidalTower")),
        // Real settings that this map's file doesn't have.
        ("map_type", text("MAP_TYPE_MARSH")),
        ("allow_running", FieldValue::Bool(true)),
    ] {
        let edit = update("maps", "MAP_HOLLOW_FEN", [(name, value)]);
        let problems = folder.stage(&edit).expect_err(name);
        let last = problems.last().expect("problem");
        assert_eq!(last.code, "UNKNOWN_FIELD", "{name}");
        assert_eq!(
            last.field_path.as_deref(),
            Some(&*format!("/fields/{name}"))
        );
    }
    assert_eq!(folder.text(HOLLOW), before);
}

#[test]
fn a_name_one_header_always_defines_is_sure_whatever_another_says() {
    let play = update("maps", "MAP_HOLLOW_FEN", [("music", text("MUS_REEDS"))]);
    let sure = "#define MUS_REEDS 8\n";
    let maybe = "#ifdef EXTRA\n#define MUS_REEDS 8\n#endif\n";
    for (first, last, warned) in [
        (sure, maybe, false),
        (maybe, sure, false),
        (maybe, maybe, true),
    ] {
        let mut folder = emerald();
        folder.put("include/constants/a_songs.h", first);
        folder.put("include/constants/z_songs.h", last);
        let found = notes(folder.stage(&play));
        assert_eq!(!found.is_empty(), warned, "{first} then {last}");
    }
}
