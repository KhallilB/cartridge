use std::io::Write;
use std::process::{Command, Output};

use crate::emulator::{
    EmulatorCore, MgbaCore, FRAME_RGBA_BYTES, GBA_HEIGHT, GBA_KEY_A, GBA_KEY_B, GBA_KEY_DOWN,
    GBA_KEY_L, GBA_KEY_LEFT, GBA_KEY_R, GBA_KEY_RIGHT, GBA_KEY_SELECT, GBA_KEY_START, GBA_KEY_UP,
    GBA_WIDTH,
};
use crate::homebrew_fixture::HEADER_SIZE;
use crate::play_test_fixture::{
    build_play_test_game, square_centre, Rgb, BAR_COLOUR, BAR_FRAMES, BAR_ROW, BLOCK_SPACING,
    CLOCK_COLOUR, CLOCK_ROW, COUNTER_COLOUR, COUNTER_MAX, COUNTER_ROW, DOT_COLOUR, DOT_MAX,
    DOT_MIN, DOT_SIZE, DOT_START, GAME_CODE, SQUARE_LIT, SQUARE_SIZE, SQUARE_UNLIT,
};

const SAMPLE_RATE: u32 = 44_100;
/// A whole minute in every time zone, so the clock row starts empty wherever the test runs.
const WHOLE_MINUTE: i64 = 1_767_225_600;
const TEN_KEYS: [u16; 10] = [
    GBA_KEY_A,
    GBA_KEY_B,
    GBA_KEY_SELECT,
    GBA_KEY_START,
    GBA_KEY_RIGHT,
    GBA_KEY_LEFT,
    GBA_KEY_UP,
    GBA_KEY_DOWN,
    GBA_KEY_R,
    GBA_KEY_L,
];

struct Player {
    core: MgbaCore,
}

impl Player {
    fn new() -> Self {
        let mut core = MgbaCore::new(SAMPLE_RATE).expect("create MgbaCore");
        core.fit_save_chip_and_clock(GAME_CODE);
        core.load_rom(&build_play_test_game()).expect("load game");
        let mut player = Self { core };
        player.wait_for_first_picture();
        player
    }

    /// The game starts partway through the first frame, so the second is its first whole picture.
    fn wait_for_first_picture(&mut self) {
        self.hold(0, 2);
    }

    fn hold(&mut self, keys: u16, frames: usize) {
        self.core.set_keys(keys);
        for _ in 0..frames {
            self.core.step_frame().expect("step frame");
        }
    }

    fn picture(&self) -> Picture {
        let mut rgba = vec![0; FRAME_RGBA_BYTES];
        self.core.read_frame_rgba(&mut rgba).expect("read frame");
        Picture(rgba)
    }

    fn install_save(&mut self, save: &[u8]) {
        self.core.load_battery_save(save).expect("install save");
        self.wait_for_first_picture();
    }

    /// Left-channel sound while `keys` are held, once the change to them has settled.
    fn listen(&mut self, keys: u16) -> Vec<i16> {
        self.hold(keys, 10);
        self.drain();
        let mut heard = Vec::new();
        for _ in 0..60 {
            self.hold(keys, 1);
            heard.extend(self.drain().iter().step_by(2));
        }
        heard
    }

    fn drain(&mut self) -> Vec<i16> {
        let mut samples = [0; 4096];
        let mut heard = Vec::new();
        loop {
            match self.core.drain_audio(&mut samples) {
                0 => return heard,
                n => heard.extend(&samples[..n]),
            }
        }
    }
}

#[derive(PartialEq)]
struct Picture(Vec<u8>);

impl Picture {
    fn at(&self, (x, y): (usize, usize)) -> Rgb {
        let start = (y * GBA_WIDTH + x) * 4;
        [self.0[start], self.0[start + 1], self.0[start + 2]]
    }

