use std::fmt::{self, Write as _};
use std::ops::{Range, RangeInclusive};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::sdk::{
    AssetSpec, AuthoringDiagnostic, BoundedDiff, ByteDiffHunk, BytePatch, EncodedGbaAsset,
    PlatformAdapter, PlatformError, RomHeader,
};

pub use super::gba_codec::{compress_lz77, encode_4bpp, encode_bgr555_palette, encode_gba_asset};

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

    /// Encodes a game-agnostic `AssetSpec` into GBA 4bpp tiles, BGR555 palette, and LZ77 streams.
    pub fn encode_asset(
        &self,
        spec: &AssetSpec,
    ) -> Result<EncodedGbaAsset, Vec<AuthoringDiagnostic>> {
        encode_gba_asset(spec)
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
    /// Something live there has an unknown size, so nothing can be placed safely.
    Blocked(String),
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
            Self::Blocked(_) => "FREE_SPACE_BLOCKED",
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
            Self::Blocked(why) => f.write_str(why),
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

fn covering_span_end(spans: &[Range<usize>], idx: &mut usize, pos: usize) -> Option<usize> {
    while let Some(span) = spans.get(*idx) {
        if span.end <= pos {
            *idx += 1;
        } else {
            break;
        }
    }
    spans
        .get(*idx)
        .filter(|span| span.start <= pos)
        .map(|span| span.end)
}

#[derive(Debug, Clone)]
struct Slot {
    offset: usize,
    end: usize,
    guarded: Range<usize>,
}

/// Fail-closed free-space allocator with a per-bundle region ledger verified against rev-0 and current ROM.
#[derive(Debug, Clone)]
pub struct AllocationSession<'a> {
    base_rom: &'a [u8],
    rom: &'a [u8],
    ranges: &'a [FreeSpaceRange],
    allocations: Vec<Range<usize>>,
    guarded_allocations: Vec<Range<usize>>,
    patched_sites: Vec<Range<usize>>,
    blocked: Option<String>,
}

impl<'a> AllocationSession<'a> {
    pub fn new(base_rom: &'a [u8], rom: &'a [u8], ranges: &'a [FreeSpaceRange]) -> Self {
        Self {
            base_rom,
            rom,
            ranges,
            allocations: Vec::new(),
            guarded_allocations: Vec::new(),
            patched_sites: Vec::new(),
            blocked: None,
        }
    }

    /// Refuses every allocation from now on, for this reason.
    pub fn block(&mut self, why: String) {
        self.blocked = Some(why);
    }

