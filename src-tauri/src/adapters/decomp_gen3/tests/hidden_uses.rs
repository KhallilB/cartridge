//! Uses a search could miss: behind another name, or in a file that can't be read to its end.

use super::*;

const SCRIPTS: &str = "data/maps/HollowFen/scripts.inc";
const PORY: &str = "data/maps/TidalTower/scripts.pory";

/// Hollow Fen with a named last person, a second door and this script.
fn fen(script: &str) -> Folder {
    let mut folder = emerald();
    let look = "\"graphics_id\": \"OBJ_EVENT_GFX_LAMP_GIRL\"";
    let named = format!("\"local_id\": \"LOCALID_LAMP\",\n      {look}");
    folder.edit(HOLLOW, look, &named);
    let door = "{\n      \"x\": 2,\n      \"y\": 2,\n      \"elevation\": 0,\n      \"dest_map\": \"MAP_TIDAL_TOWER\",\n      \"dest_warp_id\": \"0\"\n    }";
    let doors = "\"warp_events\": [\n";
    folder.edit(HOLLOW, doors, &format!("{doors}    {door},\n"));
    folder.edit(SCRIPTS, "\tlock\n", script);
    folder
}

fn last_person() -> AuthoringMutation {
    delete("map_events", "MAP_HOLLOW_FEN:1")
}

fn last_door() -> AuthoringMutation {
    delete("map_warps", "MAP_HOLLOW_FEN:1")
}

#[test]
fn someone_named_through_another_name_is_still_in_use() {
    fen("\tlock\n").stage(&last_person()).expect("not used");
    for script in [
        "\tapplymovement LOCALID_LAMP, Walk\n",
        "#define WHO LOCALID_LAMP\n\tapplymovement WHO, Walk\n",
        "  # define WHO LOCALID_LAMP // the girl\n\tapplymovement WHO, Walk\n",
        "#define GO applymovement LOCALID_LAMP, Walk\n\tGO\n",
        ".set WHO, LOCALID_LAMP\n\tapplymovement WHO, Walk\n",
    ] {
        let refused = codes(fen(script).stage(&last_person()));
        assert_eq!(refused, ["PERSON_IN_USE"], "{script}");
    }
    let comment = "# LOCALID_LAMP isn't used\n";
    fen(comment).stage(&last_person()).expect("only a comment");
}

#[test]
fn someone_numbered_through_another_name_is_pointed_out() {
    for script in [
        "\tapplymovement 2, Walk\n",
        "#define WHO 2\n\tapplymovement WHO, Walk\n",
        "#define WHO 2\n#define THEM WHO\n\tapplymovement THEM, Walk\n",
        "#define GO applymovement 2, Walk\n\tGO\n",
        "#define GO(how) applymovement 2, how\n\tGO(Walk)\n",
    ] {
        let noted = notes(fen(script).stage(&last_person()));
        assert_eq!(noted, ["PERSON_USED_BY_NUMBER"], "{script}");
    }
    let other = "#define WHO 1\n\tapplymovement WHO, Walk\n";
    assert_eq!(notes(fen(other).stage(&last_person())), [""; 0]);
}

#[test]
fn a_door_reached_through_another_name_for_its_map_is_still_in_use() {
    fen("\tlock\n").stage(&last_door()).expect("not used");
    for script in [
        "\twarp MAP_HOLLOW_FEN, 1\n",
        "#define HOME MAP_HOLLOW_FEN\n\twarp HOME, 1\n",
        "#define HOME MAP_HOLLOW_FEN\n#define DOOR 1\n\twarp HOME, DOOR\n",
        ".set HOME, MAP_HOLLOW_FEN\n\twarp HOME, 1\n",
        "\t.macro go map\n\twarp \\map, 1\n\t.endm\n\tgo MAP_HOLLOW_FEN\n",
        ".set HOME, MAP_TIDAL_TOWER\n.set HOME, MAP_HOLLOW_FEN\n\twarp HOME, 1\n",
    ] {
        let refused = codes(fen(script).stage(&last_door()));
        assert_eq!(refused, ["DOOR_STILL_USED"], "{script}");
    }
    for script in [
        "#define AWAY MAP_TIDAL_TOWER\n\twarp AWAY, 1\n",
        "#define HOME MAP_HOLLOW_FEN\n\twarp HOME, 0\n",
    ] {
        fen(script).stage(&last_door()).expect(script);
    }
}

#[test]
fn a_script_file_that_never_closes_something_hides_nothing() {
    let unclosed =
        "\tlock\n/* oops\n\tapplymovement LOCALID_LAMP, Walk\n\twarp MAP_HOLLOW_FEN, 1\n";
    for change in [last_person(), last_door()] {
        let problems = fen(unclosed).stage(&change).expect_err("unreadable");
        assert_eq!(problems[0].code, "UNSUPPORTED_SOURCE_LAYOUT");
        assert_eq!(problems[0].constraints["file"], SCRIPTS);
        assert_eq!(problems[0].constraints["line"], "6");
    }
    for (text, line) in [
        ("script A {\n  if (x) {\n    end\n}\n", "1"),
        ("script A {\n  end\n}\nraw `\nB::\n\tend\n", "4"),
        ("script A {\n  end\n}\n/* oops\n", "4"),
    ] {
        let mut folder = fen("\tlock\n");
        folder.put(PORY, text);
        let problems = folder.stage(&last_person()).expect_err("unreadable");
        assert_eq!(problems[0].constraints["file"], PORY, "{text}");
        assert_eq!(problems[0].constraints["line"], line, "{text}");
    }
}

#[test]
fn a_name_in_a_header_that_cannot_be_read_is_taken() {
    let name = |id: &str| {
        let change = [("local_id", text(id))];
        update("map_events", "MAP_HOLLOW_FEN:1", change)
    };
    let mut folder = fen("\tlock\n");
    let odd = "#define LOCALID_GUARD 9\n#if 0\ndon't\n#endif\n";
    folder.put("include/constants/odd.h", odd);
    let refused = codes(folder.stage(&name("LOCALID_GUARD")));
    assert_eq!(refused, ["INVALID_LOCAL_ID"]);
    folder
        .stage(&name("LOCALID_GUARD_2"))
        .expect("another name");
}
