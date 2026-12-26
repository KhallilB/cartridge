//! A made-up game that answers every key, so any check may play it. `play_test.s` is its source.

use crate::emulator::{
    GBA_KEY_A, GBA_KEY_B, GBA_KEY_DOWN, GBA_KEY_L, GBA_KEY_LEFT, GBA_KEY_R, GBA_KEY_RIGHT,
    GBA_KEY_SELECT, GBA_KEY_START, GBA_KEY_UP,
};
use crate::homebrew_fixture::{build_homebrew_rom, compute_header_checksum, HEADER_SIZE};

/// Our own code, so an emulator must be told that this game has a 1 Mbit flash chip and a clock.
pub const GAME_CODE: [u8; 4] = *b"CTPT";

/// Red, green and blue as the emulator draws them. Each colour marks one thing only.
pub type Rgb = [u8; 3];

pub const SQUARE_SIZE: usize = 16;
pub const SQUARE_LIT: Rgb = [255, 255, 0];
pub const SQUARE_UNLIT: Rgb = [82, 82, 82];

/// The dot's places are its top left pixel, as (x, y). The limits are places it can reach.
pub const DOT_START: (usize, usize) = (118, 48);
pub const DOT_MIN: (usize, usize) = (76, 8);
pub const DOT_MAX: (usize, usize) = (160, 88);
pub const DOT_SIZE: usize = 4;
pub const DOT_COLOUR: Rgb = [255, 255, 255];

/// Picture line through the middle of the bar. Its leftmost pixel moves right one each frame.
pub const BAR_ROW: usize = 126;
/// The bar is back where it was after this many frames.
pub const BAR_FRAMES: usize = 240;
pub const BAR_COLOUR: Rgb = [0, 255, 255];

/// Picture line through the counter's blocks, one for each press of Start, shown with Select.
pub const COUNTER_ROW: usize = 138;
/// The counter stops here, where its row is full.
pub const COUNTER_MAX: usize = 60;
pub const COUNTER_COLOUR: Rgb = [0, 255, 0];

/// Picture line through the clock's blocks, one for each second past the minute.
pub const CLOCK_ROW: usize = 150;
pub const CLOCK_COLOUR: Rgb = [255, 0, 255];

/// Pixels from the left of one block to the left of the next, in both rows of blocks.
pub const BLOCK_SPACING: usize = 4;

