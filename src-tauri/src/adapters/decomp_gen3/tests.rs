//! Shared made-up folders. Every name, number and line of text here is invented.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::DecompGen3Adapter;
use crate::sdk::*;

mod event_macros;
mod event_rules;
mod every_move_use;
mod every_picture_name;
mod every_script_use;
mod every_use;
mod folder;
mod hidden_moves;
mod hidden_uses;
mod in_use;
mod included_scripts;
mod included_uses;
mod kept_values;
mod list_values;
mod many_moves;
mod more_moves;
mod move_reasons;
mod move_rules;
pub(crate) mod moves;
mod moves_elsewhere;
mod old_scripts;
mod own_macros;
mod people;
mod picture_names;
mod picture_rules;
mod script_edges;
mod script_order;
mod script_rules;
pub(crate) mod scripts;
pub(crate) mod sprites;
mod trainer_lines;
mod trainers;
mod work;
mod written_names;

/// A folder held in memory, which also notes what was read.
#[derive(Default, Clone)]
pub(crate) struct Folder {
    pub(crate) files: BTreeMap<String, Vec<u8>>,
    pub(crate) reads: RefCell<BTreeSet<String>>,
}

impl WorkspaceFiles for Folder {
    fn read(&self, path: &str) -> WorkspaceResult<Option<Arc<[u8]>>> {
        self.reads.borrow_mut().insert(path.into());
        Ok(self.files.get(path).map(|b| Arc::from(b.as_slice())))
    }

    fn list(&self, dir: &str) -> WorkspaceResult<Vec<String>> {
        assert!(!self.exists(dir), "{dir} is a file, not a folder");
        let prefix = format!("{dir}/");
        let inside = self.files.keys().filter_map(|k| k.strip_prefix(&prefix));
        let names: BTreeSet<_> = inside.filter_map(|k| k.split('/').next()).collect();
        Ok(names.into_iter().map(String::from).collect())
    }

    fn exists(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }
}

impl Folder {
    pub(crate) fn put(&mut self, path: &str, text: impl Into<String>) {
        self.files.insert(path.into(), text.into().into_bytes());
    }

    pub(crate) fn text(&self, path: &str) -> &str {
        std::str::from_utf8(&self.files[path]).expect("utf-8 file")
    }

    pub(crate) fn edit(&mut self, path: &str, from: &str, to: &str) {
        let text = self.text(path).to_string();
        assert!(text.contains(from), "{path} has no {from:?}");
        self.put(path, text.replacen(from, to, 1));
    }

    /// Stages one change and applies it here.
    pub(crate) fn stage(&mut self, mutation: &AuthoringMutation) -> WorkspaceResult<StagedFiles> {
        let staged = DecompGen3Adapter.stage_file_patches(self, mutation)?;
        self.apply(&staged);
        Ok(staged)
    }

    pub(crate) fn apply(&mut self, staged: &StagedFiles) {
        for patch in &staged.patches {
            assert_eq!(patch.expected_sha256, None);
            self.files
                .insert(patch.rel_path.clone(), patch.content.clone());
        }
    }
}

pub(crate) const HOLLOW: &str = "data/maps/HollowFen/map.json";
pub(crate) const TOWER: &str = "data/maps/TidalTower/map.json";

pub(crate) fn hollow_json() -> &'static str {
    r#"{
  "id": "MAP_HOLLOW_FEN",
  "name": "HollowFen",
  "layout": "LAYOUT_HOLLOW_FEN",
  "music": "MUS_FEN",
  "region_map_section": "MAPSEC_FEN",
  "requires_flash": false,
  "weather": "WEATHER_NONE",
  "x_made_up_key": [1,   2, {"kept":  "as is"}],
  "connections": null,
  "object_events": [
    {
      "graphics_id": "OBJ_EVENT_GFX_MOTH_KEEPER",
      "x": 3,
      "y": 4,
      "elevation": 3,
      "movement_type": "MOVEMENT_TYPE_FACE_DOWN",
      "movement_range_x": 0,
      "movement_range_y": 0,
      "trainer_type": "TRAINER_TYPE_NONE",
      "trainer_sight_or_berry_tree_id": "0",
      "script": "HollowFen_EventScript_Keeper",
      "flag": "0"
    },
    {
      "graphics_id": "OBJ_EVENT_GFX_LAMP_GIRL",
      "x": 7,
      "y": 2,
      "elevation": 3,
      "movement_type": "MOVEMENT_TYPE_WANDER_AROUND",
      "movement_range_x": 1,
      "movement_range_y": 1,
      "trainer_type": "TRAINER_TYPE_NONE",
      "trainer_sight_or_berry_tree_id": "0",
      "script": "0x0",
      "flag": "FLAG_HIDE_LAMP_GIRL"
    }
  ],
  "warp_events": [
    {
      "x": 1,
      "y": 1,
      "elevation": 0,
      "dest_map": "MAP_TIDAL_TOWER",
      "dest_warp_id": "1"
    }
  ],
  "coord_events": [
    {
      "type": "trigger",
      "x": 5,
      "y": 5,
      "elevation": 3,
      "var": "VAR_FEN_STATE",
      "var_value": "0",
      "script": "HollowFen_EventScript_Keeper"
    }
  ],
  "bg_events": []
}
"#
}

