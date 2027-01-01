use std::collections::BTreeMap;

use crate::adapters::gba_platform::GbaPlatformAdapter;
use crate::adapters::gen3::script_spans::{script_spans, ScriptWalk, MOST_COMMANDS};
use crate::adapters::gen3_engine::{Gen3Adapter, Gen3Profile, GBA_ROM_BASE_ADDR};
use crate::practice_fixture::{
    build_practice_game_for_authoring, build_practice_game_for_authoring_with, PRACTICE_FREE_SPACE,
};
use crate::sdk::*;

/// The first map's counts and list addresses, and those of `0:1`.
const FIRST_EVENTS: usize = 0x1060;
const SECOND_EVENTS: usize = 0x2020;
const FREE: usize = PRACTICE_FREE_SPACE.start;

pub(super) struct Game {
    pub(super) base: Vec<u8>,
    pub(super) rom: Vec<u8>,
    pub(super) adapter: Gen3Adapter,
}

impl Game {
    pub(super) fn new() -> Self {
        Self::of(build_practice_game_for_authoring())
    }

    pub(super) fn with(change: impl FnOnce(&mut Vec<u8>, &mut Gen3Profile)) -> Self {
        Self::of(build_practice_game_for_authoring_with(change))
    }

    fn of((base, adapter): (Vec<u8>, Gen3Adapter)) -> Self {
        let rom = base.clone();
        Self { base, rom, adapter }
    }

    pub(super) fn original(&self) -> BaseProvenance<'_> {
        BaseProvenance {
            sha256: &self.adapter.profile().base_sha256,
            rom: &self.base,
        }
    }

    pub(super) fn is_known(&self) -> bool {
        let header = GbaPlatformAdapter::new()
            .probe_header(&self.rom)
            .expect("header");
        let found = self
            .adapter
            .match_rom_with_base(&header, &self.rom, Some(self.original()));
        found.is_matched()
    }

    pub(super) fn save(&mut self, patches: &[BytePatch]) {
        for patch in patches {
            self.rom[patch.offset..patch.offset + patch.bytes.len()].copy_from_slice(&patch.bytes);
        }
    }

    pub(super) fn point(&mut self, at: usize, target: usize) {
        let ptr = GBA_ROM_BASE_ADDR + target as u32;
        self.rom[at..at + 4].copy_from_slice(&ptr.to_le_bytes());
    }

    pub(super) fn move_list(
        &mut self,
        (count_at, pointer_at): (usize, usize),
        count: u8,
        to: usize,
    ) {
        self.rom[count_at] = count;
        self.point(pointer_at, to);
    }
}

pub(super) fn program(ops: serde_json::Value) -> ScriptProgram {
    let blocks = serde_json::json!([{"label": "main", "ops": ops}]);
    serde_json::from_value(serde_json::json!({"entry": "main", "blocks": blocks})).expect("program")
}

fn talk(text: &str) -> ScriptProgram {
    program(serde_json::json!([{"op": "message", "text": text}, {"op": "end"}]))
}

/// Each list's count and address on `0:1`, and an entry's size.
pub(super) const SECOND_LISTS: [((usize, usize), usize); 4] = [
    ((SECOND_EVENTS, SECOND_EVENTS + 4), 24),
    ((SECOND_EVENTS + 1, SECOND_EVENTS + 8), 8),
    ((SECOND_EVENTS + 2, SECOND_EVENTS + 12), 16),
    ((SECOND_EVENTS + 3, SECOND_EVENTS + 16), 12),
];

#[test]
fn a_list_can_shrink_where_it_was_or_move_into_empty_free_space() {
    for (at, size) in SECOND_LISTS {
        let mut game = Game::new();
        game.rom[at.0] = 0;
        assert!(game.is_known(), "emptied list of {size}-byte entries");

        game.move_list(at, 2, FREE + 0x20);
        game.rom[FREE + 0x20..FREE + 0x20 + 2 * size].fill(0);
        assert!(game.is_known(), "moved list of {size}-byte entries");
    }
}

