//! Pure-Rust BPS1 (Beat Patching System) encoder and decoder (`Alcaro/Flips` spec).
//!
//! # Crates.io audit
//! Audited crates.io before implementing: `flips` / `flips-sys` (0.2.1) wrap C++ Flips via FFI
//! (violating ADR-0001 pure-Rust in-process goals); `xps-rs` (0.1.0) is decode-only;
//! `formatkit-patch` (0.2.4) lacks full 4-action encoder parity; `rom-weaver-patches` (0.28.0)
//! couples to an external app framework; `bps` (0.1.0) is unrelated. A small audited module
//! backed only by `crc32fast` gives full encode/decode parity with strict pre-write validation.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BpsError {
    InvalidMagic,
    TruncatedPatch,
    InvalidVarint,
    PatchCrcMismatch,
    SourceSizeMismatch,
    SourceCrcMismatch,
    TargetSizeMismatch,
    TargetCrcMismatch,
    TargetTooLarge,
    OutOfBoundsSourceRead,
    OutOfBoundsTargetRead,
    OutOfBoundsSourceCopy,
    OutOfBoundsTargetCopy,
}

impl fmt::Display for BpsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for BpsError {}

pub fn apply_bps(source: &[u8], patch: &[u8]) -> Result<Vec<u8>, BpsError> {
    apply_bps_bounded(source, patch, usize::MAX)
}

/// Like [`apply_bps`], but refuses a declared target above `max_target` before decoding it.
pub fn apply_bps_bounded(
    source: &[u8],
    patch: &[u8],
    max_target: usize,
) -> Result<Vec<u8>, BpsError> {
    if patch.len() < 16 {
        return Err(BpsError::TruncatedPatch);
    }
    if &patch[..4] != b"BPS1" {
        return Err(BpsError::InvalidMagic);
    }
    let footer = patch.len() - 12;
    let u32_at = |i: usize| -> Result<u32, BpsError> {
        let bytes: [u8; 4] = patch
            .get(i..i + 4)
            .and_then(|s| s.try_into().ok())
            .ok_or(BpsError::TruncatedPatch)?;
        Ok(u32::from_le_bytes(bytes))
    };
    if crc32fast::hash(&patch[..patch.len() - 4]) != u32_at(footer + 8)? {
        return Err(BpsError::PatchCrcMismatch);
    }

    let (stream, mut pos) = (&patch[4..footer], 0usize);
    if decode_varint(stream, &mut pos)? != source.len() as u64 {
        return Err(BpsError::SourceSizeMismatch);
    }
    if crc32fast::hash(source) != u32_at(footer)? {
        return Err(BpsError::SourceCrcMismatch);
    }

    let target_size = usize::try_from(decode_varint(stream, &mut pos)?)
        .map_err(|_| BpsError::TargetSizeMismatch)?;
    if target_size > max_target {
        return Err(BpsError::TargetTooLarge);
    }
    let meta_size =
        usize::try_from(decode_varint(stream, &mut pos)?).map_err(|_| BpsError::TruncatedPatch)?;
    if stream.len() - pos < meta_size {
        return Err(BpsError::TruncatedPatch);
    }
    pos += meta_size;

    let mut out = Vec::with_capacity(target_size.min(4 * 1024 * 1024));
    let (mut src_rel, mut tgt_rel) = (0i64, 0i64);

    while pos < stream.len() {
        let cmd = decode_varint(stream, &mut pos)?;
        let len = (cmd >> 2)
            .checked_add(1)
            .and_then(|v| usize::try_from(v).ok())
            .ok_or(BpsError::InvalidVarint)?;
        let room = |cur: usize| {
            cur.checked_add(len)
                .filter(|&e| e <= target_size)
                .ok_or(BpsError::TargetSizeMismatch)
        };
        let adv = |rel: i64, d: i64, err: BpsError| {
            rel.checked_add(d)
                .and_then(|v| usize::try_from(v).ok())
                .ok_or(err)
        };
        match cmd & 3 {
            0 => {
                let end = out
                    .len()
                    .checked_add(len)
                    .filter(|&e| e <= source.len())
                    .ok_or(BpsError::OutOfBoundsSourceRead)?;
                room(out.len())?;
                out.extend_from_slice(&source[out.len()..end]);
            }
            1 => {
                if stream.len() - pos < len {
                    return Err(BpsError::OutOfBoundsTargetRead);
                }
                room(out.len())?;
                out.extend_from_slice(&stream[pos..pos + len]);
                pos += len;
            }
            2 => {
                let d = decode_signed(stream, &mut pos)?;
                let start = adv(src_rel, d, BpsError::OutOfBoundsSourceCopy)?;
                let end = start
                    .checked_add(len)
                    .filter(|&e| e <= source.len())
                    .ok_or(BpsError::OutOfBoundsSourceCopy)?;
                room(out.len())?;
                out.extend_from_slice(&source[start..end]);
                src_rel = i64::try_from(end).map_err(|_| BpsError::OutOfBoundsSourceCopy)?;
            }
            _ => {
                let d = decode_signed(stream, &mut pos)?;
                let mut cur = adv(tgt_rel, d, BpsError::OutOfBoundsTargetCopy)?;
                if cur >= out.len() {
                    return Err(BpsError::OutOfBoundsTargetCopy);
                }
                room(out.len())?;
                for _ in 0..len {
                    out.push(out[cur]);
                    cur += 1;
                }
                tgt_rel = i64::try_from(cur).map_err(|_| BpsError::OutOfBoundsTargetCopy)?;
            }
        }
    }

    if out.len() != target_size {
        return Err(BpsError::TargetSizeMismatch);
    }
    if crc32fast::hash(&out) != u32_at(footer + 4)? {
        return Err(BpsError::TargetCrcMismatch);
    }
    Ok(out)
}

