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
    InvalidAddress { address: u32, len: usize },
    StateRejected,
    SaveRejected,
}

impl fmt::Display for EmulatorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InitFailed(msg) => write!(f, "emulator initialization failed: {msg}"),
            Self::InvalidRom(msg) => write!(f, "the game can't be loaded: {msg}"),
            Self::RomNotLoaded => write!(f, "no game is loaded"),
            Self::BufferTooSmall { expected, actual } => {
                write!(
                    f,
                    "frame buffer too small: need {expected} bytes, got {actual}"
                )
            }
            Self::InvalidAddress { address, len } => {
                write!(f, "0x{address:08X}+{len} is outside GBA work RAM")
            }
            Self::StateRejected => f.write_str("core rejected the save state"),
            Self::SaveRejected => f.write_str("core rejected the battery save"),
        }
    }
}

impl std::error::Error for EmulatorError {}

/// Opaque core snapshot; `u64` words keep it aligned for the C struct it mirrors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreState(pub(super) Vec<u64>);

impl CoreState {
    /// As a [`Moment`](super::moment::Moment) keeps it. A part of a word is refused, not filled in.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, EmulatorError> {
        let (words, []) = bytes.as_chunks() else {
            return Err(EmulatorError::StateRejected);
        };
        Ok(Self(
            words.iter().map(|word| u64::from_ne_bytes(*word)).collect(),
        ))
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.0.iter().flat_map(|word| word.to_ne_bytes()).collect()
    }
}

/// Swappable backend interface isolating C FFI (or an out-of-process worker) from the runtime.
pub trait EmulatorCore: Send {
    fn load_rom(&mut self, rom_bytes: &[u8]) -> Result<(), EmulatorError>;
    fn step_frame(&mut self) -> Result<(), EmulatorError>;
    fn set_keys(&mut self, keys: u16);
    fn read_frame_rgba(&self, out: &mut [u8]) -> Result<usize, EmulatorError>;
    fn sample_rate(&self) -> u32;
    fn drain_audio(&mut self, out: &mut [i16]) -> usize;
    /// Identifies the build whose save-state layout [`Self::save_state`] emits.
    fn core_version(&self) -> String;
    fn save_state(&mut self) -> Result<CoreState, EmulatorError>;
    fn load_state(&mut self, state: &CoreState) -> Result<(), EmulatorError>;
    /// Battery-backed cartridge save, or `None` with neither a detected chip nor an installed save.
    fn battery_save(&mut self) -> Option<Vec<u8>>;
    /// Installs a battery save and resets, so the game boots with it present.
    fn load_battery_save(&mut self, save: &[u8]) -> Result<(), EmulatorError>;
    /// Returns to `state` with exactly `save` on the cartridge. Unlike [`Self::load_state`], this
    /// discards anything the game has saved since.
    fn rewind(&mut self, state: &CoreState, save: Option<&[u8]>) -> Result<(), EmulatorError>;
    /// Copies EWRAM or IWRAM only; other regions have read side effects.
    fn read_work_ram(&mut self, address: u32, out: &mut [u8]) -> Result<(), EmulatorError>;
}