#[test]
fn a_list_anywhere_else_is_refused() {
    for (at, size) in SECOND_LISTS {
        let refused = |why: &str, change: &dyn Fn(&mut Game)| {
            let mut game = Game::new();
            change(&mut game);
            assert!(!game.is_known(), "{why}, {size}-byte entries");
        };
        refused("grown in place", &|g| g.rom[at.0] += 1);
        refused("another map's list", &|g| g.move_list(at, 1, 0x1200));
        refused("unaligned", &|g| g.move_list(at, 1, FREE + 0x22));
        refused("past free space", &|g| {
            g.move_list(at, 2, PRACTICE_FREE_SPACE.end - size);
        });
        refused("shared with a list that moved too", &|g| {
            g.move_list(at, 1, FREE + 0x20);
            g.move_list((FIRST_EVENTS, FIRST_EVENTS + 4), 1, FREE + 0x20);
        });
        refused("on a moved party", &|g| {
            let order = FieldValue::List([0, 1, 255].map(FieldValue::U8).to_vec());
            let party = grow_party(g, order);
            g.save(&party);
            let party = party.iter().find(|p| p.offset >= FREE).expect("moved");
            let party = party.offset;
            g.move_list(at, 1, party);
        });
    }
    let mut game = Game::new();
    game.move_list((FIRST_EVENTS, FIRST_EVENTS + 4), 65, FREE + 0x20);
    assert!(!game.is_known(), "more people than the game has room for");
}

fn grow_party(game: &Game, order: FieldValue) -> Vec<BytePatch> {
    let edit = StagedEdit {
        schema_id: "trainers".into(),
        id: "1".into(),
        changes: BTreeMap::from([("party_order".into(), order)]),
    };
    let staged = game
        .adapter
        .stage_edit_with_base(&game.rom, &edit, Some(game.original()));
    staged.expect("grow the party")
}

/// With no margin around live data, only a reservation keeps an end marker, which looks empty.
fn without_margin() -> Game {
    Game::with(|_, profile| profile.free_space[0].guard_bytes = 0)
}

#[test]
fn nothing_added_later_lands_on_a_live_list_or_script() {
    let order = || FieldValue::List([0, 1, 255].map(FieldValue::U8).to_vec());
    let lands_on = |game: &Game, live: std::ops::Range<usize>| {
        let mut patches = grow_party(game, order());
        let script = game.adapter.stage_script(
            &game.rom,
            "map_scripts",
            None,
            &talk("HELLO"),
            Some(game.original()),
        );
        patches.extend(script.expect("stage script").patches);
        patches
            .iter()
            .any(|p| p.offset < live.end && live.start < p.offset + p.bytes.len())
    };

    // Everything about this person reads as empty space.
    let mut game = without_margin();
    game.move_list((FIRST_EVENTS, FIRST_EVENTS + 4), 1, FREE);
    assert!(game.is_known());
    assert!(!lands_on(&game, FREE..FREE + 24), "list");

    let mut game = without_margin();
    let script = game.adapter.stage_script(
        &game.rom,
        "map_scripts",
        None,
        &talk("HELLO"),
        Some(game.original()),
    );
    let script = script.expect("stage script");
    let [patch] = &script.patches[..] else {
        panic!("one block");
    };
    let live = patch.offset..patch.offset + patch.bytes.len();
    game.save(&script.patches);
    game.point(0x1200 + 0x10, live.start);
    assert!(game.is_known());
    assert!(!lands_on(&game, live), "script");
}

#[test]
fn a_compiled_script_is_measured_to_its_last_byte() {
    let game = Game::new();
    let program: ScriptProgram = serde_json::from_value(serde_json::json!({
        "entry": "main",
        "blocks": [
            {"label": "main", "ops": [
                {"op": "lock_player"},
                {"op": "branch_if", "condition": {"kind": "flag_set", "flag": "flags:0x0800"}, "target": "again"},
                {"op": "message", "text": "HELLO"},
                {"op": "move_actor", "actor": "actors:1", "steps": [{"direction": "up", "count": 2}]},
                {"op": "call", "target": "sub"},
                {"op": "start_trainer_battle", "trainer_ref": "trainers:1"},
                {"op": "jump", "target": "again"}
            ]},
            {"label": "again", "ops": [{"op": "message", "text": "BYE"}, {"op": "jump", "target": "again"}]},
            {"label": "sub", "ops": [{"op": "return"}]}
        ]
    }))
    .expect("program");
    let staged = game
        .adapter
        .stage_script(
            &game.rom,
            "map_scripts",
            None,
            &program,
            Some(game.original()),
        )
        .expect("stage");
    assert_eq!(staged.diagnostics, []);
    let mut after = Game::new();
    after.save(&staged.patches);
    let patch = &staged.patches[0];
    let mut spans = script_spans(
        &after.rom,
        &game.base,
        patch.offset,
        &game.adapter.profile().free_space,
    )
    .expect("readable");
    spans.sort_by_key(|span| span.start);
    let mut at = patch.offset;
    for span in spans {
        assert_eq!(span.start, at, "a gap nothing reserves");
        at = span.end;
    }
    assert_eq!(at, patch.offset + patch.bytes.len());
}

