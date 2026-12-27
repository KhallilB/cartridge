use std::fmt::{self, Write as _};
use std::ops::{Range, RangeInclusive};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::sdk::{BoundedDiff, ByteDiffHunk, BytePatch, PlatformAdapter, PlatformError, RomHeader};

pub const GBA_ROM_BASE_ADDR: u32 = 0x0800_0000;
pub const GBA_ROM_MAX_SIZE: usize = 0x0200_0000;
pub const DEFAULT_FREE_SPACE_ALIGN: usize = 4;
pub const DEFAULT_FREE_SPACE_FILL_BYTE: u8 = 0xFF;
pub const DEFAULT_FREE_SPACE_GUARD_BYTES: usize = 16;

const PLATFORM_ID: &str = "gba";
const GBA_HEADER_LEN: usize = 0xC0;
const TITLE_RANGE: Range<usize> = 0xA0..0xAC;
const GAME_CODE_RANGE: Range<usize> = 0xAC..0xB0;
const MAKER_CODE_RANGE: Range<usize> = 0xB0..0xB2;
const VERSION_OFFSET: usize = 0xBC;
const CHECKSUM_RANGE: RangeInclusive<usize> = 0xA0..=0xBC;
const CHECKSUM_OFFSET: usize = 0xBD;

/// Layer 1 GBA platform adapter for hardware header probing, bounded reads, and byte diffs.
#[derive(Debug, Default, Clone, Copy)]
pub struct GbaPlatformAdapter;

impl GbaPlatformAdapter {
    pub const fn new() -> Self {
        Self
    }
}

impl PlatformAdapter for GbaPlatformAdapter {
    fn probe_header(&self, rom: &[u8]) -> Result<RomHeader, PlatformError> {
        let truncated = || PlatformError::TruncatedRom {
            expected_min: GBA_HEADER_LEN,
            actual: rom.len(),
        };
        if rom.len() < GBA_HEADER_LEN {
            return Err(truncated());
        }

        let checksum_region = rom.get(CHECKSUM_RANGE).ok_or_else(truncated)?;
        let expected = compute_complement_checksum(checksum_region);
        let actual = *rom.get(CHECKSUM_OFFSET).ok_or_else(truncated)?;
        if actual != expected {
            return Err(PlatformError::InvalidHeaderChecksum { expected, actual });
        }

        let title = decode_ascii_field(rom.get(TITLE_RANGE).ok_or_else(truncated)?);
        let game_code = decode_ascii_field(rom.get(GAME_CODE_RANGE).ok_or_else(truncated)?);
        let maker_code = decode_ascii_field(rom.get(MAKER_CODE_RANGE).ok_or_else(truncated)?);
        let version = *rom.get(VERSION_OFFSET).ok_or_else(truncated)?;

        Ok(RomHeader {
            platform_id: PLATFORM_ID.to_string(),
            title,
            game_code,
            maker_code,
            version,
            header_checksum_valid: true,
            rom_size: rom.len(),
            sha256: sha256_hex(rom),
        })
    }

    fn read_region(&self, rom: &[u8], offset: usize, len: usize) -> Result<Vec<u8>, PlatformError> {
        let oob = || PlatformError::OutOfBounds {
            offset,
            len,
            rom_len: rom.len(),
        };
        let end = offset.checked_add(len).ok_or_else(oob)?;
        let slice = rom.get(offset..end).ok_or_else(oob)?;
        Ok(slice.to_vec())
    }

    fn diff(&self, base: &[u8], modified: &[u8]) -> Result<Vec<ByteDiffHunk>, PlatformError> {
        let common_len = base.len().min(modified.len());
        let mut hunks = Vec::new();
        let mut run_start: Option<usize> = None;

        for (idx, (&base_byte, &mod_byte)) in base.iter().zip(modified.iter()).enumerate() {
            if base_byte != mod_byte {
                if run_start.is_none() {
                    run_start = Some(idx);
                }
            } else if let Some(start) = run_start.take() {
                hunks.push(ByteDiffHunk {
                    offset: start,
                    base_bytes: base.get(start..idx).unwrap_or_default().to_vec(),
                    new_bytes: modified.get(start..idx).unwrap_or_default().to_vec(),
                });
            }
        }

        if base.len() != modified.len() {
            // Coalesce any run touching common_len with the size-change tail.
            let start = run_start.take().unwrap_or(common_len);
            hunks.push(ByteDiffHunk {
                offset: start,
                base_bytes: base.get(start..).unwrap_or_default().to_vec(),
                new_bytes: modified.get(start..).unwrap_or_default().to_vec(),
            });
        } else if let Some(start) = run_start.take() {
            hunks.push(ByteDiffHunk {
                offset: start,
                base_bytes: base.get(start..common_len).unwrap_or_default().to_vec(),
                new_bytes: modified.get(start..common_len).unwrap_or_default().to_vec(),
            });
        }

        Ok(hunks)
    }

    fn diff_bounded(
        &self,
        base: &[u8],
        modified: &[u8],
        start_offset: usize,
        max_hunks: usize,
        max_bytes: usize,
    ) -> Result<BoundedDiff, PlatformError> {
        let common_len = base.len().min(modified.len());
        let mut hunks = Vec::new();
        let mut total_hunks = 0usize;
        let mut used_bytes = 0usize;
        let mut truncated = false;
        let mut next_offset = None;
        let mut run_start: Option<usize> = None;

        // Allocate bytes only for hunks/fragments within budget; count omitted runs in O(1) memory.
        let mut record = |start: usize, base_end: usize, mod_end: usize| {
            total_hunks = total_hunks.saturating_add(1);
            let run_end = base_end.max(mod_end);
            if run_end <= start_offset || truncated {
                return;
            }
            let mut cursor = start.max(start_offset);
            while cursor < run_end {
                if hunks.len() >= max_hunks {
                    truncated = true;
                    next_offset = Some(cursor);
                    return;
                }
                let rem_budget = max_bytes.saturating_sub(used_bytes);
                let rem_base = base_end.saturating_sub(cursor);
                let rem_mod = mod_end.saturating_sub(cursor);
                let (take, cost) = if rem_base > 0 && rem_mod > 0 {
                    let take = rem_base.min(rem_mod).min(rem_budget / 2);
                    (take, take.saturating_mul(2))
                } else {
                    let take = rem_base.max(rem_mod).min(rem_budget);
                    (take, take)
                };
                if take == 0 {
                    truncated = true;
                    if !hunks.is_empty() {
                        next_offset = Some(cursor);
                    }
                    return;
                }
                let b_end = cursor.saturating_add(take).min(base_end);
                let m_end = cursor.saturating_add(take).min(mod_end);
                used_bytes = used_bytes.saturating_add(cost);
                hunks.push(ByteDiffHunk {
                    offset: cursor,
                    base_bytes: base.get(cursor..b_end).unwrap_or_default().to_vec(),
                    new_bytes: modified.get(cursor..m_end).unwrap_or_default().to_vec(),
                });
                cursor = cursor.saturating_add(take);
            }
        };

        for (idx, (&base_byte, &mod_byte)) in base.iter().zip(modified.iter()).enumerate() {
            if base_byte != mod_byte {
                if run_start.is_none() {
                    run_start = Some(idx);
                }
            } else if let Some(start) = run_start.take() {
                record(start, idx, idx);
            }
        }

        if base.len() != modified.len() {
            let start = run_start.take().unwrap_or(common_len);
            record(start, base.len(), modified.len());
        } else if let Some(start) = run_start.take() {
            record(start, common_len, common_len);
        }

        Ok(BoundedDiff {
            hunks,
            total_hunks,
            truncated,
            next_offset,
        })
    }
}

