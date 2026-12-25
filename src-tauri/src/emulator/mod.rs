pub mod audio;
pub mod core;
pub mod mgba_ffi;
pub mod moment;
#[cfg(test)]
mod moment_tests;
#[cfg(test)]
mod play_test_game_tests;
pub mod service;
#[cfg(test)]
mod sound_tests;
#[cfg(any(test, feature = "made-up-games"))]
pub mod test_rom;

pub use core::{
    CoreState, EmulatorCore, EmulatorError, FRAME_PIXELS, FRAME_RGBA_BYTES, GBA_HEIGHT, GBA_KEY_A,
    GBA_KEY_B, GBA_KEY_DOWN, GBA_KEY_L, GBA_KEY_LEFT, GBA_KEY_R, GBA_KEY_RIGHT, GBA_KEY_SELECT,
    GBA_KEY_START, GBA_KEY_UP, GBA_WIDTH,
};
pub use mgba_ffi::MgbaCore;