pub fn create_bps(source: &[u8], target: &[u8]) -> Vec<u8> {
    create_bps_with_metadata(source, target, &[])
}

pub fn create_bps_with_metadata(source: &[u8], target: &[u8], metadata: &[u8]) -> Vec<u8> {
    const HASH_SIZE: usize = 1 << 15;
    let mut out = Vec::from(&b"BPS1"[..]);
    encode_varint(source.len() as u64, &mut out);
    encode_varint(target.len() as u64, &mut out);
    encode_varint(metadata.len() as u64, &mut out);
    out.extend_from_slice(metadata);

    let (mut src_head, mut src_prev) = (vec![u32::MAX; HASH_SIZE], vec![u32::MAX; source.len()]);
    for i in 0..source.len().saturating_sub(3) {
        let h = hash4(&source[i..i + 4]);
        src_prev[i] = src_head[h];
        src_head[h] = i as u32;
    }
    let (mut tgt_head, mut tgt_prev) = (vec![u32::MAX; HASH_SIZE], vec![u32::MAX; target.len()]);
    let (mut literals, mut src_rel, mut tgt_rel, mut pos) = (Vec::new(), 0i64, 0i64, 0usize);

    while pos < target.len() {
        let sr = common_prefix(source.get(pos..).unwrap_or(&[]), &target[pos..]);
        let (sc_off, sc) = best_match(source, &src_head, &src_prev, &target[pos..]);
        let (mut tc_off, mut tc) = best_match(target, &tgt_head, &tgt_prev, &target[pos..]);
        if pos >= 1 && target[pos] == target[pos - 1] {
            let b = target[pos - 1];
            let rle = target[pos..].iter().take_while(|&&x| x == b).count();
            if rle >= tc {
                (tc_off, tc) = (pos - 1, rle);
            }
        }

        let step = if sr >= 1 && sr >= sc && sr >= tc {
            flush_literals(&mut literals, &mut out);
            encode_varint((sr as u64 - 1) << 2, &mut out);
            sr
        } else if sc >= 4 && sc >= tc {
            emit_copy(&mut literals, &mut out, 2, (sc_off, sc), &mut src_rel)
        } else if tc >= 4 {
            emit_copy(&mut literals, &mut out, 3, (tc_off, tc), &mut tgt_rel)
        } else {
            literals.push(target[pos]);
            1
        };

        for idx in pos..pos + step {
            if idx + 4 <= target.len() {
                let h = hash4(&target[idx..idx + 4]);
                tgt_prev[idx] = tgt_head[h];
                tgt_head[h] = idx as u32;
            }
        }
        pos += step;
    }

    flush_literals(&mut literals, &mut out);
    out.extend_from_slice(&crc32fast::hash(source).to_le_bytes());
    out.extend_from_slice(&crc32fast::hash(target).to_le_bytes());
    out.extend_from_slice(&crc32fast::hash(&out).to_le_bytes());
    out
}