fn tower_json() -> &'static str {
    r#"{
  "id": "MAP_TIDAL_TOWER",
  "name": "TidalTower",
  "layout": "LAYOUT_TIDAL_TOWER",
  "music": "MUS_FEN",
  "weather": "WEATHER_NONE",
  "object_events": [],
  "warp_events": [
    {
      "x": 0,
      "y": 1,
      "elevation": 0,
      "dest_map": "MAP_HOLLOW_FEN",
      "dest_warp_id": "0"
    },
    {
      "x": 2,
      "y": 1,
      "elevation": 0,
      "dest_map": "MAP_HOLLOW_FEN",
      "dest_warp_id": "0"
    }
  ],
  "coord_events": [],
  "bg_events": []
}
"#
}

pub(crate) fn emerald() -> Folder {
    let mut folder = Folder::default();
    for (path, text) in [
        (
            "data/maps/map_groups.json",
            "{\n  \"group_order\": [\"gMapGroup_Marsh\"],\n  \"gMapGroup_Marsh\": [\"HollowFen\", \"TidalTower\"]\n}\n",
        ),
        (HOLLOW, hollow_json()),
        (TOWER, tower_json()),
        (
            "data/layouts/layouts.json",
            r#"{"layouts": [{}, {"id": "LAYOUT_HOLLOW_FEN", "width": 12, "height": 10},
                {"id": "LAYOUT_TIDAL_TOWER", "width": 6, "height": 6}]}"#,
        ),
        (
            "data/maps/HollowFen/scripts.inc",
            "HollowFen_MapScripts::\n\t.byte 0\n\nHollowFen_EventScript_Keeper::\n\tlock\n\tend\n",
        ),
        ("data/maps/TidalTower/scripts.inc", "TidalTower_MapScripts::\n\t.byte 0\n"),
        (
            "data/event_scripts.s",
            "\t.include \"asm/macros/event.inc\"\n\t.include \"data/maps/HollowFen/scripts.inc\"\n\t.include \"data/maps/TidalTower/scripts.inc\"\n",
        ),
        ("Makefile", "all:\n"),
        (MAP_TOOL, "auto name = person[\"local_id\"];\n"),
        ("asm/macros/event.inc", EVENT_MACROS),
        (
            "asm/macros/movement.inc",
            "\tcreate_movement_action walk_down, 1\n\tcreate_movement_action walk_left, 2\n\tcreate_movement_action step_end, 3\n",
        ),
        ("include/constants/species.h", "#define SPECIES_NONE 0\n#define SPECIES_MOTHLING 1\n"),
        ("src/battle_pyramid.c", ""),
        ("src/contest.c", ""),
        ("charmap.txt", CHARMAP),
        ("include/constants/event_objects.h", EVENT_OBJECTS),
        (
            "include/constants/flags.h",
            "#define FLAG_HIDE_LAMP_GIRL 0x20\n#define FLAG_FEN_DRAINED 0x21\n",
        ),
        ("include/constants/vars.h", "#define VAR_FEN_STATE 0x4050\n"),
        (
            "include/constants/songs.h",
            "#define MUS_FEN 350\n#define MUS_TOWER 351\n#define SE_CHIRP 5\n",
        ),
        (
            "include/constants/weather.h",
            "#define WEATHER_NONE 0\n#define WEATHER_MIST 1\n#define COORD_EVENT_WEATHER_MIST 1\n",
        ),
        (
            "include/constants/trainers.h",
            "#define TRAINER_NONE 0\n#define TRAINER_WREN 1\n#define TRAINER_CLASS_LAMPLIGHTER 1\n#define TRAINER_CLASS_DIVER 2\n#define TRAINER_PIC_LAMPLIGHTER 0\n#define TRAINER_ENCOUNTER_MUSIC_CALM 1\n#define F_TRAINER_FEMALE (1 << 7)\n",
        ),
        (
            "include/constants/battle_ai.h",
            "#define AI_SCRIPT_CHECK_BAD_MOVE (1 << 0)\n#define AI_SCRIPT_RISKY (1 << 4)\n",
        ),
        ("include/constants/items.h", "#define ITEM_NONE 0\n#define ITEM_LAMP_OIL 1\n"),
        ("src/data/trainers.h", TRAINERS),
        ("include/data.h", "#define NO_ITEM_DEFAULT_MOVES(party) { .NoItemDefaultMoves = party }\n"),
    ] {
        folder.put(path, text);
    }
    folder
}