    fn lit_keys(&self) -> u16 {
        TEN_KEYS
            .into_iter()
            .filter(|&key| match self.square(square_centre(key)) {
                SQUARE_LIT => true,
                SQUARE_UNLIT => false,
                other => panic!("key {key:#x} has a square coloured {other:?}"),
            })
            .fold(0, |lit, key| lit | key)
    }

    /// The colour of a whole square, from its corners and centre.
    fn square(&self, (x, y): (usize, usize)) -> Rgb {
        let half = SQUARE_SIZE / 2;
        let colour = self.at((x, y));
        for x in [x - half, x + half - 1] {
            for y in [y - half, y + half - 1] {
                assert_eq!(self.at((x, y)), colour, "a square's corner at {x}, {y}");
            }
        }
        colour
    }

    fn dot(&self) -> (usize, usize) {
        let pixels: Vec<_> = (0..GBA_HEIGHT)
            .flat_map(|y| (0..GBA_WIDTH).map(move |x| (x, y)))
            .filter(|&place| self.at(place) == DOT_COLOUR)
            .collect();
        let &(x, y) = pixels.first().expect("a dot");
        let whole: Vec<_> = (y..y + DOT_SIZE)
            .flat_map(|y| (x..x + DOT_SIZE).map(move |x| (x, y)))
            .collect();
        assert_eq!(pixels, whole, "one whole dot and nothing left behind");
        (x, y)
    }

    fn bar(&self) -> usize {
        (0..GBA_WIDTH)
            .find(|&x| self.at((x, BAR_ROW)) == BAR_COLOUR)
            .expect("a bar")
    }

    fn blocks(&self, row: usize, colour: Rgb) -> usize {
        let lit: Vec<_> = (0..GBA_WIDTH / BLOCK_SPACING)
            .map(|block| self.at((block * BLOCK_SPACING, row)) == colour)
            .collect();
        let count = lit.iter().filter(|&&lit| lit).count();
        assert!(lit[..count].iter().all(|&lit| lit), "blocks fill from left");
        count
    }

    fn counter(&self) -> usize {
        self.blocks(COUNTER_ROW, COUNTER_COLOUR)
    }

    fn clock(&self) -> usize {
        self.blocks(CLOCK_ROW, CLOCK_COLOUR)
    }
}

#[test]
fn each_key_lights_only_its_own_square() {
    let mut player = Player::new();
    assert_eq!(player.picture().lit_keys(), 0);
    for key in TEN_KEYS {
        player.hold(key, 1);
        assert_eq!(player.picture().lit_keys(), key);
        player.hold(0, 1);
        assert_eq!(player.picture().lit_keys(), 0, "after letting go");
    }
    let all = TEN_KEYS.into_iter().fold(0, |keys, key| keys | key);
    player.hold(all, 1);
    assert_eq!(player.picture().lit_keys(), all);
}

#[test]
fn the_dot_moves_one_pixel_a_frame_and_stops_at_the_edges() {
    let (x, y) = DOT_START;
    for (key, ten_frames_on, edge) in [
        (GBA_KEY_RIGHT, (x + 10, y), (DOT_MAX.0, y)),
        (GBA_KEY_LEFT, (x - 10, y), (DOT_MIN.0, y)),
        (GBA_KEY_DOWN, (x, y + 10), (x, DOT_MAX.1)),
        (GBA_KEY_UP, (x, y - 10), (x, DOT_MIN.1)),
    ] {
        let mut player = Player::new();
        assert_eq!(player.picture().dot(), DOT_START);
        player.hold(key, 10);
        assert_eq!(player.picture().dot(), ten_frames_on);
        player.hold(0, 5);
        assert_eq!(player.picture().dot(), ten_frames_on, "after letting go");
        player.hold(key, GBA_WIDTH);
        assert_eq!(player.picture().dot(), edge);
    }
}