fn compute_complement_checksum(region: &[u8]) -> u8 {
    let sum = region.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
    0u8.wrapping_sub(sum.wrapping_add(0x19))
}

fn decode_ascii_field(bytes: &[u8]) -> String {
    let prefix = bytes.split(|&b| b == 0).next().unwrap_or_default();
    let trimmed_end = prefix
        .iter()
        .rposition(|&b| !b.is_ascii_whitespace())
        .map_or(0, |idx| idx + 1);
    prefix
        .get(..trimmed_end)
        .unwrap_or_default()
        .iter()
        .map(|&b| {
            if (0x20..=0x7E).contains(&b) {
                b as char
            } else {
                '?'
            }
        })
        .collect()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

const fn default_fill_byte() -> u8 {
    DEFAULT_FREE_SPACE_FILL_BYTE
}

const fn default_guard_bytes() -> usize {
    DEFAULT_FREE_SPACE_GUARD_BYTES
}

const fn ranges_overlap(a: Range<usize>, b: Range<usize>) -> bool {
    a.start < a.end && b.start < b.end && a.start < b.end && b.start < a.end
}

fn align_up(value: usize, align: usize) -> Option<usize> {
    let mask = align.checked_sub(1)?;
    value.checked_add(mask).map(|v| v & !mask)
}

/// Profile-declared ROM free-space range scanned for aligned repoint allocations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FreeSpaceRange {
    pub start: usize,
    pub end: usize,
    #[serde(default = "default_fill_byte")]
    pub fill_byte: u8,
    #[serde(default = "default_guard_bytes")]
    pub guard_bytes: usize,
}

impl FreeSpaceRange {
    pub const fn span(&self) -> Range<usize> {
        self.start..self.end
    }

    pub fn contains_span(&self, start: usize, len: usize) -> bool {
        start >= self.start && start.checked_add(len).is_some_and(|end| end <= self.end)
    }

    pub const fn overlaps_span(&self, span: &Range<usize>) -> bool {
        ranges_overlap(self.start..self.end, span.start..span.end)
    }
}

/// Structured diagnostics for fail-closed GBA free-space allocation and repointing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FreeSpaceError {
    Unconfigured,
    Exhausted {
        requested: usize,
        align: usize,
    },
    InvalidRange {
        start: usize,
        end: usize,
        reason: &'static str,
    },
    OverlappingRanges {
        first: Range<usize>,
        second: Range<usize>,
    },
    RangeOverlapsReserved {
        range: Range<usize>,
        reserved: Range<usize>,
    },
    InvalidAllocation {
        len: usize,
        align: usize,
        reason: &'static str,
    },
    EmptyPointerSites,
    InvalidOldOffset {
        old_offset: usize,
    },
    InvalidPointerSite {
        site: usize,
        reason: &'static str,
    },
    OverlappingPointerSites {
        first: usize,
        second: usize,
    },
    PointerMismatch {
        site: usize,
        expected: u32,
        actual: u32,
    },
    PointerOverlapsAllocation {
        site: usize,
        allocation: Range<usize>,
    },
}

impl FreeSpaceError {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unconfigured => "FREE_SPACE_UNCONFIGURED",
            Self::Exhausted { .. } => "FREE_SPACE_EXHAUSTED",
            Self::InvalidRange { .. }
            | Self::OverlappingRanges { .. }
            | Self::RangeOverlapsReserved { .. } => "FREE_SPACE_INVALID_RANGE",
            Self::InvalidAllocation { .. } => "FREE_SPACE_INVALID_ALLOCATION",
            Self::EmptyPointerSites
            | Self::InvalidOldOffset { .. }
            | Self::InvalidPointerSite { .. }
            | Self::OverlappingPointerSites { .. } => "REPOINT_INVALID_POINTER",
            Self::PointerMismatch { .. } => "REPOINT_POINTER_MISMATCH",
            Self::PointerOverlapsAllocation { .. } => "REPOINT_OVERLAP",
        }
    }
}