#[test]
fn a_script_that_cant_be_measured_stops_additions_but_not_the_game() {
    let mut game = Game::new();
    // An unknown command in free space.
    game.rom[FREE + 0x40..FREE + 0x42].copy_from_slice(&[0xE0, 0x02]);
    game.point(0x1200 + 0x10, FREE + 0x40);
    assert!(game.is_known(), "it opened before, so it still does");

    let staged = game.adapter.stage_script(
        &game.rom,
        "map_scripts",
        None,
        &talk("HELLO"),
        Some(game.original()),
    );
    let staged = staged.expect("diagnostics");
    assert!(staged.patches.is_empty());
    let [diagnostic] = &staged.diagnostics[..] else {
        panic!("one reason, got {:?}", staged.diagnostics);
    };
    assert_eq!(diagnostic.code, "LIVE_SCRIPT_UNREADABLE");
    assert!(diagnostic
        .message
        .contains("Person 1 on Courtyard (0:0) runs"));

    let edit = StagedEdit {
        schema_id: "trainers".into(),
        id: "1".into(),
        changes: BTreeMap::from([(
            "party_order".into(),
            FieldValue::List([0, 1, 255].map(FieldValue::U8).to_vec()),
        )]),
    };
    let party = game
        .adapter
        .stage_edit_with_base(&game.rom, &edit, Some(game.original()));
    assert!(party.is_err());
}

#[test]
fn a_script_on_a_moved_table_is_refused() {
    let mut game = Game::new();
    game.move_list((FIRST_EVENTS, FIRST_EVENTS + 4), 1, FREE + 0x20);
    // The person's first bytes are also a script they run.
    game.rom[FREE + 0x20..FREE + 0x38].fill(0);
    game.rom[FREE + 0x20..FREE + 0x23].copy_from_slice(&[0x01, 0x01, 0x02]);
    assert!(game.is_known());
    game.point(FREE + 0x20 + 0x10, FREE + 0x20);
    assert!(!game.is_known());
}

#[test]
fn scripts_are_offered_with_how_to_get_one_run() {
    let game = Game::new();
    let header = GbaPlatformAdapter::new()
        .probe_header(&game.rom)
        .expect("header");
    let ProfileMatch::Matched { capabilities, .. } = game.adapter.match_rom(&header, &game.rom)
    else {
        panic!("known game");
    };
    let is_offered = |c: &CapabilityDescriptor| c.kind == CapabilityKind::ScriptEdit;
    let id = EntityId::from("0x002078");
    let original = Some(game.original());
    let refused = game.adapter.stage_script(
        &game.rom,
        "map_scripts",
        Some(&id),
        &talk("HELLO"),
        original,
    );
    let fix = &refused.expect("diagnostics").diagnostics[0].suggested_fix;
    assert!(capabilities.iter().any(is_offered));
    assert!(fix.as_ref().is_some_and(|fix| fix.contains("script value")));
}