fn emit_copy(
    literals: &mut Vec<u8>,
    out: &mut Vec<u8>,
    action: u64,
    (off, len): (usize, usize),
    rel: &mut i64,
) -> usize {
    flush_literals(literals, out);
    encode_varint(((len as u64 - 1) << 2) | action, out);
    let d = off as i64 - *rel;
    encode_varint((d.unsigned_abs() << 1) | u64::from(d < 0), out);
    *rel = (off + len) as i64;
    len
}

fn decode_varint(stream: &[u8], pos: &mut usize) -> Result<u64, BpsError> {
    let (mut data, mut shift) = (0u64, 1u64);
    loop {
        let b = *stream.get(*pos).ok_or(BpsError::TruncatedPatch)?;
        *pos += 1;
        data = u64::from(b & 0x7f)
            .checked_mul(shift)
            .and_then(|t| data.checked_add(t))
            .ok_or(BpsError::InvalidVarint)?;
        if (b & 0x80) != 0 {
            return Ok(data);
        }
        shift = shift.checked_mul(128).ok_or(BpsError::InvalidVarint)?;
        data = data.checked_add(shift).ok_or(BpsError::InvalidVarint)?;
    }
}

fn decode_signed(stream: &[u8], pos: &mut usize) -> Result<i64, BpsError> {
    let raw = decode_varint(stream, pos)?;
    i64::try_from(raw >> 1)
        .map(|v| if (raw & 1) != 0 { -v } else { v })
        .map_err(|_| BpsError::InvalidVarint)
}

fn encode_varint(mut n: u64, out: &mut Vec<u8>) {
    loop {
        let x = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(0x80 | x);
            return;
        }
        out.push(x);
        n -= 1;
    }
}

fn flush_literals(literals: &mut Vec<u8>, out: &mut Vec<u8>) {
    if !literals.is_empty() {
        encode_varint(((literals.len() as u64 - 1) << 2) | 1, out);
        out.extend_from_slice(literals);
        literals.clear();
    }
}

fn hash4(b: &[u8]) -> usize {
    (u32::from_le_bytes([b[0], b[1], b[2], b[3]]).wrapping_mul(2_654_435_761) >> 17) as usize
}

fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    a.iter().zip(b.iter()).take_while(|(x, y)| x == y).count()
}