impl fmt::Display for FreeSpaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unconfigured => {
                f.write_str("FREE_SPACE_UNCONFIGURED: no free-space ranges declared in profile")
            }
            Self::Exhausted { requested, align } => write!(
                f,
                "FREE_SPACE_EXHAUSTED: no free-space range can fit {requested} bytes (align {align})"
            ),
            Self::InvalidRange { start, end, reason } => {
                write!(f, "invalid free-space range 0x{start:X}..0x{end:X}: {reason}")
            }
            Self::OverlappingRanges { first, second } => write!(
                f,
                "free-space ranges 0x{:X}..0x{:X} and 0x{:X}..0x{:X} overlap",
                first.start, first.end, second.start, second.end
            ),
            Self::RangeOverlapsReserved { range, reserved } => write!(
                f,
                "free-space range 0x{:X}..0x{:X} overlaps reserved span 0x{:X}..0x{:X}",
                range.start, range.end, reserved.start, reserved.end
            ),
            Self::InvalidAllocation { len, align, reason } => {
                write!(f, "invalid allocation ({len} bytes, align {align}): {reason}")
            }
            Self::EmptyPointerSites => f.write_str("repoint requires at least one pointer site"),
            Self::InvalidOldOffset { old_offset } => {
                write!(f, "old table offset 0x{old_offset:X} is out of GBA ROM bounds")
            }
            Self::InvalidPointerSite { site, reason } => {
                write!(f, "invalid pointer site 0x{site:X}: {reason}")
            }
            Self::OverlappingPointerSites { first, second } => write!(
                f,
                "pointer sites 0x{first:X} and 0x{second:X} overlap"
            ),
            Self::PointerMismatch {
                site,
                expected,
                actual,
            } => write!(
                f,
                "pointer site 0x{site:X} holds 0x{actual:08X}, expected 0x{expected:08X}"
            ),
            Self::PointerOverlapsAllocation { site, allocation } => write!(
                f,
                "pointer site 0x{site:X} overlaps target allocation 0x{:X}..0x{:X}",
                allocation.start, allocation.end
            ),
        }
    }
}

impl std::error::Error for FreeSpaceError {}

/// Validates that declared ranges are non-empty, within ROM and 32 MiB bounds, and pairwise disjoint.
pub fn validate_free_space_ranges(
    ranges: &[FreeSpaceRange],
    rom_len: usize,
) -> Result<(), FreeSpaceError> {
    let mut spans = Vec::with_capacity(ranges.len());
    for range in ranges {
        if range.start >= range.end {
            return Err(FreeSpaceError::InvalidRange {
                start: range.start,
                end: range.end,
                reason: "free-space range must be non-empty",
            });
        }
        if range.end > GBA_ROM_MAX_SIZE {
            return Err(FreeSpaceError::InvalidRange {
                start: range.start,
                end: range.end,
                reason: "free-space range exceeds GBA 32 MiB address space",
            });
        }
        if range.end > rom_len {
            return Err(FreeSpaceError::InvalidRange {
                start: range.start,
                end: range.end,
                reason: "free-space range exceeds ROM length",
            });
        }
        spans.push(range.span());
    }

    spans.sort_by_key(|span| (span.start, span.end));
    for pair in spans.windows(2) {
        if let [first, second] = pair {
            if first.end > second.start {
                return Err(FreeSpaceError::OverlappingRanges {
                    first: first.clone(),
                    second: second.clone(),
                });
            }
        }
    }
    Ok(())
}

/// Validates that no declared free-space range overlaps any reserved ROM span.
pub fn validate_free_space_no_overlaps(
    ranges: &[FreeSpaceRange],
    reserved: &[Range<usize>],
) -> Result<(), FreeSpaceError> {
    for range in ranges {
        for span in reserved {
            if range.overlaps_span(span) {
                return Err(FreeSpaceError::RangeOverlapsReserved {
                    range: range.span(),
                    reserved: span.clone(),
                });
            }
        }
    }
    Ok(())
}

/// Encodes a ROM offset as a GBA ROM address (`0x0800_0000 | offset`), refusing >= 32 MiB.
pub fn encode_gba_rom_ptr(offset: usize) -> Option<u32> {
    if offset >= GBA_ROM_MAX_SIZE {
        return None;
    }
    let off = u32::try_from(offset).ok()?;
    Some(GBA_ROM_BASE_ADDR | off)
}

/// Decodes a GBA ROM address (`0x0800_0000..0x0A00_0000`) to a ROM byte offset.
pub fn decode_gba_rom_ptr(ptr: u32) -> Option<usize> {
    let rel = ptr.checked_sub(GBA_ROM_BASE_ADDR)?;
    let offset = usize::try_from(rel).ok()?;
    (offset < GBA_ROM_MAX_SIZE).then_some(offset)
}

/// Fail-closed free-space allocator with a per-bundle region ledger verified against rev-0 and current ROM.
#[derive(Debug, Clone)]
pub struct AllocationSession<'a> {
    base_rom: &'a [u8],
    rom: &'a [u8],
    ranges: &'a [FreeSpaceRange],
    allocations: Vec<Range<usize>>,
}

impl<'a> AllocationSession<'a> {
    pub fn new(base_rom: &'a [u8], rom: &'a [u8], ranges: &'a [FreeSpaceRange]) -> Self {
        Self {
            base_rom,
            rom,
            ranges,
            allocations: Vec::new(),
        }
    }