pub(crate) fn expansion() -> Folder {
    let mut folder = emerald();
    folder.put(
        "include/constants/expansion.h",
        "#define EXPANSION_VERSION_MAJOR 1\n",
    );
    folder.put("include/config/battle.h", "");
    folder.files.remove("src/data/trainers.h");
    folder.edit(
        "include/constants/battle_ai.h",
        "AI_SCRIPT_CHECK_BAD_MOVE",
        "AI_FLAG_CHECK_BAD_MOVE",
    );
    folder.edit(
        "include/constants/battle_ai.h",
        "AI_SCRIPT_RISKY",
        "AI_FLAG_RISKY",
    );
    folder.put("src/data/trainers.party", TRAINER_PARTIES);
    folder
}

pub(crate) fn fire_red() -> Folder {
    let mut folder = emerald();
    folder.files.remove("src/battle_pyramid.c");
    folder.files.remove("src/contest.c");
    folder.put("src/fame_checker.c", "");
    folder.put("src/help_system.c", "");
    folder
}

const CHARMAP: &str = "@ made up\n' '         = 00\n'!'         = AB\n'?'         = AC\n'.'         = AD\n'\u{201c}' = B1\n'\u{201d}' = B2\n'\\'' = B4\n','         = B8\n'0' = A1\n'1' = A2\n'A' = BB\n'B' = BC\n'C' = BD\n'D' = BE\n'E' = BF\n'F' = C0\n'G' = C1\n'H' = C2\n'I' = C3\n'L' = C6\n'M' = C7\n'N' = C8\n'O' = C9\n'R' = CC\n'S' = CD\n'T' = CE\n'W' = D1\n'a' = D5\n'b' = D6\n'c' = D7\n'd' = D8\n'e' = D9\n'f' = DA\n'g' = DB\n'h' = DC\n'i' = DD\n'k' = DF\n'l' = E0\n'm' = E1\n'n' = E2\n'o' = E3\n'p' = E4\n'r' = E6\n's' = E7\n't' = E8\n'u' = E9\n'w' = EB\n'y' = ED\n'\\l' = FA\n'\\p' = FB\n'\\n' = FE\n'$' = FF\nPLAYER = FD 01\n";

const EVENT_MACROS: &str = "\t.macro lock\n\t.endm\n\t.macro release\n\t.endm\n\t.macro faceplayer\n\t.endm\n\t.macro end\n\t.endm\n\t.macro return\n\t.endm\n\t.macro waitstate\n\t.endm\n\t.macro dowildbattle\n\t.endm\n\t.macro msgbox text:req, type=MSGBOX_DEFAULT\n\t.endm\n\t.macro call destination:req\n\t.endm\n\t.macro nop\n\t.endm\n\t.macro delay time:req\n\t.endm\n\t.macro playse song_id:req\n\t.endm\n\t.macro playbgm song_id:req, save_song:req\n\t.endm\n\t.macro setflag flag:req\n\t.endm\n\t.macro goto destination:req\n\t.endm\n\t.macro goto_if_set flag:req, dest:req\n\t.endm\n\t.macro goto_if_eq var:req, value:req, dest:req\n\t.endm\n\t.macro applymovement localId:req, movements:req, map\n\t.endm\n\t.macro waitmovement localId:req, map\n\t.endm\n\t.macro warp map:req, a, b, c\n\t.endm\n\t.macro trainerbattle_no_intro trainer:req, lose_text:req\n\t.endm\n\t.macro setwildbattle species:req, level:req, item=ITEM_NONE\n\t.endm\n";