#[test]
fn a_script_needs_a_game_with_maps_and_free_space_and_real_places() {
    let no_room = Game::with(|_, profile| profile.free_space.clear());
    let stage = |game: &Game, schema: &str, id: Option<&str>, program: &ScriptProgram| {
        let id = id.map(EntityId::from);
        let original = Some(game.original());
        game.adapter
            .stage_script(&game.rom, schema, id.as_ref(), program, original)
    };
    let refused = stage(&no_room, "map_scripts", None, &talk("HELLO"));
    assert!(matches!(
        refused,
        Err(AdapterError::UnsupportedCapability { .. })
    ));

    let game = Game::new();
    assert_eq!(
        stage(&game, "poems", None, &talk("HELLO")),
        Err(AdapterError::UnknownSchema("poems".into()))
    );
    let codes = |staged: Result<StagedAuthoring, AdapterError>| {
        let staged = staged.expect("diagnostics");
        assert!(staged.patches.is_empty());
        let codes = staged.diagnostics.into_iter().map(|d| d.code);
        codes.collect::<Vec<_>>()
    };
    let replaced = stage(&game, "map_scripts", Some("0x002078"), &talk("HELLO"));
    assert_eq!(codes(replaced), ["SCRIPT_ID_NOT_ACCEPTED"]);
    let away = program(serde_json::json!([
        {"op": "warp", "map_ref": "maps:0:9", "x": 1, "y": 1},
        {"op": "start_trainer_battle", "trainer_ref": "trainers:3"},
        {"op": "end"}
    ]));
    let away = codes(stage(&game, "map_scripts", None, &away));
    assert!(away.contains(&"INVALID_ENTITY_REF".to_owned()), "{away:?}");
}

/// The first map's person runs `script`, which is put in free space with a word it can say.
fn person_runs(script: &[u8]) -> Game {
    let mut game = Game::new();
    game.rom[FREE + 0x40..FREE + 0x40 + script.len()].copy_from_slice(script);
    game.rom[FREE + 0x140..FREE + 0x142].copy_from_slice(&[0xBB, 0xFF]);
    game.point(0x1200 + 0x10, FREE + 0x40);
    game
}

pub(super) fn try_growing_a_party(game: &Game) -> Result<Vec<BytePatch>, AdapterError> {
    let edit = StagedEdit {
        schema_id: "trainers".into(),
        id: "1".into(),
        changes: BTreeMap::from([(
            "party_order".into(),
            FieldValue::List([0, 1, 255].map(FieldValue::U8).to_vec()),
        )]),
    };
    game.adapter
        .stage_edit_with_base(&game.rom, &edit, Some(game.original()))
}

#[test]
fn ordinary_commands_are_measured_with_all_they_lead_to() {
    const WORD: [u8; 4] = [0x40, 0x41, 0x00, 0x08];
    const CODE: [u8; 4] = [0x60, 0x41, 0x00, 0x08];
    let battle = |kind: u8, pointers: &[[u8; 4]]| {
        let mut script = vec![0x5C, kind, 1, 0, 0, 0];
        script.extend(pointers.concat());
        script.push(0x02);
        script
    };
    let call_if = [&[0x07, 1][..], &CODE, &[0x02]].concat();
    for (what, script, leads_to_code) in [
        ("call_if", call_if, true),
        ("setorcopyvar", vec![0x1A, 0x00, 0x80, 1, 0, 0x02], false),
        ("special", vec![0x25, 0, 0, 0x02], false),
        ("battle 0", battle(0, &[WORD, WORD]), false),
        ("battle 1", battle(1, &[WORD, WORD, CODE]), true),
        ("battle 2", battle(2, &[WORD, WORD, CODE]), true),
        ("battle 3", battle(3, &[WORD]), false),
        ("battle 4", battle(4, &[WORD, WORD, WORD]), false),
        ("battle 5", battle(5, &[WORD, WORD]), false),
        ("battle 6", battle(6, &[WORD, WORD, WORD, CODE]), true),
        ("battle 7", battle(7, &[WORD, WORD, WORD]), false),
        ("battle 8", battle(8, &[WORD, WORD, WORD, CODE]), true),
        ("battle 9", battle(9, &[WORD, WORD]), false),
    ] {
        let mut game = person_runs(&script);
        game.rom[FREE + 0x160] = 0x03;
        let spans = script_spans(
            &game.rom,
            &game.base,
            FREE + 0x40,
            &game.adapter.profile().free_space,
        );
        let mut spans = spans.unwrap_or_else(|| panic!("{what} can't be read"));
        spans.sort_by_key(|span| span.start);
        spans.dedup();
        let whole = FREE + 0x40..FREE + 0x40 + script.len();
        let mut expected = vec![whole];
        if what.starts_with("battle") {
            expected.push(FREE + 0x140..FREE + 0x142);
        }
        if leads_to_code {
            expected.push(FREE + 0x160..FREE + 0x161);
        }
        assert_eq!(spans, expected, "{what}");
        assert!(game.is_known(), "{what}");
        try_growing_a_party(&game).unwrap_or_else(|e| panic!("{what}: {e}"));
    }
}