    pub fn base_rom(&self) -> &'a [u8] {
        self.base_rom
    }

    pub fn rom(&self) -> &'a [u8] {
        self.rom
    }

    pub fn ranges(&self) -> &'a [FreeSpaceRange] {
        self.ranges
    }

    pub fn allocations(&self) -> &[Range<usize>] {
        &self.allocations
    }

    /// Checks whether an aligned span of `len` bytes can fit without mutating the ledger.
    pub fn can_allocate(&self, len: usize, align: usize) -> bool {
        self.find_slot(len, align).is_ok()
    }

    /// Allocates an aligned span using the default 4-byte GBA alignment.
    pub fn allocate_default(&mut self, len: usize) -> Result<usize, FreeSpaceError> {
        self.allocate(len, DEFAULT_FREE_SPACE_ALIGN)
    }

    /// Allocates an aligned span inside declared free-space ranges and records it in the ledger.
    pub fn allocate(&mut self, len: usize, align: usize) -> Result<usize, FreeSpaceError> {
        let offset = self.find_slot(len, align)?;
        let end = offset.checked_add(len).ok_or(FreeSpaceError::Exhausted {
            requested: len,
            align,
        })?;
        self.record_allocation(offset..end);
        Ok(offset)
    }

    fn record_allocation(&mut self, span: Range<usize>) {
        let pos = self
            .allocations
            .partition_point(|existing| existing.start < span.start);
        self.allocations.insert(pos, span);
    }

    fn find_slot(&self, len: usize, align: usize) -> Result<usize, FreeSpaceError> {
        if self.ranges.is_empty() {
            return Err(FreeSpaceError::Unconfigured);
        }
        if len == 0 {
            return Err(FreeSpaceError::InvalidAllocation {
                len,
                align,
                reason: "allocation length must be greater than zero",
            });
        }
        if !align.is_power_of_two() {
            return Err(FreeSpaceError::InvalidAllocation {
                len,
                align,
                reason: "alignment must be a power of two",
            });
        }
        validate_free_space_ranges(self.ranges, self.base_rom.len())?;
        validate_free_space_ranges(self.ranges, self.rom.len())?;

        for &range in self.ranges {
            if let Some(addr) = self.scan_range(range, len, align) {
                return Ok(addr);
            }
        }
        Err(FreeSpaceError::Exhausted {
            requested: len,
            align,
        })
    }

    fn scan_range(&self, range: FreeSpaceRange, len: usize, align: usize) -> Option<usize> {
        let base_slice = self.base_rom.get(range.start..range.end)?;
        let rom_slice = self.rom.get(range.start..range.end)?;
        let compute_window = |run_start: usize| -> Option<(usize, usize)> {
            let guarded_start = run_start.checked_add(range.guard_bytes)?;
            let cand = align_up(guarded_start, align)?;
            let target_end = cand.checked_add(len)?.checked_add(range.guard_bytes)?;
            (target_end <= range.end).then_some((cand, target_end))
        };

        let mut run_start = range.start;
        let (mut cand, mut target_end) = compute_window(run_start)?;
        let mut alloc_idx = self
            .allocations
            .partition_point(|span| span.end <= range.start);
        let mut pos = range.start;

        while pos < range.end {
            while let Some(span) = self.allocations.get(alloc_idx) {
                if span.end <= pos {
                    alloc_idx += 1;
                } else {
                    break;
                }
            }
            if let Some(span) = self.allocations.get(alloc_idx) {
                if span.start <= pos {
                    pos = span.end.min(range.end);
                    run_start = pos;
                    let next = compute_window(run_start)?;
                    (cand, target_end) = next;
                    continue;
                }
            }

            let rel = pos.checked_sub(range.start)?;
            let is_free = base_slice.get(rel) == Some(&range.fill_byte)
                && rom_slice.get(rel) == Some(&range.fill_byte);
            if !is_free {
                pos = pos.checked_add(1)?;
                run_start = pos;
                let next = compute_window(run_start)?;
                (cand, target_end) = next;
                continue;
            }

            let next_pos = pos.checked_add(1)?;
            if next_pos >= target_end {
                return Some(cand);
            }
            pos = next_pos;
        }
        None
    }
}

/// Atomic repointing output: target ROM offset, GBA pointer value, and non-overlapping patches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepointPlan {
    pub new_offset: usize,
    pub new_pointer: u32,
    pub patches: Vec<BytePatch>,
}

impl RepointPlan {
    pub fn into_patches(self) -> Vec<BytePatch> {
        self.patches
    }
}

