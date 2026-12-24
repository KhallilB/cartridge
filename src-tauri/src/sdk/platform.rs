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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundedDiff {
    pub hunks: Vec<ByteDiffHunk>,
    pub total_hunks: usize,
    pub truncated: bool,
    pub next_offset: Option<usize>,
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
                "This isn't a whole game file: it has {actual} bytes and needs at least {expected_min}"
            ),
            Self::InvalidHeaderChecksum { expected, actual } => write!(
                f,
                "This isn't a Game Boy Advance game, or the file is damaged (header check 0x{actual:02X}, expected 0x{expected:02X})"
            ),
            Self::OutOfBounds {
                offset,
                len,
                rom_len,
            } => write!(
                f,
                "This goes past the end of the game file ({len} bytes at 0x{offset:X}, in a file of {rom_len})"
            ),
            Self::UnsupportedPlatform(id) => write!(f, "Cartridge can't open games for '{id}'"),
        }
    }
}

impl std::error::Error for PlatformError {}

/// Layer 1 contract: hardware-level ROM probing, bounded reads, and byte diffs.
pub trait PlatformAdapter: Send + Sync {
    fn probe_header(&self, rom: &[u8]) -> Result<RomHeader, PlatformError>;
    fn read_region(&self, rom: &[u8], offset: usize, len: usize) -> Result<Vec<u8>, PlatformError>;
    fn diff(&self, base: &[u8], modified: &[u8]) -> Result<Vec<ByteDiffHunk>, PlatformError>;

    /// Streaming bounded diff; adapters should override to avoid materializing omitted hunks.
    fn diff_bounded(
        &self,
        base: &[u8],
        modified: &[u8],
        start_offset: usize,
        max_hunks: usize,
        max_bytes: usize,
    ) -> Result<BoundedDiff, PlatformError> {
        let all = self.diff(base, modified)?;
        let total_hunks = all.len();
        let mut hunks = Vec::new();
        let mut used_bytes = 0usize;
        for hunk in all {
            let run_end = hunk
                .offset
                .saturating_add(hunk.base_bytes.len().max(hunk.new_bytes.len()));
            if run_end <= start_offset {
                continue;
            }
            let mut rel = start_offset.saturating_sub(hunk.offset);
            let max_len = hunk.base_bytes.len().max(hunk.new_bytes.len());
            while rel < max_len {
                if hunks.len() >= max_hunks {
                    return Ok(BoundedDiff {
                        hunks,
                        total_hunks,
                        truncated: true,
                        next_offset: Some(hunk.offset.saturating_add(rel)),
                    });
                }
                let rem_budget = max_bytes.saturating_sub(used_bytes);
                let rem_base = hunk.base_bytes.len().saturating_sub(rel);
                let rem_mod = hunk.new_bytes.len().saturating_sub(rel);
                let (take, cost) = if rem_base > 0 && rem_mod > 0 {
                    let take = rem_base.min(rem_mod).min(rem_budget / 2);
                    (take, take.saturating_mul(2))
                } else {
                    let take = rem_base.max(rem_mod).min(rem_budget);
                    (take, take)
                };
                if take == 0 {
                    let next_offset = if hunks.is_empty() {
                        None
                    } else {
                        Some(hunk.offset.saturating_add(rel))
                    };
                    return Ok(BoundedDiff {
                        hunks,
                        total_hunks,
                        truncated: true,
                        next_offset,
                    });
                }
                let b_end = rel.saturating_add(take).min(hunk.base_bytes.len());
                let m_end = rel.saturating_add(take).min(hunk.new_bytes.len());
                used_bytes = used_bytes.saturating_add(cost);
                hunks.push(ByteDiffHunk {
                    offset: hunk.offset.saturating_add(rel),
                    base_bytes: hunk.base_bytes.get(rel..b_end).unwrap_or_default().to_vec(),
                    new_bytes: hunk.new_bytes.get(rel..m_end).unwrap_or_default().to_vec(),
                });
                rel = rel.saturating_add(take);
            }
        }
        Ok(BoundedDiff {
            hunks,
            total_hunks,
            truncated: false,
            next_offset: None,
        })
    }
}