#[test]
fn a_party_that_cant_grow_beside_an_unread_script_says_why() {
    let game = person_runs(&[0xE0, 0x02]);
    let refused = try_growing_a_party(&game).expect_err("refused").to_string();
    assert!(refused.contains("can't read to its end"), "{refused}");
    let view = game
        .adapter
        .view_entity_with_base(&game.rom, "trainers", &"1".into(), Some(game.original()))
        .expect("view");
    let reasons: Vec<_> = view
        .limits
        .values()
        .filter_map(|l| l.reason.as_deref())
        .collect();
    let is_true = |why: &&str| why.contains("can't read to its end");
    assert!(reasons.iter().any(is_true), "{reasons:?}");
}

#[test]
fn a_record_beside_an_unread_script_says_why_its_group_cant_be_copied() {
    const SECOND_TRAINER: usize = 0x0400 + 40;
    const THIRD_TRAINER: usize = SECOND_TRAINER + 40;
    let mut game = person_runs(&[0xE0, 0x02]);
    let view = |game: &Game| {
        let adapter = &game.adapter;
        adapter
            .view_entity_with_base(&game.rom, "trainers", &"1".into(), Some(game.original()))
            .expect("view")
    };
    let why = "runs a script Cartridge can't read to its end";
    let moves = |view: &RecordView| match view.availability.get("party_0_moves") {
        Some(FieldAvailability::CanBeStored {
            reason,
            enable_action: None,
        }) => reason.clone(),
        other => panic!("nothing to turn on, got {other:?}"),
    };
    let alone = view(&game);
    assert!(moves(&alone).contains(why), "{}", moves(&alone));

    // Another trainer uses the same party, so any change to it needs a copy.
    let [flags, size] = [0, 32];
    game.rom[THIRD_TRAINER + flags] = game.rom[SECOND_TRAINER + flags];
    game.rom[THIRD_TRAINER + size] = game.rom[SECOND_TRAINER + size];
    let party = SECOND_TRAINER + 36..SECOND_TRAINER + 40;
    game.rom.copy_within(party, THIRD_TRAINER + 36);
    let shared = view(&game);
    let can = shared.member_capabilities.expect("a shared party is held");
    assert!(!can.can_add && !can.can_remove && !can.can_reorder);
    let reason = can.resize_reason.expect("a reason");
    assert!(reason.contains(why), "{reason}");
}

#[test]
fn nobody_new_fits_beside_an_unread_script_and_it_says_how_to_go_on() {
    let game = person_runs(&[0xE0, 0x02]);
    let add = AuthoringMutation::Create {
        schema_id: "map_events".into(),
        id: None,
        fields: BTreeMap::from([
            ("map_id".into(), FieldValue::EntityRef("0:0".into())),
            ("x".into(), FieldValue::U16(1)),
            ("y".into(), FieldValue::U16(1)),
        ]),
    };
    let staged = game
        .adapter
        .stage_authoring_mutation(&game.rom, &add, Some(game.original()))
        .expect("diagnostics");
    assert!(staged.patches.is_empty());
    let codes: Vec<_> = staged.diagnostics.iter().map(|d| &*d.code).collect();
    assert_eq!(codes, ["LIVE_SCRIPT_UNREADABLE"]);
}

#[test]
fn a_command_is_read_once_however_many_scripts_share_it() {
    const LEN: usize = 0x3000;
    let mut game = Game::new();
    let from = FREE + 0x100;
    game.rom[from..from + LEN].fill(0);
    game.rom[from + LEN - 1] = 0x02;
    let free_space = &game.adapter.profile().free_space;
    let mut walk = ScriptWalk::new(&game.rom, &game.base, free_space);
    for start in from..from + 64 {
        walk.follow(start).expect("readable");
    }
    assert_eq!(walk.commands_read(), LEN);
    let whole = from..from + LEN;
    assert_eq!(walk.spans, [whole]);
}

