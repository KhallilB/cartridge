use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RomHeader {
    pub platform_id: String,
    pub title: String,
    pub game_code: String,
    pub maker_code: String,
    pub version: u8,
    pub header_checksum_valid: bool,
    pub rom_size: usize,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByteDiffHunk {
    pub offset: usize,
    pub base_bytes: Vec<u8>,
    pub new_bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlatformError {
    TruncatedRom {
        expected_min: usize,
        actual: usize,
    },
    InvalidHeaderChecksum {
        expected: u8,
        actual: u8,
    },
    OutOfBounds {
        offset: usize,
        len: usize,
        rom_len: usize,
    },
    UnsupportedPlatform(String),
}

impl fmt::Display for PlatformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TruncatedRom {
                expected_min,
                actual,
            } => write!(
                f,
                "truncated ROM: expected at least {expected_min} bytes, got {actual}"
            ),
            Self::InvalidHeaderChecksum { expected, actual } => write!(
                f,
                "invalid header checksum: expected 0x{expected:02X}, got 0x{actual:02X}"
            ),
            Self::OutOfBounds {
                offset,
                len,
                rom_len,
            } => write!(
                f,
                "read out of bounds: offset 0x{offset:X} + {len} exceeds ROM size {rom_len}"
            ),
            Self::UnsupportedPlatform(id) => write!(f, "unsupported platform: {id}"),
        }
    }
}

impl std::error::Error for PlatformError {}

/// Layer 1 contract: hardware-level ROM probing, bounded reads, and byte diffs.
pub trait PlatformAdapter: Send + Sync {
    fn probe_header(&self, rom: &[u8]) -> Result<RomHeader, PlatformError>;
    fn read_region(&self, rom: &[u8], offset: usize, len: usize) -> Result<Vec<u8>, PlatformError>;
    fn diff(&self, base: &[u8], modified: &[u8]) -> Result<Vec<ByteDiffHunk>, PlatformError>;
}