#[test]
fn the_bar_is_in_a_new_place_on_every_frame_of_a_crossing() {
    let mut player = Player::new();
    let start = player.picture().bar();
    for frame in 1..=BAR_FRAMES {
        player.hold(0, 1);
        assert_eq!(player.picture().bar(), (start + frame) % BAR_FRAMES);
    }
}

#[test]
fn a_still_picture_never_flickers() {
    let mut player = Player::new();
    // Everything drawn at once: ten lit squares, a full counter and a nearly full clock.
    for _ in 0..COUNTER_MAX {
        player.hold(GBA_KEY_START, 1);
        player.hold(0, 1);
    }
    let save = player.core.battery_save().expect("save");
    player.core.pin_clock(WHOLE_MINUTE + 59);
    player.install_save(&save);

    let still = |player: &mut Player| {
        player.hold(TEN_KEYS.into_iter().fold(0, |keys, key| keys | key), 1);
        let Picture(mut rgba) = player.picture();
        let bar = (BAR_ROW - 4) * GBA_WIDTH * 4..(BAR_ROW + 4) * GBA_WIDTH * 4;
        rgba[bar].fill(0);
        Picture(rgba)
    };
    let first = still(&mut player);
    assert_eq!((first.counter(), first.clock()), (COUNTER_MAX, 59));
    for frame in 0..40 {
        assert!(still(&mut player) == first, "frame {frame} differs");
    }
}

#[test]
fn start_counts_once_a_press_and_the_count_is_still_there_in_a_new_core() {
    let mut player = Player::new();
    player.hold(GBA_KEY_SELECT, 1);
    assert_eq!(player.picture().counter(), 0, "an empty save chip");
    for _ in 0..3 {
        player.hold(GBA_KEY_START, 7);
        player.hold(0, 2);
    }
    assert_eq!(player.picture().counter(), 0, "hidden without Select");
    player.hold(GBA_KEY_SELECT, 1);
    assert_eq!(player.picture().counter(), 3);

    let save = player.core.battery_save().expect("save");
    let mut later = Player::new();
    later.install_save(&save);
    later.hold(GBA_KEY_SELECT, 1);
    assert_eq!(later.picture().counter(), 3);
    later.hold(GBA_KEY_SELECT | GBA_KEY_START, 1);
    assert_eq!(later.picture().counter(), 4);
}

#[test]
fn the_counter_stops_when_its_row_is_full() {
    let mut player = Player::new();
    for _ in 0..COUNTER_MAX + 2 {
        player.hold(GBA_KEY_START, 1);
        player.hold(0, 1);
    }
    player.hold(GBA_KEY_SELECT, 1);
    assert_eq!(player.picture().counter(), COUNTER_MAX);
}

/// Waves a second, counted where the sound rises through its middle.
fn pitch(sound: &[i16]) -> f64 {
    let (low, high) = (sound.iter().min(), sound.iter().max());
    let (low, high) = (*low.expect("sound"), *high.expect("sound"));
    assert!(high - low > 1_000, "too quiet: {low} to {high}");
    let middle = low + (high - low) / 2;
    let waves = sound
        .windows(2)
        .filter(|pair| pair[0] < middle && pair[1] >= middle)
        .count();
    waves as f64 * f64::from(SAMPLE_RATE) / sound.len() as f64
}

#[test]
fn a_and_b_each_play_their_own_note_and_no_key_is_silent() {
    let mut player = Player::new();
    let silent = |sound: Vec<i16>| !sound.is_empty() && sound.iter().all(|&sample| sample == 0);
    assert!(silent(player.listen(0)), "before any key");
    let a = pitch(&player.listen(GBA_KEY_A));
    assert!((a - 440.0).abs() < 3.0, "A played {a} Hz");
    let b = pitch(&player.listen(GBA_KEY_B));
    assert!((b - 880.0).abs() < 3.0, "B played {b} Hz");
    assert!(silent(player.listen(0)), "after letting go");
}