const EVENT_OBJECTS: &str = "#ifndef GUARD_CONSTANTS_EVENT_OBJECTS_H\n#define GUARD_CONSTANTS_EVENT_OBJECTS_H\n\n#define OBJ_EVENT_GFX_MOTH_KEEPER 0\n#define OBJ_EVENT_GFX_LAMP_GIRL   1\n#define NUM_OBJ_EVENT_GFX         2\n\n#define OBJ_EVENT_GFX_VARS (NUM_OBJ_EVENT_GFX + 1)\n#define OBJ_EVENT_GFX_VAR_0 (OBJ_EVENT_GFX_VARS + 0x0)\n#define OBJ_EVENT_GFX_VAR_F (OBJ_EVENT_GFX_VARS + 0xF)\n\n#define MOVEMENT_TYPE_NONE 0\n#define MOVEMENT_TYPE_WANDER_AROUND 2\n#define MOVEMENT_TYPE_FACE_DOWN 8\n#define TRAINER_TYPE_NONE 0\n#define TRAINER_TYPE_NORMAL 1\n\n#endif // GUARD_CONSTANTS_EVENT_OBJECTS_H\n";

const TRAINERS: &str = "const struct Trainer gTrainers[] = {\n    [TRAINER_NONE] =\n    {\n        .trainerName = _(\"\"),\n    },\n\n    // } a brace in a comment\n    [TRAINER_WREN] =\n    {\n        .partyFlags = 0,\n        .trainerClass = TRAINER_CLASS_LAMPLIGHTER, /* } and here */\n        .encounterMusic_gender = F_TRAINER_FEMALE | TRAINER_ENCOUNTER_MUSIC_CALM,\n        .trainerPic = TRAINER_PIC_LAMPLIGHTER,\n        .trainerName = _(\"WREN\"),\n        .items = {ITEM_LAMP_OIL, ITEM_NONE},\n        .doubleBattle = FALSE,\n        .aiFlags = AI_SCRIPT_CHECK_BAD_MOVE,\n        .party = NO_ITEM_DEFAULT_MOVES(sParty_Wren),\n    },\n};\n";

const TRAINER_PARTIES: &str = "/*\n=== TRAINER_WREN ===\nName: NOT THIS ONE\n*/\n\n=== TRAINER_NONE ===\nName:\n\n=== TRAINER_WREN ===\nName: WREN\nClass: Lamplighter\nPic: Lamplighter\nGender: Female\nMusic: Calm\nItems: Lamp Oil\nDouble Battle: No\nAI: Check Bad Move\n\nMothling\nLevel: 5\n";

pub(crate) fn text(value: &str) -> FieldValue {
    FieldValue::Text(value.into())
}

pub(crate) fn fields<const N: usize>(all: [(&str, FieldValue); N]) -> BTreeMap<String, FieldValue> {
    all.into_iter().map(|(k, v)| (k.into(), v)).collect()
}

pub(crate) fn create<const N: usize>(
    schema: &str,
    all: [(&str, FieldValue); N],
) -> AuthoringMutation {
    AuthoringMutation::Create {
        schema_id: schema.into(),
        id: None,
        fields: fields(all),
    }
}

pub(crate) fn update<const N: usize>(
    schema: &str,
    id: &str,
    all: [(&str, FieldValue); N],
) -> AuthoringMutation {
    AuthoringMutation::Update {
        schema_id: schema.into(),
        id: id.into(),
        changes: fields(all),
    }
}

pub(crate) fn delete(schema: &str, id: &str) -> AuthoringMutation {
    AuthoringMutation::Delete {
        schema_id: schema.into(),
        id: id.into(),
    }
}

pub(crate) fn codes<T>(result: WorkspaceResult<T>) -> Vec<String> {
    let problems = result.err().unwrap_or_default();
    problems.into_iter().map(|d| d.code).collect()
}