fn best_match(hay: &[u8], head: &[u32], prev: &[u32], needle: &[u8]) -> (usize, usize) {
    if needle.len() < 4 || hay.len() < 4 {
        return (0, 0);
    }
    let (mut idx, mut best) = (head[hash4(&needle[..4])], (0usize, 0usize));
    for _ in 0..8 {
        if idx == u32::MAX {
            break;
        }
        let off = idx as usize;
        if hay[off..].starts_with(&needle[..4]) {
            let len = 4 + common_prefix(&hay[off + 4..], &needle[4..]);
            if len > best.1 {
                best = (off, len);
            }
        }
        idx = prev[off];
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn raw_patch(src: &[u8], tgt_len: u64, tgt_crc: u32, actions: &[u8]) -> Vec<u8> {
        let mut p = Vec::from(&b"BPS1"[..]);
        encode_varint(src.len() as u64, &mut p);
        encode_varint(tgt_len, &mut p);
        encode_varint(0, &mut p);
        p.extend_from_slice(actions);
        p.extend_from_slice(&crc32fast::hash(src).to_le_bytes());
        p.extend_from_slice(&tgt_crc.to_le_bytes());
        p.extend_from_slice(&crc32fast::hash(&p).to_le_bytes());
        p
    }

    #[test]
    fn flips_reference_vectors_match_byte_for_byte() {
        #[rustfmt::skip]
        let vectors: &[(&[u8], &[u8], &[u8])] = &[
            (b"ABCD", b"ABCD", &[66,80,83,49,132,132,128,140,165,32,23,219,165,32,23,219,200,194,120,19]),
            (b"", b"ABCD", &[66,80,83,49,128,132,128,141,65,66,67,68,0,0,0,0,165,32,23,219,72,76,13,23]),
            (b"ABCD", b"ABXY", &[66,80,83,49,132,132,128,132,133,88,89,165,32,23,219,230,135,39,17,61,125,145,180]),
            (b"0123456789ABCDEF", b"89ABCDEF01234567", &[66,80,83,49,144,144,128,158,144,158,161,181,55,60,152,184,73,215,105,121,217,235,50]),
            (b"", b"AAAAAAAAAAAA", &[66,80,83,49,128,140,128,129,65,171,128,0,0,0,0,102,67,209,99,225,156,76,141]),
        ];
        for (src, tgt, expected_bps) in vectors {
            assert_eq!(create_bps(src, tgt).as_slice(), *expected_bps);
            let out = apply_bps(src, expected_bps).unwrap();
            assert_eq!(Sha256::digest(&out), Sha256::digest(tgt));
        }
    }

    #[test]
    fn round_trip_sha256_parity_across_synthetic_diffs() {
        let base: Vec<u8> = (0..8192).map(|i| ((i * 37 + 13) & 0xff) as u8).collect();
        let mut grown = [&base[4096..], &[0x5A; 1024], &base[..4096], b"TAIL"].concat();
        grown[100..132].fill(0xFE);
        for (tgt, meta) in [
            (b"".as_slice(), b"".as_slice()),
            (&base, b""),
            (&base[512..3072], b""),
            (b"ABCDABCDABCD", b""),
            (&grown, b"meta"),
        ] {
            let patch = create_bps_with_metadata(&base, tgt, meta);
            assert_eq!(
                Sha256::digest(apply_bps(&base, &patch).unwrap()),
                Sha256::digest(tgt)
            );
        }
    }

    #[test]
    fn rejects_corrupt_patches_and_mismatched_roms() {
        let (src, tgt) = (b"ABCDEFGH", b"ABXYEFGH");
        let valid = create_bps(src, tgt);
        let (mut bad_magic, mut bad_crc) = (valid.clone(), valid.clone());
        bad_magic[0] = b'I';
        *bad_crc.last_mut().unwrap() ^= 1;
        let bad_varint = [&[0u8; 11][..], &[0x80]].concat();
        let bad_tsize_crc = crc32fast::hash(&src[..4]);
        #[rustfmt::skip]
        let cases: &[(&[u8], Vec<u8>, BpsError)] = &[
            (src, bad_magic, BpsError::InvalidMagic),
            (src, valid[..15].to_vec(), BpsError::TruncatedPatch),
            (src, bad_crc, BpsError::PatchCrcMismatch),
            (b"SHORT", valid.clone(), BpsError::SourceSizeMismatch),
            (b"XXXXXXXX", valid, BpsError::SourceCrcMismatch),
            (src, raw_patch(src, 8, crc32fast::hash(tgt) ^ 1, &[0x80 | (7 << 2)]), BpsError::TargetCrcMismatch),
            (src, raw_patch(src, 8, 0, &bad_varint), BpsError::InvalidVarint),
            (src, raw_patch(src, 8, bad_tsize_crc, &[0x80 | (3 << 2)]), BpsError::TargetSizeMismatch),
            (src, raw_patch(src, 9, 0, &[0x80 | (8 << 2)]), BpsError::OutOfBoundsSourceRead),
            (src, raw_patch(src, 4, 0, &[0x80 | ((3 << 2) | 1), b'A', b'B']), BpsError::OutOfBoundsTargetRead),
            (src, raw_patch(src, 4, 0, &[0x80 | ((3 << 2) | 2), 0x83]), BpsError::OutOfBoundsSourceCopy),
            (src, raw_patch(src, 4, 0, &[0x80 | ((3 << 2) | 3), 0x80]), BpsError::OutOfBoundsTargetCopy),
        ];
        for (s, p, err) in cases {
            assert_eq!(apply_bps(s, p), Err(err.clone()));
            assert!(!err.to_string().is_empty());
        }
    }
}