#[test]
fn scripts_too_long_to_check_stop_additions_and_say_so() {
    let end = FREE + MOST_COMMANDS + 0x1000;
    let mut game = Game::with(|rom, profile| {
        rom.resize(end, 0xFF);
        profile.free_space[0].end = end;
        profile.signatures.rom_size = end;
    });
    game.rom[FREE + 0x100..end - 0x100].fill(0);
    game.point(0x1200 + 0x10, FREE + 0x100);
    assert!(game.is_known());
    let refused = try_growing_a_party(&game).expect_err("refused").to_string();
    assert!(refused.contains("too long to check"), "{refused}");
}

#[test]
#[ignore = "only prints times"]
fn time_opening_a_large_made_up_game() {
    for size in [PRACTICE_FREE_SPACE.end, 0x0100_0000] {
        let mut game = Game::with(|rom, profile| {
            rom.resize(size, 0xFF);
            profile.free_space[0].end = size;
            profile.signatures.rom_size = size;
        });
        let time = |what: &str, game: &Game| {
            let start = std::time::Instant::now();
            for _ in 0..5 {
                assert!(game.is_known());
            }
            println!("{size:#x} {what}: {:.1?} each", start.elapsed() / 5);
        };
        time("as it came", &game);
        game.rom[FIRST_EVENTS] = 0;
        time("edited", &game);
    }
}

/// An original script that now goes on to `to`.
fn original_goes_to(game: &mut Game, at: usize, to: usize) {
    game.rom[at] = 0x05;
    game.point(at + 1, to);
}

#[test]
fn an_original_script_that_goes_into_free_space_keeps_what_is_there() {
    type Change<'a> = (&'a str, &'a dyn Fn(&mut Game));
    let scripts: [Change; 4] = [
        ("person", &|game| {
            original_goes_to(game, 0x2078, FREE + 0x20)
        }),
        ("map script", &|game| {
            game.rom[0x2140] = 3;
            game.point(0x2141, FREE + 0x20);
            game.point(0x2008, 0x2140);
        }),
        ("map script with a condition", &|game| {
            game.rom[0x2140] = 2;
            game.point(0x2141, 0x2150);
            game.rom[0x2150..0x2154].copy_from_slice(&[0x01, 0x40, 1, 0]);
            game.point(0x2154, FREE + 0x20);
            game.point(0x2008, 0x2140);
        }),
        ("new list of map scripts", &|game| {
            game.rom[FREE + 0x80] = 1;
            game.point(FREE + 0x81, FREE + 0x20);
            game.rom[FREE + 0x86] = 0;
            game.rom[FREE + 0x85] = 0;
            game.point(0x2008, FREE + 0x80);
        }),
    ];
    for (who, change) in scripts {
        let mut game = Game::new();
        change(&mut game);
        game.rom[FREE + 0x20..FREE + 0x23].copy_from_slice(&[0x6A, 0x6C, 0x02]);
        assert!(game.is_known(), "{who}");
        try_growing_a_party(&game).unwrap_or_else(|e| panic!("{who}: {e}"));
        let mut on_top = Game {
            rom: game.rom.clone(),
            ..Game::new()
        };
        on_top.move_list(SECOND_LISTS[1].0, 1, FREE + 0x20);
        assert!(!on_top.is_known(), "{who}: a door on the script");

        // What can't be read there stops additions, but not the game.
        game.rom[FREE + 0x20] = 0xE0;
        assert!(game.is_known(), "{who}");
        let refused = try_growing_a_party(&game).expect_err(who).to_string();
        assert!(
            refused.contains("can't read to its end"),
            "{who}: {refused}"
        );
    }
}

