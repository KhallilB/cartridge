use std::fmt;

pub const GBA_WIDTH: usize = 240;
pub const GBA_HEIGHT: usize = 160;
pub const FRAME_PIXELS: usize = GBA_WIDTH * GBA_HEIGHT;
pub const FRAME_RGBA_BYTES: usize = FRAME_PIXELS * 4;

// Standard GBA KEYINPUT bit positions (active-high mask passed to set_keys).
pub const GBA_KEY_A: u16 = 1 << 0;
pub const GBA_KEY_B: u16 = 1 << 1;
pub const GBA_KEY_SELECT: u16 = 1 << 2;
pub const GBA_KEY_START: u16 = 1 << 3;
pub const GBA_KEY_RIGHT: u16 = 1 << 4;
pub const GBA_KEY_LEFT: u16 = 1 << 5;
pub const GBA_KEY_UP: u16 = 1 << 6;
pub const GBA_KEY_DOWN: u16 = 1 << 7;
pub const GBA_KEY_R: u16 = 1 << 8;
pub const GBA_KEY_L: u16 = 1 << 9;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmulatorError {
    InitFailed(&'static str),
    InvalidRom(&'static str),
    RomNotLoaded,
    BufferTooSmall { expected: usize, actual: usize },
}

impl fmt::Display for EmulatorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InitFailed(msg) => write!(f, "emulator initialization failed: {msg}"),
            Self::InvalidRom(msg) => write!(f, "invalid ROM: {msg}"),
            Self::RomNotLoaded => write!(f, "no ROM loaded"),
            Self::BufferTooSmall { expected, actual } => {
                write!(
                    f,
                    "frame buffer too small: need {expected} bytes, got {actual}"
                )
            }
        }
    }
}

impl std::error::Error for EmulatorError {}

/// Swappable backend interface isolating C FFI (or an out-of-process worker) from the runtime.
pub trait EmulatorCore: Send {
    fn load_rom(&mut self, rom_bytes: &[u8]) -> Result<(), EmulatorError>;
    fn step_frame(&mut self) -> Result<(), EmulatorError>;
    fn set_keys(&mut self, keys: u16);
    fn read_frame_rgba(&self, out: &mut [u8]) -> Result<usize, EmulatorError>;
    fn sample_rate(&self) -> u32;
    fn drain_audio(&mut self, out: &mut [i16]) -> usize;
}