/// Verifies every pointer site, allocates aligned space, and emits atomic non-overlapping patches.
pub fn repoint_table(
    session: &mut AllocationSession<'_>,
    pointer_sites: &[usize],
    old_offset: usize,
    new_payload: &[u8],
    align: usize,
) -> Result<RepointPlan, FreeSpaceError> {
    if pointer_sites.is_empty() {
        return Err(FreeSpaceError::EmptyPointerSites);
    }
    let rom = session.rom();
    if old_offset >= rom.len() {
        return Err(FreeSpaceError::InvalidOldOffset { old_offset });
    }
    let expected_ptr =
        encode_gba_rom_ptr(old_offset).ok_or(FreeSpaceError::InvalidOldOffset { old_offset })?;

    let mut sorted_sites = Vec::with_capacity(pointer_sites.len());
    for &site in pointer_sites {
        if site % 4 != 0 {
            return Err(FreeSpaceError::InvalidPointerSite {
                site,
                reason: "pointer site must be 4-byte aligned",
            });
        }
        let site_end = site
            .checked_add(4)
            .ok_or(FreeSpaceError::InvalidPointerSite {
                site,
                reason: "pointer site arithmetic overflow",
            })?;
        let raw = rom
            .get(site..site_end)
            .ok_or(FreeSpaceError::InvalidPointerSite {
                site,
                reason: "pointer site is out of ROM bounds",
            })?;
        let bytes: [u8; 4] = raw
            .try_into()
            .map_err(|_| FreeSpaceError::InvalidPointerSite {
                site,
                reason: "pointer site is out of ROM bounds",
            })?;
        let actual = u32::from_le_bytes(bytes);
        if actual != expected_ptr {
            return Err(FreeSpaceError::PointerMismatch {
                site,
                expected: expected_ptr,
                actual,
            });
        }
        sorted_sites.push(site);
    }

    sorted_sites.sort_unstable();
    for pair in sorted_sites.windows(2) {
        if let [first, second] = pair {
            if first.saturating_add(4) > *second {
                return Err(FreeSpaceError::OverlappingPointerSites {
                    first: *first,
                    second: *second,
                });
            }
        }
    }

    // Probe before mutating the session ledger so overlap errors stay atomic.
    let new_offset = session.find_slot(new_payload.len(), align)?;
    let new_end = new_offset
        .checked_add(new_payload.len())
        .ok_or(FreeSpaceError::Exhausted {
            requested: new_payload.len(),
            align,
        })?;
    let allocation = new_offset..new_end;
    for &site in &sorted_sites {
        let site_end = site.saturating_add(4);
        if ranges_overlap(site..site_end, allocation.clone()) {
            return Err(FreeSpaceError::PointerOverlapsAllocation { site, allocation });
        }
    }

    let new_pointer = encode_gba_rom_ptr(new_offset).ok_or(FreeSpaceError::InvalidRange {
        start: new_offset,
        end: new_end,
        reason: "allocated offset exceeds GBA 32 MiB address space",
    })?;
    session.record_allocation(allocation);

    let ptr_bytes = new_pointer.to_le_bytes();
    let mut patches = Vec::with_capacity(sorted_sites.len() + 1);
    for site in sorted_sites {
        patches.push(BytePatch {
            offset: site,
            bytes: ptr_bytes.to_vec(),
        });
    }
    patches.push(BytePatch {
        offset: new_offset,
        bytes: new_payload.to_vec(),
    });
    patches.sort_by_key(|p| p.offset);

    Ok(RepointPlan {
        new_offset,
        new_pointer,
        patches,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::homebrew_fixture::{build_homebrew_rom, compute_header_checksum, EXPECTED_SHA256};

    fn apply_hunks(base: &[u8], hunks: &[ByteDiffHunk]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cursor = 0usize;
        for hunk in hunks {
            assert!(
                hunk.offset >= cursor,
                "hunks must be sorted and non-overlapping"
            );
            out.extend_from_slice(&base[cursor..hunk.offset]);
            assert_eq!(
                &base[hunk.offset..hunk.offset + hunk.base_bytes.len()],
                hunk.base_bytes.as_slice(),
                "hunk base_bytes must match base ROM at offset {}",
                hunk.offset
            );
            out.extend_from_slice(&hunk.new_bytes);
            cursor = hunk.offset + hunk.base_bytes.len();
        }
        out.extend_from_slice(&base[cursor..]);
        out
    }

    #[test]
    fn probes_clean_room_homebrew_rom_via_trait_object() {
        let adapter: Box<dyn PlatformAdapter> = Box::new(GbaPlatformAdapter);
        let rom = build_homebrew_rom();

        let header = adapter
            .probe_header(&rom)
            .expect("homebrew ROM should probe");
        assert_eq!(header.platform_id, "gba");
        assert_eq!(header.title, "CARTRIDGE_HB");
        assert_eq!(header.game_code, "CHB0");
        assert_eq!(header.maker_code, "00");
        assert_eq!(header.version, 0);
        assert!(header.header_checksum_valid);
        assert_eq!(header.rom_size, 256);
        assert_eq!(header.sha256, EXPECTED_SHA256);
    }

    #[test]
    fn probe_header_decodes_padded_and_non_printable_fields_lossily() {
        let adapter = GbaPlatformAdapter;
        let mut rom = build_homebrew_rom();
        rom[0xA0..0xAC].copy_from_slice(b"TEST\xFF  \0JUNK");
        rom[0xAC..0xB0].copy_from_slice(b"AB \0");
        rom[0xB0..0xB2].copy_from_slice(b"\x01 ");
        rom[0xBC] = 3;
        rom[0xBD] = compute_header_checksum(&rom);

        let header = adapter
            .probe_header(&rom)
            .expect("custom header should probe");
        assert_eq!(header.title, "TEST?");
        assert_eq!(header.game_code, "AB");
        assert_eq!(header.maker_code, "?");
        assert_eq!(header.version, 3);
        assert!(header.header_checksum_valid);
    }

    #[test]
    fn probe_header_rejects_truncated_roms_and_bad_checksums() {
        let adapter = GbaPlatformAdapter;

        assert_eq!(
            adapter.probe_header(&[]),
            Err(PlatformError::TruncatedRom {
                expected_min: 192,
                actual: 0,
            })
        );
        assert_eq!(
            adapter.probe_header(&[0u8; 191]),
            Err(PlatformError::TruncatedRom {
                expected_min: 192,
                actual: 191,
            })
        );

        let mut rom = build_homebrew_rom();
        let expected = rom[0xBD];
        let actual = expected ^ 0xFF;
        rom[0xBD] = actual;
        assert_eq!(
            adapter.probe_header(&rom),
            Err(PlatformError::InvalidHeaderChecksum { expected, actual })
        );
    }

    #[test]
    fn read_region_returns_bounded_slices_and_rejects_out_of_bounds_or_overflow() {
        let adapter = GbaPlatformAdapter;
        let rom = build_homebrew_rom();

        assert_eq!(
            adapter.read_region(&rom, 0xA0, 12),
            Ok(b"CARTRIDGE_HB".to_vec())
        );
        assert_eq!(adapter.read_region(&rom, rom.len(), 0), Ok(Vec::new()));
        assert_eq!(adapter.read_region(&rom, 0, rom.len()), Ok(rom.clone()));

        assert_eq!(
            adapter.read_region(&rom, rom.len() + 1, 0),
            Err(PlatformError::OutOfBounds {
                offset: rom.len() + 1,
                len: 0,
                rom_len: rom.len(),
            })
        );
        assert_eq!(
            adapter.read_region(&rom, rom.len() - 4, 8),
            Err(PlatformError::OutOfBounds {
                offset: rom.len() - 4,
                len: 8,
                rom_len: rom.len(),
            })
        );
        assert_eq!(
            adapter.read_region(&rom, usize::MAX, 1),
            Err(PlatformError::OutOfBounds {
                offset: usize::MAX,
                len: 1,
                rom_len: rom.len(),
            })
        );
        assert_eq!(
            adapter.read_region(&rom, 16, usize::MAX),
            Err(PlatformError::OutOfBounds {
                offset: 16,
                len: usize::MAX,
                rom_len: rom.len(),
            })
        );
    }

    #[test]
    fn diff_handles_identical_coalesced_disjoint_and_resized_roms() {
        let adapter = GbaPlatformAdapter;
        let base = build_homebrew_rom();

        assert_eq!(adapter.diff(&base, &base), Ok(Vec::new()));

        let mut edited = base.clone();
        edited[0x10] ^= 0xAA;
        edited[0x11] ^= 0xBB;
        edited[0x80] ^= 0xCC;
        let hunks = adapter.diff(&base, &edited).expect("same-size diff");
        assert_eq!(
            hunks,
            vec![
                ByteDiffHunk {
                    offset: 0x10,
                    base_bytes: base[0x10..0x12].to_vec(),
                    new_bytes: edited[0x10..0x12].to_vec(),
                },
                ByteDiffHunk {
                    offset: 0x80,
                    base_bytes: vec![base[0x80]],
                    new_bytes: vec![edited[0x80]],
                },
            ]
        );
        assert_eq!(apply_hunks(&base, &hunks), edited);

        let mut appended = base.clone();
        appended.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
        let append_hunks = adapter.diff(&base, &appended).expect("appended diff");
        assert_eq!(
            append_hunks,
            vec![ByteDiffHunk {
                offset: base.len(),
                base_bytes: Vec::new(),
                new_bytes: vec![0xDE, 0xAD, 0xBE, 0xEF],
            }]
        );
        assert_eq!(apply_hunks(&base, &append_hunks), appended);

        let mut edited_and_appended = base.clone();
        let last = base.len() - 1;
        edited_and_appended[last] ^= 0x55;
        edited_and_appended.extend_from_slice(&[0x11, 0x22]);
        let coalesced_tail = adapter
            .diff(&base, &edited_and_appended)
            .expect("coalesced tail diff");
        assert_eq!(
            coalesced_tail,
            vec![ByteDiffHunk {
                offset: last,
                base_bytes: vec![base[last]],
                new_bytes: vec![edited_and_appended[last], 0x11, 0x22],
            }]
        );
        assert_eq!(apply_hunks(&base, &coalesced_tail), edited_and_appended);

        let truncated = base[..base.len() - 4].to_vec();
        let trunc_hunks = adapter.diff(&base, &truncated).expect("truncated diff");
        assert_eq!(
            trunc_hunks,
            vec![ByteDiffHunk {
                offset: truncated.len(),
                base_bytes: base[truncated.len()..].to_vec(),
                new_bytes: Vec::new(),
            }]
        );
        assert_eq!(apply_hunks(&base, &trunc_hunks), truncated);
    }

    #[test]
    fn diff_bounded_streams_without_materializing_omitted_hunks() {
        let adapter = GbaPlatformAdapter::new();
        let base = vec![0u8; 64 * 1024];
        let mut modified = base.clone();
        // Alternating byte flips create 32,768 disjoint 1-byte hunks.
        for idx in (0..modified.len()).step_by(2) {
            modified[idx] = 0xFF;
        }

        let page1 = adapter
            .diff_bounded(&base, &modified, 0, 4, 4096)
            .expect("page 1");
        assert_eq!(page1.total_hunks, 32_768);
        assert_eq!(page1.hunks.len(), 4);
        assert!(page1.truncated);
        assert_eq!(page1.next_offset, Some(8));

        let page2 = adapter
            .diff_bounded(&base, &modified, 8, 2, 4096)
            .expect("page 2");
        assert_eq!(page2.total_hunks, 32_768);
        assert_eq!(page2.hunks.len(), 2);
        assert_eq!(page2.hunks[0].offset, 8);
        assert_eq!(page2.hunks[1].offset, 10);
        assert!(page2.truncated);
        assert_eq!(page2.next_offset, Some(12));
    }
}

#[cfg(test)]
mod free_space {
    use super::*;
    use crate::sdk::BytePatch;

    fn apply_patches(rom: &mut [u8], patches: &[BytePatch]) {
        for patch in patches {
            rom[patch.offset..patch.offset + patch.bytes.len()].copy_from_slice(&patch.bytes);
        }
    }

    fn assert_sorted_non_overlapping(patches: &[BytePatch]) {
        for pair in patches.windows(2) {
            let end = pair[0].offset + pair[0].bytes.len();
            assert!(
                end <= pair[1].offset,
                "patches must be sorted and non-overlapping: {pair:?}"
            );
        }
    }

    #[test]
    fn free_space_unconfigured_fails_closed() {
        let base_rom = vec![0xFFu8; 512];
        let rom = base_rom.clone();
        let mut session = AllocationSession::new(&base_rom, &rom, &[]);

        assert!(!session.can_allocate(16, DEFAULT_FREE_SPACE_ALIGN));
        let err = session
            .allocate(16, DEFAULT_FREE_SPACE_ALIGN)
            .expect_err("empty free_space must fail closed");
        assert_eq!(err, FreeSpaceError::Unconfigured);
        assert_eq!(err.code(), "FREE_SPACE_UNCONFIGURED");
        assert!(session.allocations().is_empty());

        // TOML parsing applies defaults and rejects unknown fields.
        let parsed: FreeSpaceRange =
            toml::from_str("start = 0x100\nend = 0x200\n").expect("defaults parse");
        assert_eq!(
            parsed,
            FreeSpaceRange {
                start: 0x100,
                end: 0x200,
                fill_byte: DEFAULT_FREE_SPACE_FILL_BYTE,
                guard_bytes: DEFAULT_FREE_SPACE_GUARD_BYTES,
            }
        );
        assert!(
            toml::from_str::<FreeSpaceRange>("start = 0x100\nend = 0x200\nextra = 1\n").is_err()
        );

        // Range validation rejects empty, out-of-bounds, >32 MiB, and overlapping ranges.
        assert_eq!(validate_free_space_ranges(&[], 512), Ok(()));
        assert!(matches!(
            validate_free_space_ranges(
                &[FreeSpaceRange {
                    start: 0x100,
                    end: 0x100,
                    fill_byte: 0xFF,
                    guard_bytes: 16,
                }],
                512,
            ),
            Err(FreeSpaceError::InvalidRange { .. })
        ));
        assert!(matches!(
            validate_free_space_ranges(
                &[FreeSpaceRange {
                    start: 0x100,
                    end: 0x201,
                    fill_byte: 0xFF,
                    guard_bytes: 16,
                }],
                512,
            ),
            Err(FreeSpaceError::InvalidRange { .. })
        ));
        assert!(matches!(
            validate_free_space_ranges(
                &[FreeSpaceRange {
                    start: GBA_ROM_MAX_SIZE - 0x10,
                    end: GBA_ROM_MAX_SIZE + 1,
                    fill_byte: 0xFF,
                    guard_bytes: 0,
                }],
                GBA_ROM_MAX_SIZE + 0x100,
            ),
            Err(FreeSpaceError::InvalidRange { .. })
        ));
        assert!(matches!(
            validate_free_space_ranges(
                &[
                    FreeSpaceRange {
                        start: 0x180,
                        end: 0x200,
                        fill_byte: 0xFF,
                        guard_bytes: 16,
                    },
                    FreeSpaceRange {
                        start: 0x100,
                        end: 0x181,
                        fill_byte: 0xFF,
                        guard_bytes: 16,
                    },
                ],
                512,
            ),
            Err(FreeSpaceError::OverlappingRanges { .. })
        ));
        // Adjacent ranges and adjacent reserved spans are allowed; overlapping reserved spans fail.
        let adjacent = [
            FreeSpaceRange {
                start: 0x100,
                end: 0x180,
                fill_byte: 0xFF,
                guard_bytes: 16,
            },
            FreeSpaceRange {
                start: 0x180,
                end: 0x200,
                fill_byte: 0xFF,
                guard_bytes: 16,
            },
        ];
        assert_eq!(validate_free_space_ranges(&adjacent, 512), Ok(()));
        assert_eq!(
            validate_free_space_no_overlaps(&adjacent, &[0x00..0x100, 0x200..0x240]),
            Ok(())
        );
        assert!(matches!(
            validate_free_space_no_overlaps(&adjacent, std::slice::from_ref(&(0x17F..0x190))),
            Err(FreeSpaceError::RangeOverlapsReserved { .. })
        ));
    }

    #[test]
    fn free_space_scans_only_declared_ranges_with_alignment_and_guard_margin() {
        // 0x000..0x100 is all 0xFF but undeclared; allocator must never touch it.
        let mut base_rom = vec![0xFFu8; 0x300];
        // Place a non-free byte inside the declared range at 0x124.
        base_rom[0x124] = 0xAA;
        let rom = base_rom.clone();

        let ranges = [FreeSpaceRange {
            start: 0x101,
            end: 0x180,
            fill_byte: 0xFF,
            guard_bytes: 16,
        }];
        let mut session = AllocationSession::new(&base_rom, &rom, &ranges);

        // Before 0x124 there are only 0x101..0x124 (35 bytes): cannot fit 16 + 8 + 16 = 40 bytes.
        // After 0x124: run_start = 0x125; 0x125 + 16 = 0x135; align_up(0x135, 8) = 0x138.
        let addr = session
            .allocate(8, 8)
            .expect("should allocate after obstacle with alignment and guard margin");
        assert_eq!(addr, 0x138);
        assert_eq!(addr % 8, 0);
        assert!(addr >= 0x124 + 1 + 16);
        assert!(addr + 8 + 16 <= 0x180);

        // Invalid length and alignment fail closed without mutating allocations.
        assert!(matches!(
            session.allocate(0, 4),
            Err(FreeSpaceError::InvalidAllocation { .. })
        ));
        assert!(matches!(
            session.allocate(8, 0),
            Err(FreeSpaceError::InvalidAllocation { .. })
        ));
        assert!(matches!(
            session.allocate(8, 3),
            Err(FreeSpaceError::InvalidAllocation { .. })
        ));
        assert!(matches!(
            session.allocate(usize::MAX, 4),
            Err(FreeSpaceError::Exhausted { .. })
        ));
        assert_eq!(session.allocations(), std::slice::from_ref(&(0x138..0x140)));
    }

    #[test]
    fn free_space_requires_fill_byte_in_both_base_rom_and_current_rom() {
        let mut base_rom = vec![0xFFu8; 0x200];
        let mut rom = vec![0xFFu8; 0x200];
        // Region A (0x080..0x0C0): 0xFF in current rom, non-0xFF in rev-0 base_rom.
        base_rom[0x098] = 0x11;
        // Region B (0x0C0..0x100): 0xFF in rev-0 base_rom, non-0xFF in current rom.
        rom[0x0D8] = 0x22;
        // Region C (0x100..0x160): 0xFF in both.

        let ranges = [
            FreeSpaceRange {
                start: 0x080,
                end: 0x0C0,
                fill_byte: 0xFF,
                guard_bytes: 16,
            },
            FreeSpaceRange {
                start: 0x0C0,
                end: 0x100,
                fill_byte: 0xFF,
                guard_bytes: 16,
            },
            FreeSpaceRange {
                start: 0x100,
                end: 0x160,
                fill_byte: 0xFF,
                guard_bytes: 16,
            },
        ];
        let mut session = AllocationSession::new(&base_rom, &rom, &ranges);

        // Neither range 0 (dirty in rev-0) nor range 1 (dirty in current rom) can fit 16 bytes + 32 guard.
        let addr = session
            .allocate_default(16)
            .expect("should skip ranges dirty in either base_rom or current rom");
        assert_eq!(addr, 0x110);

        // Custom fill_byte (0x00) is honored in both ROMs and rejects 0xFF.
        let zero_base = vec![0x00u8; 0x100];
        let mut zero_rom = vec![0x00u8; 0x100];
        zero_rom[0x20] = 0xFF;
        let zero_ranges = [FreeSpaceRange {
            start: 0x10,
            end: 0x80,
            fill_byte: 0x00,
            guard_bytes: 8,
        }];
        let mut zero_session = AllocationSession::new(&zero_base, &zero_rom, &zero_ranges);
        // After 0x20: run_start = 0x21, +8 = 0x29, align_up(4) = 0x2C.
        assert_eq!(zero_session.allocate_default(8), Ok(0x2C));
    }

    #[test]
    fn allocation_session_region_ledger_prevents_collisions_across_sequential_allocations_and_returns_exhausted(
    ) {
        let base_rom = vec![0xFFu8; 0x200];
        let rom = base_rom.clone();
        // Range 0: 0x080..0x0E0 (96 bytes). With guard=16, fits two 16-byte allocs:
        //   #1: [0x090..0x0A0) (guards 0x080..0x090 and 0x0A0..0x0B0)
        //   #2: [0x0B0..0x0C0) (guards 0x0A0..0x0B0 and 0x0C0..0x0D0)
        //   #3 would need [0x0D0..0x0E0) + guard 0x0E0..0x0F0 -> does not fit range 0!
        // Range 1: 0x100..0x130 (48 bytes). Fits exactly one 16-byte alloc at [0x110..0x120).
        let ranges = [
            FreeSpaceRange {
                start: 0x080,
                end: 0x0E0,
                fill_byte: 0xFF,
                guard_bytes: 16,
            },
            FreeSpaceRange {
                start: 0x100,
                end: 0x130,
                fill_byte: 0xFF,
                guard_bytes: 16,
            },
        ];
        let mut session = AllocationSession::new(&base_rom, &rom, &ranges);

        assert!(session.can_allocate(16, 4));
        assert!(session.allocations().is_empty());

        let first = session.allocate(16, 4).expect("first alloc");
        let second = session.allocate(16, 4).expect("second alloc");
        let third = session
            .allocate(16, 4)
            .expect("third alloc spills to range 1");
        assert_eq!(first, 0x090);
        assert_eq!(second, 0x0B0);
        assert_eq!(third, 0x110);
        assert_eq!(second - (first + 16), 16);

        assert!(!session.can_allocate(16, 4));
        let err = session
            .allocate(16, 4)
            .expect_err("fourth alloc must exhaust free space");
        assert_eq!(
            err,
            FreeSpaceError::Exhausted {
                requested: 16,
                align: 4,
            }
        );
        assert_eq!(err.code(), "FREE_SPACE_EXHAUSTED");
        assert_eq!(
            session.allocations(),
            &[0x090..0x0A0, 0x0B0..0x0C0, 0x110..0x120]
        );
    }

    #[test]
    fn repoint_table_emits_atomic_payload_and_le_gba_pointers_and_rejects_bad_pointer_sites() {
        let mut base_rom = vec![0xFFu8; 0x200];
        let old_offset: usize = 0x0040;
        let old_ptr = (GBA_ROM_BASE_ADDR | old_offset as u32).to_le_bytes();
        // Zero out the table area + header/pointer sites so they are clearly non-free.
        base_rom[0x00..0x80].fill(0x00);
        base_rom[0x10..0x14].copy_from_slice(&old_ptr);
        base_rom[0x24..0x28].copy_from_slice(&old_ptr);
        base_rom[0x30..0x34].copy_from_slice(&(GBA_ROM_BASE_ADDR | 0x0060u32).to_le_bytes());
        let rom = base_rom.clone();

        let ranges = [FreeSpaceRange {
            start: 0x080,
            end: 0x180,
            fill_byte: 0xFF,
            guard_bytes: 16,
        }];
        let mut session = AllocationSession::new(&base_rom, &rom, &ranges);

        // Bad sites fail closed WITHOUT allocating in the session ledger.
        assert_eq!(
            repoint_table(&mut session, &[], old_offset, &[1, 2, 3, 4], 4),
            Err(FreeSpaceError::EmptyPointerSites)
        );
        assert!(matches!(
            repoint_table(&mut session, &[0x12], old_offset, &[1, 2, 3, 4], 4),
            Err(FreeSpaceError::InvalidPointerSite { site: 0x12, .. })
        ));
        assert!(matches!(
            repoint_table(&mut session, &[0x1FC + 4], old_offset, &[1, 2, 3, 4], 4),
            Err(FreeSpaceError::InvalidPointerSite { site: 0x200, .. })
        ));
        assert!(matches!(
            repoint_table(&mut session, &[0x10, 0x10], old_offset, &[1, 2, 3, 4], 4),
            Err(FreeSpaceError::OverlappingPointerSites { .. })
        ));
        assert_eq!(
            repoint_table(&mut session, &[0x10, 0x30], old_offset, &[1, 2, 3, 4], 4),
            Err(FreeSpaceError::PointerMismatch {
                site: 0x30,
                expected: GBA_ROM_BASE_ADDR | old_offset as u32,
                actual: GBA_ROM_BASE_ADDR | 0x0060u32,
            })
        );
        assert!(matches!(
            repoint_table(&mut session, &[0x10], 0x200, &[1, 2, 3, 4], 4),
            Err(FreeSpaceError::InvalidOldOffset { old_offset: 0x200 })
        ));
        assert!(session.allocations().is_empty());

        // Pointer site overlapping target allocation fails closed (adversarial fill_byte = 0x08).
        let overlap_old: usize = 0x0008_0808;
        let mut overlap_rom = vec![0x08u8; 0x0008_0900];
        let overlap_ptr = (GBA_ROM_BASE_ADDR | overlap_old as u32).to_le_bytes();
        assert_eq!(overlap_ptr, [0x08, 0x08, 0x08, 0x08]);
        overlap_rom[0x0020..0x0024].copy_from_slice(&overlap_ptr);
        let overlap_ranges = [FreeSpaceRange {
            start: 0x0010,
            end: 0x0080,
            fill_byte: 0x08,
            guard_bytes: 0,
        }];
        let mut overlap_session =
            AllocationSession::new(&overlap_rom, &overlap_rom, &overlap_ranges);
        assert!(matches!(
            repoint_table(
                &mut overlap_session,
                &[0x0020],
                overlap_old,
                &[0xAB; 0x20],
                4
            ),
            Err(FreeSpaceError::PointerOverlapsAllocation { site: 0x0020, .. })
        ));
        assert!(overlap_session.allocations().is_empty());

        // Happy path: repoint two sites atomically and verify patches.
        let payload = vec![0xDE, 0xAD, 0xBE, 0xEF, 0x12, 0x34, 0x56, 0x78];
        let plan = repoint_table(&mut session, &[0x24, 0x10], old_offset, &payload, 4)
            .expect("repoint should succeed");
        assert_eq!(plan.new_offset, 0x090);
        assert_eq!(plan.new_pointer, 0x0800_0090);
        assert_sorted_non_overlapping(&plan.patches);
        assert_eq!(
            plan.patches,
            vec![
                BytePatch {
                    offset: 0x10,
                    bytes: 0x0800_0090u32.to_le_bytes().to_vec(),
                },
                BytePatch {
                    offset: 0x24,
                    bytes: 0x0800_0090u32.to_le_bytes().to_vec(),
                },
                BytePatch {
                    offset: 0x90,
                    bytes: payload.clone(),
                },
            ]
        );
        let mut patched = rom.clone();
        apply_patches(&mut patched, &plan.patches);
        assert_eq!(&patched[0x10..0x14], &0x0800_0090u32.to_le_bytes());
        assert_eq!(&patched[0x24..0x28], &0x0800_0090u32.to_le_bytes());
        assert_eq!(&patched[0x90..0x98], payload.as_slice());
        assert_eq!(decode_gba_rom_ptr(plan.new_pointer), Some(0x090));
        assert_eq!(decode_gba_rom_ptr(0x07FF_FFFF), None);
        assert_eq!(decode_gba_rom_ptr(0x0A00_0000), None);
        assert_eq!(session.allocations(), std::slice::from_ref(&(0x090..0x098)));

        // A second repoint in the same session keeps guard separation and disjoint patches.
        let second_payload = vec![0xCA, 0xFE, 0xBA, 0xBE];
        let plan2 = repoint_table(&mut session, &[0x30], 0x0060, &second_payload, 4)
            .expect("second repoint should succeed");
        assert_eq!(plan2.new_offset, 0x0A8);
        assert_eq!(plan2.new_pointer, 0x0800_00A8);
        let mut combined = plan.into_patches();
        combined.extend(plan2.into_patches());
        combined.sort_by_key(|p| p.offset);
        assert_sorted_non_overlapping(&combined);
        assert_eq!(session.allocations(), &[0x090..0x098, 0x0A8..0x0AC]);
    }
}