#[test]
fn an_original_script_that_cant_be_read_stops_nothing() {
    for unread in [
        // An unknown command, then an address in space that was empty all along.
        &[0xE0, 0x05, 0x20, 0x40, 0x00, 0x08][..],
        &[0x05, 0x20, 0x40, 0x00, 0x08],
        &[0x05, 0, 0, 0, 0],
    ] {
        let mut game = Game::with(|rom, _| {
            rom[0x2078..0x2078 + unread.len()].copy_from_slice(unread);
            rom[0x2140] = 9;
            rom[0x2008..0x200C].copy_from_slice(&[0x40, 0x21, 0, 0x08]);
        });
        assert!(game.is_known());
        try_growing_a_party(&game).expect("as it came");
        game.rom[FIRST_EVENTS] = 0;
        assert!(game.is_known());
        try_growing_a_party(&game).expect("edited");
    }
}

#[test]
fn a_list_with_nothing_in_it_may_point_nowhere() {
    for (at, size) in SECOND_LISTS {
        let mut game = Game::new();
        game.rom[at.1..at.1 + 4].fill(0);
        game.rom[at.0] = 0;
        assert!(game.is_known(), "{size}-byte entries");
        game.rom[at.0] = 1;
        assert!(!game.is_known(), "one entry nowhere, {size}-byte entries");
    }
}

#[test]
fn bytes_may_not_leave_a_door_that_leads_nowhere() {
    const FIRST_DOOR_COUNT: usize = FIRST_EVENTS + 1;
    // The door on `0:1`: which door it arrives at, then its map and bank.
    const ENDS: usize = 0x2060 + 5;
    let refused = |changes: &[(usize, u8)]| {
        let game = Game::new();
        let mut after = game.rom.clone();
        for &(at, byte) in changes {
            after[at] = byte;
        }
        game.adapter.why_not_as_bytes(&game.rom, &after)
    };
    for (what, changes) in [
        ("no such door", &[(ENDS, 7)][..]),
        ("no such map", &[(ENDS + 2, 9)]),
        ("a map without doors", &[(ENDS + 2, 1)]),
        (
            "the door it arrives at is taken away",
            &[(FIRST_DOOR_COUNT, 0)],
        ),
    ] {
        let why = refused(changes).unwrap_or_else(|| panic!("{what}"));
        assert!(why.contains("a door that isn't there"), "{what}: {why}");
    }
    for changes in [
        &[(ENDS, 127)][..],
        &[(ENDS + 1, 127), (ENDS + 2, 127)],
        &[(ENDS - 5, 4)],
    ] {
        assert_eq!(refused(changes), None, "{changes:?}");
    }
    let led_nowhere = Game::with(|rom, _| rom[ENDS] = 7);
    let mut after = led_nowhere.rom.clone();
    after[ENDS - 5] = 4;
    let why = led_nowhere
        .adapter
        .why_not_as_bytes(&led_nowhere.rom, &after);
    assert_eq!(why, None, "it was like that before");
}

#[test]
fn bytes_may_not_give_two_people_one_number() {
    const FIRST_PERSON: usize = 0x1200;
    const NEXT_PERSON: usize = 0x1218;
    let refused = |game: &Game, change: &dyn Fn(&mut [u8])| {
        let mut after = game.rom.clone();
        change(&mut after);
        game.adapter.why_not_as_bytes(&game.rom, &after)
    };
    let game = Game::new();
    let why = refused(&game, &|rom| rom[NEXT_PERSON] = 1).expect("two people with number 1");
    assert!(why.contains("local_id 1"), "{why}");
    assert_eq!(refused(&game, &|rom| rom[NEXT_PERSON] = 9), None);
    let swapped = refused(&game, &|rom| rom.swap(FIRST_PERSON, NEXT_PERSON));
    assert_eq!(swapped, None);

    let twice = Game::with(|rom, _| rom[NEXT_PERSON] = 1);
    assert!(twice.is_known(), "it opens");
    assert_eq!(refused(&twice, &|rom| rom[NEXT_PERSON + 4] = 3), None);
    assert_eq!(refused(&twice, &|rom| rom[NEXT_PERSON] = 2), None);
    let edit = StagedEdit {
        schema_id: "map_events".into(),
        id: "0:0:1".into(),
        changes: BTreeMap::from([("x".into(), FieldValue::U16(3))]),
    };
    let original = Some(twice.original());
    let staged = twice
        .adapter
        .stage_edit_with_base(&twice.rom, &edit, original);
    assert!(!staged.expect("still editable").is_empty());
}
