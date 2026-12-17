use std::fmt::Write as _;
use std::ops::{Range, RangeInclusive};

use sha2::{Digest, Sha256};

use crate::sdk::{BoundedDiff, ByteDiffHunk, PlatformAdapter, PlatformError, RomHeader};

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