// The words of play_test.s from 0xC0 on. The source is the readable form.
const PROGRAM: [u32; 270] = [
    0xEA000006, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000,
    0xE3A05301, 0xE2851C02, 0xE59F03CC, 0xE1C100B4, 0xE59F03C8, 0xE1C500B0, 0xE3A00080, 0xE1C508B4,
    0xE59F03BC, 0xE1C508B0, 0xE3A00002, 0xE1C508B2, 0xE3A0004C, 0xE3A01008, 0xE3A02058, 0xE3A03054,
    0xE59F43A0, 0xE1A0E00F, 0xEA00007B, 0xE3A0040E, 0xE5D0B000, 0xE35B003C, 0x83A0B000, 0xE3A06000,
    0xE3A08076, 0xE3A09030, 0xE3A0A0EF, 0xE1D500B6, 0xE35000A0, 0x2AFFFFFC, 0xE1D500B6, 0xE35000A0,
    0x3AFFFFFC, 0xE2850C01, 0xE1D003B0, 0xE1E00000, 0xE1A07B00, 0xE1A07B27, 0xE59F4348, 0xE1A0E00F,
    0xEA000061, 0xE3170010, 0x12888001, 0xE3170020, 0x12488001, 0xE358004C, 0x33A0804C, 0xE35800A0,
    0x83A080A0, 0xE3170080, 0x12899001, 0xE3170040, 0x12499001, 0xE3590008, 0x33A09008, 0xE3590058,
    0x83A09058, 0xE59F4300, 0xE1A0E00F, 0xEA00004E, 0xE92D00C0, 0xE28F6F46, 0xE4D60001, 0xE3500000,
    0x0A000008, 0xE4D61001, 0xE3A02010, 0xE3A03010, 0xE1B070A7, 0x259F42D4, 0x359F42D4, 0xE1A0E00F,
    0xEA000045, 0xEAFFFFF3, 0xE8BD00C0, 0xE1A0000A, 0xE3A0107A, 0xE3A02001, 0xE3A03008, 0xE3A04000,
    0xE1A0E00F, 0xEA00003C, 0xE28AA001, 0xE35A00F0, 0x03A0A000, 0xE1A0000A, 0xE3A0107A, 0xE26A20F0,
    0xE3520004, 0x83A02004, 0xE3A03008, 0xE59F4284, 0xE1A0E00F, 0xEA000030, 0xE1A0E00F, 0xEA00004F,
    0xE3A01092, 0xE59F4270, 0xE1A0E00F, 0xEA000038, 0xE1C70006, 0xE3100008, 0x0A000001, 0xE35B003C,
    0x328BB001, 0xE2170004, 0x11A0000B, 0xE3A01086, 0xE3A04E3E, 0xE1A0E00F, 0xEA00002D, 0xE0270006,
    0xE3100001, 0x0A000004, 0xE2171001, 0x159F122C, 0xE1C516B2, 0x159F1228, 0x11C516B4, 0xE3100002,
    0x0A000004, 0xE2171002, 0x159F1210, 0xE1C516B8, 0x159F1210, 0x11C516BC, 0xE1C70006, 0xE3100008,
    0x0A000001, 0xE1A0E00F, 0xEA000055, 0xE1A06007, 0xEAFFFF95, 0x40B42CD4, 0x6484645C, 0x380C3834,
    0x4C202420, 0x080808D8, 0x00000000, 0xE1A00008, 0xE1A01009, 0xE3A02004, 0xE3A03004, 0xE3A0C403,
    0xE1CC40B0, 0xE0611201, 0xE0800201, 0xE3A01406, 0xE0810080, 0xE3822481, 0xE585C0D4, 0xE58500D8,
    0xE58520DC, 0xE2800E1E, 0xE2533001, 0x1AFFFFF9, 0xE12FFF1E, 0xE92D40D0, 0xE1A06000, 0xE1A07001,
    0xE3A00000, 0xE3A020F0, 0xE3A03008, 0xE3A04000, 0xE1A0E00F, 0xEAFFFFE8, 0xE59D4000, 0xE2566001,
    0x48BD80D0, 0xE1A00106, 0xE1A01007, 0xE3A02003, 0xE3A03008, 0xE1A0E00F, 0xEAFFFFDF, 0xEAFFFFF6,
    0xE59F3144, 0xE3A01001, 0xE1C310B4, 0xE3A01007, 0xE1C310B2, 0xE3A01001, 0xE1C310B0, 0xE3A01005,
    0xE1C310B0, 0xE3A020E6, 0xE3A0C008, 0xE2021001, 0xE1A01081, 0xE3811004, 0xE1C310B0, 0xE3811001,
    0xE1C310B0, 0xE1A020A2, 0xE25CC001, 0x1AFFFFF6, 0xE3A01005, 0xE1C310B2, 0xE3A0C018, 0xE3A01004,
    0xE1C310B0, 0xE3A01005, 0xE1C310B0, 0xE1D310B0, 0xE1A020A2, 0xE3110002, 0x13822102, 0xE25CC001,
    0x1AFFFFF5, 0xE3A01001, 0xE1C310B0, 0xE1A00E22, 0xE1A01202, 0xE0800100, 0xE1A00080, 0xE0800E21,
    0xE12FFF1E, 0xE52DE004, 0xE59F10A0, 0xE3A00080, 0xE1A0E00F, 0xEA000010, 0xE3A0140E, 0xE3A00030,
    0xE1A0E00F, 0xEA00000C, 0xE5D10000, 0xE35000FF, 0x1AFFFFFC, 0xE59F1074, 0xE3A000A0, 0xE1A0E00F,
    0xEA000005, 0xE3A0140E, 0xE5C1B000, 0xE5D10000, 0xE150000B, 0x1AFFFFFC, 0xE49DF004, 0xE59F204C,
    0xE3A030AA, 0xE5C23000, 0xE59F2044, 0xE3A03055, 0xE5C23000, 0xE5C10000, 0xE12FFF1E, 0x00004317,
    0x00000403, 0x00003377, 0x00000C63, 0x00007FFF, 0x000003FF, 0x0000294A, 0x00007FE0, 0x00007C1F,
    0x0000F080, 0x000086D6, 0x0000876B, 0x080000C4, 0x0E005555, 0x0E002AAA,
];

/// mGBA takes any size but a power of two for a bad copy.
const GAME_SIZE: usize = 2048;

pub fn build_play_test_game() -> Vec<u8> {
    let mut game = build_homebrew_rom();
    game.truncate(HEADER_SIZE);
    game[0xA0..0xAC].copy_from_slice(b"MADE UP GAME");
    game[0xAC..0xB0].copy_from_slice(&GAME_CODE);
    game[0xBD] = compute_header_checksum(&game);
    game.extend(PROGRAM.iter().flat_map(|word| word.to_le_bytes()));
    game.resize(GAME_SIZE, 0);
    game
}

/// Where to look for a `GBA_KEY_*` bit's square, as (x, y). It is lit while the key is held.
pub fn square_centre(key: u16) -> (usize, usize) {
    let (left, top) = match key {
        GBA_KEY_A => (212, 44),
        GBA_KEY_B => (180, 64),
        GBA_KEY_SELECT => (92, 100),
        GBA_KEY_START => (132, 100),
        GBA_KEY_RIGHT => (52, 56),
        GBA_KEY_LEFT => (12, 56),
        GBA_KEY_UP => (32, 36),
        GBA_KEY_DOWN => (32, 76),
        GBA_KEY_R => (216, 8),
        GBA_KEY_L => (8, 8),
        _ => panic!("{key:#x} is not one key"),
    };
    (left + SQUARE_SIZE / 2, top + SQUARE_SIZE / 2)
}
