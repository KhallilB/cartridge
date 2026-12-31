//! What a script keeps where free space begins and ends, and when it can't be read to its end.

use std::ops::Range;

use crate::adapters::gen3::event_lists_test::*;
use crate::adapters::gen3::script_spans::{ScriptWalk, Unread, MOST_COMMANDS};
use crate::adapters::gen3_engine::Gen3Adapter;
use crate::practice_fixture::PRACTICE_FREE_SPACE;

const FREE: usize = PRACTICE_FREE_SPACE.start;
/// Where free space ends, or a second range begins, in some of these games.
const EDGE: usize = 0x6000;
const FIRST_SCRIPT: usize = 0x1200 + 0x10;
/// The door list on `0:1`.
const DOORS: (usize, usize) = (0x2021, 0x2028);
const NOP: u8 = 0x00;
const END: u8 = 0x02;
const GOTO: u8 = 0x05;
const LOCK: u8 = 0x6A;
const UNKNOWN: u8 = 0xE0;

fn only(span: Range<usize>) -> Vec<Range<usize>> {
    vec![span]
}

fn ends_at_edge() -> Game {
    Game::with(|rom, profile| {
        rom[EDGE..].fill(NOP);
        profile.free_space[0].end = EDGE;
    })
}

fn two_ranges() -> Game {
    Game::with(|_, profile| {
        let mut second = profile.free_space[0];
        profile.free_space[0].end = EDGE;
        second.start = EDGE;
        profile.free_space.push(second);
    })
}