/// What an accepted edit warned about, apart from the warning every delete of its kind has.
pub(crate) fn notes(staged: WorkspaceResult<StagedFiles>) -> Vec<String> {
    let notes = staged.expect("stage").diagnostics;
    let codes = notes.into_iter().map(|d| d.code);
    codes.filter(|code| code != "C_CODE_NOT_CHECKED").collect()
}

pub(crate) fn read(folder: &Folder, schema: &str, id: &str) -> BTreeMap<String, FieldValue> {
    let record = DecompGen3Adapter.read_entity(folder, schema, &id.into());
    record.expect("readable record").fields
}

pub(crate) fn ids(folder: &Folder, schema: &str) -> Vec<String> {
    let all = DecompGen3Adapter.list_entities(folder, schema);
    all.expect("list").into_iter().map(|e| e.id.0).collect()
}

pub(crate) fn every_field_is_in_its_schema(folder: &Folder, kinds: &[&str]) {
    let schemas = DecompGen3Adapter.schemas(folder).expect("schemas");
    for kind in kinds {
        let schema = schemas.iter().find(|s| s.id == *kind).expect(kind);
        let named: Vec<_> = schema.fields.iter().map(|f| f.name.as_str()).collect();
        for id in ids(folder, &schema.id) {
            for name in read(folder, &schema.id, &id).keys() {
                assert!(
                    named.contains(&name.as_str()),
                    "{} has no {name}",
                    schema.id
                );
            }
        }
    }
}

pub(super) const MAP_TOOL: &str = "tools/mapjson/mapjson.cpp";

/// Broken or hostile files must be refused quickly, never hang the request.
#[test]
fn awkward_files_never_take_long() {
    const PARTS: &[&str] = &[
        "{",
        "}",
        "[",
        "(",
        "\"",
        "'",
        "/*",
        "//",
        "\\",
        "`",
        "=",
        ",",
        ";",
        ":",
        "#if 1\n",
        "#endif\n",
        "#define A B\n",
        "a:\n",
        "a_b ",
        ".x = {",
        "[A] = {",
        "enum {",
        "script a {",
        "\t.4byte A\n",
        "\tcreatesprite a, b\n",
        "gMovesInfo[] = {",
    ];
    let label = "HollowFen_EventScript_Keeper";
    let speak = scripts::program(vec![ScriptOp::LockPlayer, ScriptOp::End]);
    let change = update("moves", "MOVE_FEN_SLAP", [("power", FieldValue::U8(1))]);
    let mut slow = Vec::new();
    for path in [
        "data/maps/HollowFen/scripts.inc",
        "data/maps/HollowFen/scripts.pory",
        "data/battle_anim_scripts.s",
        "src/data/moves_info.h",
        "include/constants/moves.h",
        "include/battle_anim_scripts.h",
        "charmap.txt",
    ] {
        for part in PARTS {
            let time = |times: usize| {
                let mut folder = moves::expansion_with_moves();
                folder.put("tools/poryscript/README.md", "");
                let before = folder.files.get(path).cloned().unwrap_or_default();
                let mut text = String::from_utf8(before).expect("text");
                text.push_str(&part.repeat(times));
                folder.put(path, text);
                let started = std::time::Instant::now();
                let id = Some(&EntityId(label.into()));
                let _ = DecompGen3Adapter.stage_script(&folder, "map_scripts", id, &speak);
                let id = Some(&EntityId("gBattleAnimMove_FenSlap".into()));
                let _ = DecompGen3Adapter.stage_script(&folder, "battle_anims", id, &speak);
                let _ = DecompGen3Adapter.stage_file_patches(&folder, &change);
                started.elapsed()
            };
            // Finding an enum's list was slow only in a long file, and every long file costs time.
            let most = if *part == "enum {" { 20_000 } else { 1_000 };
            // Four times the text may take about four times as long, however slow the computer is.
            let grows_too_much = || {
                let took = time(most);
                took > std::time::Duration::from_secs(1) && took > time(most / 4) * 8
            };
            // Other work can slow one run down, but not each of three.
            if (0..3).all(|_| grows_too_much()) {
                slow.push(format!("{part:?} in {path}"));
            }
        }
    }
    assert!(slow.is_empty(), "{slow:#?}");
}