#[test]
fn the_clock_row_shows_the_pinned_second_and_keeps_it_across_a_restart() {
    for second in [0, 1, 9, 10, 58, 59] {
        let mut player = Player::new();
        player.core.pin_clock(WHOLE_MINUTE + second as i64);
        player.hold(0, 1);
        assert_eq!(player.picture().clock(), second);

        let save = player.core.battery_save().expect("save");
        player.install_save(&save);
        assert_eq!(player.picture().clock(), second, "after a restart");
    }
}

#[test]
fn the_clock_runs_on_by_a_block_for_each_second_played() {
    let mut player = Player::new();
    player.core.pin_clock(WHOLE_MINUTE);
    for seconds in 0..4 {
        // Halfway through a second, so its exact length in frames doesn't matter.
        player.hold(0, 30);
        assert_eq!(player.picture().clock(), seconds);
        player.hold(0, 30);
    }
}

fn assemble(source: &str, object: &str) -> std::io::Result<Output> {
    Command::new("clang")
        .args(["-target", "armv4t-none-eabi", "-x", "assembler", "-c"])
        .args([source, "-o", object])
        .output()
}

/// The code section of a 32-bit ELF object file.
fn code_section(object: &[u8]) -> &[u8] {
    let word = |at: usize| {
        let bytes = object[at..at + 4].try_into().expect("four bytes");
        u32::from_le_bytes(bytes) as usize
    };
    const HOLDS_BYTES: usize = 1;
    const RUNNABLE: usize = 4;
    (word(32)..object.len())
        .step_by(40)
        .find(|&at| word(at + 4) == HOLDS_BYTES && word(at + 8) & RUNNABLE != 0)
        .map(|at| &object[word(at + 16)..word(at + 16) + word(at + 20)])
        .expect("a code section")
}

/// `code` as `PROGRAM` is written in mod.rs, without the zeros that fill up the game.
fn program(code: &[u8]) -> String {
    let words: Vec<_> = code.as_chunks::<4>().0.iter().collect();
    let used = words.iter().rposition(|&word| *word != [0; 4]);
    let words = &words[..used.map_or(0, |last| last + 1)];
    let list: String = words
        .iter()
        .map(|&word| format!("{:#010X}, ", u32::from_le_bytes(*word)))
        .collect();
    format!("const PROGRAM: [u32; {}] = [{list}];", words.len())
}

#[test]
fn the_committed_words_match_the_source() {
    let dir = std::env::temp_dir().join(format!("cartridge-play-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create folder");
    let empty = dir.join("empty.s").display().to_string();
    let object = dir.join("game.o").display().to_string();
    std::fs::write(&empty, "").expect("write empty source");
    if !assemble(&empty, &object).is_ok_and(|out| out.status.success()) {
        let _ = std::fs::remove_dir_all(&dir);
        let ci_has_clang = cfg!(target_os = "linux") && std::env::var_os("CI").is_some();
        assert!(!ci_has_clang, "clang can't build for armv4t here");
        // Written directly, because the test runner hides what a passing test prints.
        let _ = writeln!(
            std::io::stderr(),
            "SKIPPED the_committed_words_match_the_source: no clang here can build for armv4t"
        );
        return;
    }
    let source = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../fixtures/play_test/play_test.s"
    );
    let built = assemble(source, &object).expect("run clang");
    let object = std::fs::read(&object);
    let _ = std::fs::remove_dir_all(&dir);
    let errors = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{errors}");

    let object = object.expect("read object");
    let (source_header, source_code) = code_section(&object).split_at(HEADER_SIZE);
    let game = build_play_test_game();
    assert_eq!(source_header, &game[..HEADER_SIZE], "the headers differ");
    assert!(
        source_code == &game[HEADER_SIZE..],
        "play_test.s has changed. Put this in fixtures/play_test/mod.rs, then run cargo fmt:\n{}",
        program(source_code)
    );
}