    pub fn blocked(&self) -> Option<&str> {
        self.blocked.as_deref()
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

    pub fn patched_sites(&self) -> &[Range<usize>] {
        &self.patched_sites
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
        let slot = self.find_slot(len, align)?;
        self.record_allocation(slot.offset..slot.end, slot.guarded);
        Ok(slot.offset)
    }

    /// Reserves an already-live span so future allocations cannot overlap or erode its guard margin.
    pub fn reserve_span(&mut self, span: Range<usize>) {
        if span.start >= span.end {
            return;
        }
        let guarded = self
            .ranges
            .iter()
            .find(|r| span.start >= r.start && span.end <= r.end)
            .map_or_else(
                || span.clone(),
                |r| {
                    span.start.saturating_sub(r.guard_bytes).max(r.start)
                        ..span.end.saturating_add(r.guard_bytes).min(r.end)
                },
            );
        self.record_allocation(span, guarded);
    }

    fn record_allocation(&mut self, span: Range<usize>, guarded: Range<usize>) {
        let pos = self
            .allocations
            .partition_point(|existing| existing.start < span.start);
        self.allocations.insert(pos, span);
        let gpos = self.guarded_allocations.partition_point(|existing| {
            (existing.start, existing.end) < (guarded.start, guarded.end)
        });
        self.guarded_allocations.insert(gpos, guarded);
    }

    fn record_patched_site(&mut self, span: Range<usize>) {
        let pos = self
            .patched_sites
            .partition_point(|existing| existing.start < span.start);
        self.patched_sites.insert(pos, span);
    }

    fn find_slot(&self, len: usize, align: usize) -> Result<Slot, FreeSpaceError> {
        if self.ranges.is_empty() {
            return Err(FreeSpaceError::Unconfigured);
        }
        if let Some(why) = &self.blocked {
            return Err(FreeSpaceError::Blocked(why.clone()));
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
            if let Some(slot) = self.scan_range(range, len, align) {
                return Ok(slot);
            }
        }
        Err(FreeSpaceError::Exhausted {
            requested: len,
            align,
        })
    }

    fn scan_range(&self, range: FreeSpaceRange, len: usize, align: usize) -> Option<Slot> {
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
        let mut site_idx = self
            .patched_sites
            .partition_point(|span| span.end <= range.start);
        let mut pos = range.start;

        while pos < range.end {
            let obstacle_end = covering_span_end(&self.allocations, &mut alloc_idx, pos)
                .into_iter()
                .chain(covering_span_end(&self.patched_sites, &mut site_idx, pos))
                .max();
            if let Some(end) = obstacle_end {
                pos = end.min(range.end);
                run_start = pos;
                let next = compute_window(run_start)?;
                (cand, target_end) = next;
                continue;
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
                let end = cand.checked_add(len)?;
                let guarded_start = cand.checked_sub(range.guard_bytes)?;
                return Some(Slot {
                    offset: cand,
                    end,
                    guarded: guarded_start..target_end,
                });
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

    // Reject cross-call pointer reuse or overlap with earlier allocations before probing.
    for &site in &sorted_sites {
        let site_span = site..site.saturating_add(4);
        for existing in &session.patched_sites {
            if ranges_overlap(site_span.clone(), existing.clone()) {
                return Err(FreeSpaceError::OverlappingPointerSites {
                    first: existing.start,
                    second: site,
                });
            }
        }
        for existing in &session.guarded_allocations {
            if ranges_overlap(site_span.clone(), existing.clone()) {
                return Err(FreeSpaceError::PointerOverlapsAllocation {
                    site,
                    allocation: existing.clone(),
                });
            }
        }
    }

    // Probe before mutating the session ledger so overlap errors stay atomic.
    let slot = session.find_slot(new_payload.len(), align)?;
    for &site in &sorted_sites {
        let site_span = site..site.saturating_add(4);
        if ranges_overlap(site_span, slot.guarded.clone()) {
            return Err(FreeSpaceError::PointerOverlapsAllocation {
                site,
                allocation: slot.guarded,
            });
        }
    }

    let new_pointer = encode_gba_rom_ptr(slot.offset).ok_or(FreeSpaceError::InvalidRange {
        start: slot.offset,
        end: slot.end,
        reason: "allocated offset exceeds GBA 32 MiB address space",
    })?;
    session.record_allocation(slot.offset..slot.end, slot.guarded);
    for &site in &sorted_sites {
        session.record_patched_site(site..site.saturating_add(4));
    }

    let ptr_bytes = new_pointer.to_le_bytes();
    let mut patches = Vec::with_capacity(sorted_sites.len() + 1);
    for site in sorted_sites {
        patches.push(BytePatch {
            offset: site,
            bytes: ptr_bytes.to_vec(),
        });
    }
    patches.push(BytePatch {
        offset: slot.offset,
        bytes: new_payload.to_vec(),
    });
    patches.sort_by_key(|p| p.offset);

    Ok(RepointPlan {
        new_offset: slot.offset,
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

        // 0x101..0x124 (35 bytes) cannot fit 16+8+16, so placement lands after 0x124 at 0x138.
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
        // Range 0 fits two 16-byte allocs (0x090, 0x0B0) with 16-byte guards; #3 spills to range 1.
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

    #[test]
    fn repoint_session_prevents_guard_invasion_and_cross_call_patch_collisions() {
        // Mode 1: pointer site invading the new allocation's trailing guard fails atomically.
        let old_ff: usize = 0x0000_FFFF;
        let mut rom = vec![0xFFu8; 0x0001_0000];
        rom[0x110..0x114].copy_from_slice(&(GBA_ROM_BASE_ADDR | old_ff as u32).to_le_bytes());
        let guarded_ranges = [FreeSpaceRange {
            start: 0x0F0,
            end: 0x200,
            fill_byte: 0xFF,
            guard_bytes: 16,
        }];
        let mut session = AllocationSession::new(&rom, &rom, &guarded_ranges);
        assert!(matches!(
            repoint_table(&mut session, &[0x110], old_ff, &[0xAA, 0xBB], 4),
            Err(FreeSpaceError::PointerOverlapsAllocation { site: 0x110, .. })
        ));
        assert!(session.allocations().is_empty());
        assert!(session.patched_sites().is_empty());

        // Mode 2: later allocate() skips previously patched pointer sites (with and without guard).
        let unguarded_ranges = [FreeSpaceRange {
            start: 0x100,
            end: 0x200,
            fill_byte: 0xFF,
            guard_bytes: 0,
        }];
        let mut cross_session = AllocationSession::new(&rom, &rom, &unguarded_ranges);
        let plan = repoint_table(&mut cross_session, &[0x110], old_ff, &[0xAA; 12], 4)
            .expect("first repoint should fit before 0x110");
        assert_eq!(plan.new_offset, 0x100);
        let second = cross_session
            .allocate(6, 4)
            .expect("second alloc must skip patched site 0x110..0x114");
        assert_eq!(second, 0x114);
        assert_eq!(cross_session.allocations(), &[0x100..0x10C, 0x114..0x11A]);
        assert_eq!(
            cross_session.patched_sites(),
            std::slice::from_ref(&(0x110..0x114))
        );

        let mut guarded_site_rom = vec![0xFFu8; 0x0001_0000];
        guarded_site_rom[0x140..0x144]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR | old_ff as u32).to_le_bytes());
        let guarded_site_ranges = [FreeSpaceRange {
            start: 0x100,
            end: 0x180,
            fill_byte: 0xFF,
            guard_bytes: 8,
        }];
        let mut gs_session =
            AllocationSession::new(&guarded_site_rom, &guarded_site_rom, &guarded_site_ranges);
        let p1 = repoint_table(&mut gs_session, &[0x140], old_ff, &[0xAA; 8], 4)
            .expect("first repoint fits well before 0x140");
        assert_eq!(p1.new_offset, 0x108);
        assert_eq!(gs_session.allocate(0x22, 4), Ok(0x14C));

        // Mode 3: reusing a pointer site across two repoint_table calls in one session fails closed.
        let mut base = vec![0xFFu8; 0x200];
        base[0x00..0x80].fill(0x00);
        base[0x10..0x14].copy_from_slice(&(GBA_ROM_BASE_ADDR | 0x0040u32).to_le_bytes());
        let normal_ranges = [FreeSpaceRange {
            start: 0x080,
            end: 0x180,
            fill_byte: 0xFF,
            guard_bytes: 16,
        }];
        let mut dup_session = AllocationSession::new(&base, &base, &normal_ranges);
        repoint_table(&mut dup_session, &[0x10], 0x0040, &[1, 2, 3, 4], 4)
            .expect("first repoint succeeds");
        assert_eq!(
            repoint_table(&mut dup_session, &[0x10], 0x0040, &[5, 6, 7, 8], 4),
            Err(FreeSpaceError::OverlappingPointerSites {
                first: 0x10,
                second: 0x10,
            })
        );
        assert_eq!(
            dup_session.allocations(),
            std::slice::from_ref(&(0x090..0x094))
        );

        // Mode 4a: later repoint_table site inside an earlier payload allocation fails atomically.
        let old_08: usize = 0x0008_0808;
        let mut overlap_rom = vec![0x08u8; 0x0008_0900];
        overlap_rom[0x0020..0x0024]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR | old_08 as u32).to_le_bytes());
        let overlap_ranges = [FreeSpaceRange {
            start: 0x0010,
            end: 0x0080,
            fill_byte: 0x08,
            guard_bytes: 0,
        }];
        let mut prev_alloc_session =
            AllocationSession::new(&overlap_rom, &overlap_rom, &overlap_ranges);
        assert_eq!(prev_alloc_session.allocate(0x20, 4), Ok(0x0010));
        assert!(matches!(
            repoint_table(&mut prev_alloc_session, &[0x0020], old_08, &[0xAB; 0x10], 4),
            Err(FreeSpaceError::PointerOverlapsAllocation { site: 0x0020, .. })
        ));
        assert_eq!(
            prev_alloc_session.allocations(),
            std::slice::from_ref(&(0x0010..0x0030))
        );

        // Mode 4b: later repoint_table site invading an earlier allocation's guard fails atomically.
        let mut prev_guard_session = AllocationSession::new(&rom, &rom, &guarded_ranges);
        assert_eq!(prev_guard_session.allocate(2, 4), Ok(0x100));
        assert!(matches!(
            repoint_table(&mut prev_guard_session, &[0x110], old_ff, &[0xAB; 4], 4),
            Err(FreeSpaceError::PointerOverlapsAllocation { site: 0x110, .. })
        ));
        assert_eq!(
            prev_guard_session.allocations(),
            std::slice::from_ref(&(0x100..0x102))
        );
    }

    #[test]
    fn free_space_boundary_edge_cases_fail_closed_and_pack_predictably() {
        // Mismatched base_rom/rom lengths fail closed when a declared range exceeds either buffer.
        let short = vec![0xFFu8; 0x100];
        let long = vec![0xFFu8; 0x200];
        let extended = [FreeSpaceRange {
            start: 0x080,
            end: 0x180,
            fill_byte: 0xFF,
            guard_bytes: 16,
        }];
        let mut expanded_session = AllocationSession::new(&short, &long, &extended);
        assert!(matches!(
            expanded_session.allocate(8, 4),
            Err(FreeSpaceError::InvalidRange { .. })
        ));
        let mut truncated_session = AllocationSession::new(&long, &short, &extended);
        assert!(matches!(
            truncated_session.allocate(8, 4),
            Err(FreeSpaceError::InvalidRange { .. })
        ));

        // guard_bytes == 0 packs tightly; huge guard_bytes fails with Exhausted without overflow.
        let tight_ranges = [FreeSpaceRange {
            start: 0x080,
            end: 0x090,
            fill_byte: 0xFF,
            guard_bytes: 0,
        }];
        let mut tight = AllocationSession::new(&long, &long, &tight_ranges);
        assert_eq!(tight.allocate(8, 4), Ok(0x080));
        assert_eq!(tight.allocate(8, 4), Ok(0x088));
        assert!(matches!(
            tight.allocate(1, 1),
            Err(FreeSpaceError::Exhausted { .. })
        ));

        let huge_guard = [FreeSpaceRange {
            start: 0x080,
            end: 0x180,
            fill_byte: 0xFF,
            guard_bytes: usize::MAX,
        }];
        let mut huge = AllocationSession::new(&long, &long, &huge_guard);
        assert!(matches!(
            huge.allocate(4, 4),
            Err(FreeSpaceError::Exhausted { .. })
        ));

        // align > guard_bytes aligns up past the leading guard and honors trailing guard.
        let align_ranges = [FreeSpaceRange {
            start: 0x101,
            end: 0x140,
            fill_byte: 0xFF,
            guard_bytes: 4,
        }];
        let mut align_session = AllocationSession::new(&long, &long, &align_ranges);
        assert_eq!(align_session.allocate(8, 16), Ok(0x110));

        // Empty new_payload fails closed without mutating the ledger.
        let mut repoint_rom = vec![0xFFu8; 0x200];
        repoint_rom[0x00..0x80].fill(0x00);
        repoint_rom[0x10..0x14].copy_from_slice(&(GBA_ROM_BASE_ADDR | 0x0040u32).to_le_bytes());
        let mut empty_payload_session =
            AllocationSession::new(&repoint_rom, &repoint_rom, &extended);
        assert!(matches!(
            repoint_table(&mut empty_payload_session, &[0x10], 0x0040, &[], 4),
            Err(FreeSpaceError::InvalidAllocation { len: 0, .. })
        ));
        assert!(empty_payload_session.allocations().is_empty());

        // Unsorted ranges scan in declared priority order while keeping allocations() sorted.
        let descending = [
            FreeSpaceRange {
                start: 0x140,
                end: 0x170,
                fill_byte: 0xFF,
                guard_bytes: 8,
            },
            FreeSpaceRange {
                start: 0x080,
                end: 0x0B0,
                fill_byte: 0xFF,
                guard_bytes: 8,
            },
        ];
        let mut prio = AllocationSession::new(&long, &long, &descending);
        assert_eq!(prio.allocate(16, 4), Ok(0x148));
        assert_eq!(prio.allocate(16, 4), Ok(0x088));
        assert_eq!(prio.allocations(), &[0x088..0x098, 0x148..0x158]);

        // Smaller later allocation fits into a leading gap before a high-alignment allocation.
        let gap_ranges = [FreeSpaceRange {
            start: 0x100,
            end: 0x180,
            fill_byte: 0xFF,
            guard_bytes: 4,
        }];
        let mut gap = AllocationSession::new(&long, &long, &gap_ranges);
        assert_eq!(gap.allocate(8, 64), Ok(0x140));
        assert_eq!(gap.allocate(8, 4), Ok(0x104));
        assert_eq!(gap.allocate(44, 4), Ok(0x110));
        assert_eq!(
            gap.allocations(),
            &[0x104..0x10C, 0x110..0x13C, 0x140..0x148]
        );
    }
}
