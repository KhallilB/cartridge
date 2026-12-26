//! A game stopped mid-step, as bytes the desktop and the iPhone write the same way.

use std::fmt;

use crate::emulator::mgba_ffi::state_version;

const MAGIC: &[u8; 8] = b"CRTMOMT1";
/// The mGBA commit named in `third_party/mgba-build.txt`.
const MGBA_COMMIT: [u8; 20] = commit_bytes(env!("MGBA_COMMIT"));
/// Twice the largest save chip, which leaves room for the clock mGBA adds after it.
pub const MAX_SAVE_BYTES: usize = 256 * 1024;
pub const MAX_STATE_BYTES: usize = 1024 * 1024;

/// A running game: its save, and the emulator's state on top of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moment {
    pub game_sha256: [u8; 32],
    pub mgba_commit: [u8; 20],
    pub state_version: u32,
    /// Empty when the game has no save.
    pub save: Vec<u8>,
    pub state: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MomentError {
    NotAMoment,
    Truncated,
    TooLarge,
    OtherGame,
    OtherEmulator,
}

impl fmt::Display for MomentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotAMoment => "this isn't a saved moment",
            Self::Truncated => "the end of this moment is missing",
            Self::TooLarge => "this moment is too large",
            Self::OtherGame => "this moment is from another game",
            Self::OtherEmulator => "this moment is from another version of the emulator",
        })
    }
}

impl std::error::Error for MomentError {}

impl Moment {
    /// A moment this app's emulator can go on from.
    pub fn new(game_sha256: [u8; 32], save: Vec<u8>, state: Vec<u8>) -> Self {
        Self {
            game_sha256,
            mgba_commit: MGBA_COMMIT,
            state_version: state_version(),
            save,
            state,
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let numbers = [
            self.state_version,
            self.save.len() as u32,
            self.state.len() as u32,
        ];
        [
            MAGIC.as_slice(),
            &self.game_sha256,
            &self.mgba_commit,
            numbers.map(u32::to_le_bytes).as_flattened(),
            &self.save,
            &self.state,
        ]
        .concat()
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, MomentError> {
        let rest = bytes.strip_prefix(MAGIC).ok_or(MomentError::NotAMoment)?;
        let (game_sha256, rest) = take(rest)?;
        let (mgba_commit, rest) = take(rest)?;
        let (state_version, rest) = take_number(rest)?;
        let (save_len, rest) = take_number(rest)?;
        let (state_len, rest) = take_number(rest)?;
        let (save_len, state_len) = (save_len as usize, state_len as usize);
        if save_len > MAX_SAVE_BYTES || state_len > MAX_STATE_BYTES {
            return Err(MomentError::TooLarge);
        }
        let (save, state) = rest
            .split_at_checked(save_len)
            .ok_or(MomentError::Truncated)?;
        if state.len() < state_len {
            return Err(MomentError::Truncated);
        }
        if state_len == 0 || state.len() > state_len {
            return Err(MomentError::NotAMoment);
        }
        Ok(Self {
            game_sha256,
            mgba_commit,
            state_version,
            save: save.to_vec(),
            state: state.to_vec(),
        })
    }

    /// Whether this app's emulator can go on from here with the game that has this SHA-256.
    pub fn fits(&self, game_sha256: &[u8; 32]) -> Result<(), MomentError> {
        if self.game_sha256 != *game_sha256 {
            return Err(MomentError::OtherGame);
        }
        if self.mgba_commit != MGBA_COMMIT || self.state_version != state_version() {
            return Err(MomentError::OtherEmulator);
        }
        Ok(())
    }
}

fn take<const N: usize>(bytes: &[u8]) -> Result<([u8; N], &[u8]), MomentError> {
    let (taken, rest) = bytes.split_first_chunk().ok_or(MomentError::Truncated)?;
    Ok((*taken, rest))
}

fn take_number(bytes: &[u8]) -> Result<(u32, &[u8]), MomentError> {
    let (taken, rest) = take(bytes)?;
    Ok((u32::from_le_bytes(taken), rest))
}

/// `build.rs` refuses a commit that isn't 40 lowercase hex digits.
const fn commit_bytes(hex: &str) -> [u8; 20] {
    const fn digit(letter: u8) -> u8 {
        if letter.is_ascii_digit() {
            letter - b'0'
        } else {
            letter - b'a' + 10
        }
    }
    let hex = hex.as_bytes();
    let mut bytes = [0; 20];
    let mut i = 0;
    while i < bytes.len() {
        bytes[i] = digit(hex[2 * i]) << 4 | digit(hex[2 * i + 1]);
        i += 1;
    }
    bytes
}