impl Game {
    fn put(&mut self, at: usize, bytes: &[u8]) {
        self.rom[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn goto(&mut self, at: usize, to: usize) {
        self.rom[at] = GOTO;
        self.point(at + 1, to);
    }

    /// What is kept, with touching stretches as one, and whether all of it was read.
    fn kept(&self, start: usize) -> (Vec<Range<usize>>, Result<(), Unread>) {
        let free_space = &self.adapter.profile().free_space;
        let mut walk = ScriptWalk::new(&self.rom, &self.base, free_space);
        let read = walk.follow(start);
        walk.spans.sort_by_key(|span| (span.start, span.end));
        let mut kept: Vec<Range<usize>> = Vec::new();
        for span in walk.spans {
            match kept.last_mut() {
                Some(last) if span.start <= last.end => last.end = last.end.max(span.end),
                _ => kept.push(span),
            }
        }
        (kept, read)
    }

    /// Whether the game opens while `0:1` keeps its one door at `at`.
    fn opens_with_a_door_at(&self, at: usize) -> bool {
        let mut game = Game {
            base: self.base.clone(),
            rom: self.rom.clone(),
            adapter: Gen3Adapter::from_profile(self.adapter.profile().clone()).expect("adapter"),
        };
        game.move_list(DOORS, 1, at);
        game.is_known()
    }
}

#[test]
fn a_script_that_runs_into_free_space_keeps_what_it_runs_there() {
    let mut game = Game::new();
    game.put(FREE - 2, &[NOP, NOP, LOCK, END]);
    game.point(FIRST_SCRIPT, FREE - 2);
    assert_eq!(game.kept(FREE - 2), (only(FREE..FREE + 2), Ok(())));
    assert!(game.is_known());
    try_growing_a_party(&game).expect("it was read to its end");
    assert!(!game.opens_with_a_door_at(FREE), "a door on the script");
    assert!(game.opens_with_a_door_at(FREE + 4), "a door beside it");

    game.put(FREE + 1, &[UNKNOWN]);
    assert_eq!(game.kept(FREE - 2).1, Err(Unread::Script));
    assert!(game.is_known());
    try_growing_a_party(&game).expect_err("its end isn't known");
}

#[test]
fn only_what_matters_to_free_space_has_to_be_read() {
    let mut game = Game::new();
    game.put(0x3000, &[UNKNOWN]);
    assert_eq!(
        game.kept(0x3000),
        (vec![], Ok(())),
        "changed, but not there"
    );
    // It goes on past what was written there.
    game.put(FREE - 1, &[NOP, LOCK]);
    let kept = (only(FREE..FREE + 2), Err(Unread::Script));
    assert_eq!(game.kept(FREE - 1), kept);
}

#[test]
fn a_script_that_runs_out_of_free_space_is_read_on() {
    let mut game = ends_at_edge();
    game.put(EDGE - 4, &[LOCK, NOP, NOP, NOP, LOCK, END]);
    game.point(FIRST_SCRIPT, EDGE - 4);
    assert_eq!(game.kept(EDGE - 4), (only(EDGE - 4..EDGE), Ok(())));
    assert!(game.is_known());
    try_growing_a_party(&game).expect("it was read to its end");
    assert!(!game.opens_with_a_door_at(EDGE - 8), "a door on the script");

    game.put(EDGE, &[UNKNOWN]);
    assert_eq!(
        game.kept(EDGE - 4),
        (only(EDGE - 4..EDGE), Err(Unread::Script))
    );
    // Free space can also be the last thing in the game.
    let mut game = Game::new();
    let end = PRACTICE_FREE_SPACE.end;
    game.put(end - 1, &[LOCK]);
    assert_eq!(
        game.kept(end - 1),
        (only(end - 1..end), Err(Unread::Script))
    );
}

#[test]
fn a_command_across_the_edge_keeps_its_part_of_free_space() {
    let into = {
        let mut game = Game::new();
        game.goto(FREE - 2, FREE + 0x40);
        game.put(FREE + 0x40, &[END]);
        game
    };
    let kept = vec![FREE..FREE + 3, FREE + 0x40..FREE + 0x41];
    assert_eq!(into.kept(FREE - 2), (kept, Ok(())));

    let mut out = ends_at_edge();
    out.goto(EDGE - 2, FREE + 0x40);
    out.put(FREE + 0x40, &[END]);
    let kept = vec![FREE + 0x40..FREE + 0x41, EDGE - 2..EDGE];
    assert_eq!(out.kept(EDGE - 2), (kept, Ok(())));

    // An address that leads nowhere, and a battle of no known kind.
    for bytes in [&[GOTO, 0, 0, 0, 0][..], &[NOP, 0x5C, 0xEE]] {
        let mut game = Game::new();
        game.put(FREE - 2, bytes);
        assert_eq!(game.kept(FREE - 2).1, Err(Unread::Script), "{bytes:?}");
    }
}

#[test]
fn a_script_can_use_two_free_ranges_that_touch() {
    let mut game = two_ranges();
    game.put(EDGE - 4, &[LOCK, NOP]);
    game.goto(EDGE - 2, EDGE + 0x40);
    game.put(EDGE + 0x40, &[LOCK, END]);
    game.point(FIRST_SCRIPT, EDGE - 4);
    let kept = vec![EDGE - 4..EDGE + 3, EDGE + 0x40..EDGE + 0x42];
    assert_eq!(game.kept(EDGE - 4), (kept, Ok(())));
    assert!(game.is_known());
    try_growing_a_party(&game).expect("it was read to its end");
    for at in [EDGE - 8, EDGE, EDGE + 0x40] {
        assert!(!game.opens_with_a_door_at(at), "{at:#x}");
    }
    assert!(game.opens_with_a_door_at(EDGE + 4));
}

#[test]
fn words_and_map_scripts_are_kept_across_the_edge_too() {
    let says = |game: &mut Game, text: usize| {
        game.put(0x3000, &[0x0F, 0]);
        game.point(0x3002, text);
        game.put(0x3006, &[END]);
    };
    let mut into = Game::new();
    says(&mut into, FREE - 2);
    into.put(FREE - 2, &[0xBB, 0xBB, 0xBC, 0xFF]);
    assert_eq!(into.kept(0x3000), (only(FREE..FREE + 2), Ok(())));

    let mut out = ends_at_edge();
    says(&mut out, EDGE - 2);
    out.put(EDGE - 2, &[0xBB, 0xBB, 0xBC, 0xFF]);
    assert_eq!(out.kept(0x3000), (only(EDGE - 2..EDGE), Ok(())));

    // A map's own scripts, listed across the edge.
    let mut listed = Game::new();
    let table = FREE - 2;
    listed.put(table, &[3]);
    listed.point(table + 1, FREE + 0x40);
    listed.put(table + 5, &[0]);
    listed.put(FREE + 0x40, &[END]);
    listed.point(0x2008, table);
    assert!(listed.is_known());
    try_growing_a_party(&listed).expect("it was read to its end");
    assert!(!listed.opens_with_a_door_at(FREE));
    listed.put(table + 5, &[9]);
    assert!(listed.is_known());
    try_growing_a_party(&listed).expect_err("the list has no end");
    let on_its_script = listed.opens_with_a_door_at(FREE + 0x40);
    assert!(!on_its_script, "what was listed so far is still read");

    let mut with_conditions = Game::new();
    with_conditions.put(0x3000, &[2]);
    with_conditions.point(0x3001, FREE + 0x40);
    with_conditions.rom[FREE + 0x40..FREE + 0x1000].fill(1);
    with_conditions.point(0x2008, 0x3000);
    assert!(with_conditions.is_known());
    try_growing_a_party(&with_conditions).expect_err("the second list has no end");
}

#[test]
fn an_original_script_that_runs_into_empty_space_stops_nothing() {
    for bytes in [&[NOP, NOP, NOP][..], &[NOP, NOP, GOTO]] {
        let mut game = Game::with(|rom, _| {
            rom[FREE - 3..FREE].copy_from_slice(bytes);
            rom[FIRST_SCRIPT..FIRST_SCRIPT + 4]
                .copy_from_slice(&(0x0800_0000 + FREE as u32 - 3).to_le_bytes());
        });
        let (kept, read) = game.kept(FREE - 3);
        assert_eq!((kept[0].start, read), (FREE, Ok(())), "{bytes:?}");
        // Any change makes every script be read.
        game.rom[0x2021] = 0;
        assert!(game.is_known());
        try_growing_a_party(&game).expect("nothing is in the way");
    }
}

#[test]
fn a_list_on_a_script_in_use_is_refused_even_when_the_script_cant_be_read() {
    let start = FREE + 0x40;
    let unread = |bytes: &[u8]| {
        let mut game = Game::new();
        game.put(start, bytes);
        game.point(FIRST_SCRIPT, start);
        assert_eq!(game.kept(start).1, Err(Unread::Script), "{bytes:?}");
        assert!(game.is_known(), "nothing else is there: {bytes:?}");
        try_growing_a_party(&game).expect_err("its end isn't known");
        game
    };
    let at_once = unread(&[UNKNOWN]);
    assert!(!at_once.opens_with_a_door_at(start), "where it starts");
    assert!(at_once.opens_with_a_door_at(start + 8));
    assert!(at_once.opens_with_a_door_at(start - 8));

    let later = unread(&[LOCK, NOP, NOP, NOP, NOP, NOP, NOP, NOP, NOP, UNKNOWN]);
    assert!(!later.opens_with_a_door_at(start + 8), "where it got to");
    assert!(later.opens_with_a_door_at(start + 12));
}

#[test]
fn every_part_that_was_found_is_kept_when_another_cant_be_read() {
    let start = FREE + 0x40;
    let mut game = Game::new();
    // Two ways on: one can't be read, whichever comes first.
    for (first, second) in [(UNKNOWN, END), (END, UNKNOWN)] {
        game.put(start, &[0x06, 1]);
        game.point(start + 2, FREE + 0x80);
        game.goto(start + 6, FREE + 0xC0);
        game.put(FREE + 0x80, &[first]);
        game.put(FREE + 0xC0, &[second]);
        let kept = vec![
            start..start + 11,
            FREE + 0x80..FREE + 0x81,
            FREE + 0xC0..FREE + 0xC1,
        ];
        assert_eq!(game.kept(start), (kept, Err(Unread::Script)));
    }

    // Moves without an end mark are kept as far as they were read.
    let mut game = Game::new();
    game.rom[FREE + 0x100..FREE + 0x300].fill(0);
    game.put(start, &[0x4F, 1, 0]);
    game.point(start + 3, FREE + 0x100);
    game.put(start + 7, &[END]);
    let (kept, read) = game.kept(start);
    assert_eq!(kept, [start..start + 8, FREE + 0x100..FREE + 0x200]);
    assert_eq!(read, Err(Unread::Script));
}

#[test]
fn where_scripts_start_is_kept_once_there_is_too_much_to_read() {
    let end = FREE + MOST_COMMANDS + 0x1000;
    let mut game = Game::with(|rom, profile| {
        rom.resize(end, 0xFF);
        profile.free_space[0].end = end;
        profile.signatures.rom_size = end;
    });
    game.rom[FREE + 0x100..end - 0x100].fill(NOP);
    let mut walk = ScriptWalk::new(&game.rom, &game.base, &game.adapter.profile().free_space);
    assert_eq!(walk.follow(FREE + 0x100), Err(Unread::TooMany));
    assert_eq!(walk.follow(FREE + 0x40), Err(Unread::TooMany));
    assert_eq!(walk.spans.last(), Some(&(FREE + 0x40..FREE + 0x41)));

    // One that waits its turn is kept too.
    game.put(FREE + 0x80, &[0x06, 1]);
    game.point(FREE + 0x82, FREE + 0x40);
    game.goto(FREE + 0x86, FREE + 0x100);
    let (kept, read) = game.kept(FREE + 0x80);
    assert_eq!(read, Err(Unread::TooMany));
    assert_eq!(kept[0], FREE + 0x40..FREE + 0x41);
}
