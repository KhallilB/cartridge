//! How GBA games store tiles and colours, whatever the game.

use crate::sdk::AdapterError;

pub(crate) const LZ77_MAGIC: u8 = 0x10;
const MAX_LZ77_OUTPUT: usize = 256 * 1024;
pub(crate) const TILE_SIDE: usize = 8;
pub(crate) const BYTES_PER_4BPP_TILE: usize = 32;
const COLORS_PER_PALETTE: usize = 16;
pub(crate) const BYTES_PER_PALETTE: usize = COLORS_PER_PALETTE * 2;

/// Decompresses a GBA BIOS LZ77 (0x10) stream, failing closed on malformed input.
pub fn decompress_lz77(rom: &[u8], offset: usize) -> Result<Vec<u8>, AdapterError> {
    let hdr = rom_slice(rom, offset, 4)?;
    if hdr[0] != LZ77_MAGIC {
        return Err(codec(format!(
            "invalid LZ77 magic 0x{:02X} at 0x{offset:X}",
            hdr[0]
        )));
    }
    let out_len = usize::from(hdr[1]) | (usize::from(hdr[2]) << 8) | (usize::from(hdr[3]) << 16);
    if out_len == 0 || out_len > MAX_LZ77_OUTPUT {
        return Err(codec(format!("invalid LZ77 output length {out_len}")));
    }
    let mut out = Vec::with_capacity(out_len);
    let mut pos = add_off(offset, 4)?;
    while out.len() < out_len {
        let flags = *rom
            .get(pos)
            .ok_or_else(|| codec("truncated LZ77 flag byte"))?;
        pos = add_off(pos, 1)?;
        for bit in 0..8 {
            if out.len() >= out_len {
                break;
            }
            if (flags & (0x80 >> bit)) == 0 {
                let b = *rom
                    .get(pos)
                    .ok_or_else(|| codec("truncated LZ77 literal"))?;
                pos = add_off(pos, 1)?;
                out.push(b);
            } else {
                let end = add_off(pos, 2)?;
                let pair = rom
                    .get(pos..end)
                    .ok_or_else(|| codec("truncated LZ77 back-ref"))?;
                pos = end;
                let len = usize::from(pair[0] >> 4) + 3;
                let disp = ((usize::from(pair[0] & 0x0F) << 8) | usize::from(pair[1])) + 1;
                if disp > out.len() {
                    return Err(codec(format!("LZ77 back-ref disp {disp} exceeds output")));
                }
                if out.len().checked_add(len).is_none_or(|e| e > out_len) {
                    return Err(codec("LZ77 back-ref overflows declared output length"));
                }
                for _ in 0..len {
                    let b = *out.get(out.len() - disp).ok_or_else(|| codec("LZ77 OOB"))?;
                    out.push(b);
                }
            }
        }
    }
    Ok(out)
}

/// Converts packed 16-bit LE GBA BGR555 palettes to RGBA8888 (index 0 transparent).
pub fn decode_bgr555_palette(raw: &[u8]) -> Result<Vec<u8>, AdapterError> {
    if !raw.len().is_multiple_of(2) {
        return Err(codec("BGR555 palette byte length must be even"));
    }
    let expand = |c: u16| -> u8 { ((c << 3) | (c >> 2)) as u8 };
    let mut rgba = Vec::with_capacity(raw.len() * 2);
    for (idx, &chunk) in raw.as_chunks::<2>().0.iter().enumerate() {
        let c = u16::from_le_bytes(chunk);
        let a = u8::from(idx % COLORS_PER_PALETTE != 0) * 255;
        rgba.extend_from_slice(&[
            expand(c & 0x1F),
            expand((c >> 5) & 0x1F),
            expand((c >> 10) & 0x1F),
            a,
        ]);
    }
    Ok(rgba)
}

/// Draws 8 by 8 tiles in rows of `tiles_wide`. Each byte holds two dots, the left one in its low half.
pub fn decode_4bpp(
    tiles: &[u8],
    palette_rgba: &[u8],
    tiles_wide: usize,
) -> Result<Vec<u8>, AdapterError> {
    let count = tiles.len() / BYTES_PER_4BPP_TILE;
    if count == 0
        || tiles_wide == 0
        || !tiles.len().is_multiple_of(BYTES_PER_4BPP_TILE)
        || !count.is_multiple_of(tiles_wide)
    {
        return Err(codec("tiles don't fill whole rows"));
    }
    let colours = palette_rgba.as_chunks::<4>().0;
    let colour = |index: u8| {
        colours
            .get(usize::from(index))
            .ok_or_else(|| codec(format!("palette has no colour {index}")))
    };
    let mut rgba = Vec::with_capacity(tiles.len().saturating_mul(8));
    // Can't overflow: a row is never longer than `tiles`.
    for row in tiles.chunks_exact(tiles_wide * BYTES_PER_4BPP_TILE) {
        for line in 0..TILE_SIDE {
            for tile in row.as_chunks::<BYTES_PER_4BPP_TILE>().0 {
                for pair in tile.as_chunks::<4>().0.get(line).into_iter().flatten() {
                    rgba.extend_from_slice(colour(pair & 0x0F)?);
                    rgba.extend_from_slice(colour(pair >> 4)?);
                }
            }
        }
    }
    Ok(rgba)
}

pub(crate) fn rom_slice(rom: &[u8], offset: usize, len: usize) -> Result<&[u8], AdapterError> {
    offset
        .checked_add(len)
        .and_then(|end| rom.get(offset..end))
        .ok_or(AdapterError::OutOfBounds {
            offset,
            len,
            rom_len: rom.len(),
        })
}

pub(crate) fn add_off(base: usize, delta: usize) -> Result<usize, AdapterError> {
    base.checked_add(delta)
        .ok_or_else(|| codec("offset overflow"))
}

pub(crate) fn codec(msg: impl Into<String>) -> AdapterError {
    AdapterError::CodecError(msg.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decompresses_valid_lz77_and_rejects_malformed_streams() {
        let stream = [0x10u8, 0x08, 0x00, 0x00, 0x20, b'A', b'B', 0x30, 0x01];
        assert_eq!(
            decompress_lz77(&stream, 0).expect("valid LZ77"),
            b"ABABABAB"
        );

        for bad in [
            &[0x11u8, 0x04, 0x00, 0x00, 0x00, 1, 2, 3, 4][..],
            &[0x10u8, 0x00, 0x00, 0x00][..],
            &[0x10u8, 0x08, 0x00, 0x00, 0x00, b'A', b'B'][..],
            &[0x10u8, 0x04, 0x00, 0x00, 0x80, 0x00, 0x05][..],
            &[0x10u8, 0x04, 0x00, 0x00, 0x20, b'A', b'B', 0x30, 0x01][..],
        ] {
            assert!(matches!(
                decompress_lz77(bad, 0),
                Err(AdapterError::CodecError(_))
            ));
        }
    }

    #[test]
    fn decodes_bgr555_palette_with_transparent_index_zero() {
        let mut raw = vec![0u8; 32];
        raw[0..2].copy_from_slice(&0x001Fu16.to_le_bytes());
        raw[2..4].copy_from_slice(&0x03E0u16.to_le_bytes());
        raw[4..6].copy_from_slice(&0x7C00u16.to_le_bytes());
        let rgba = decode_bgr555_palette(&raw).expect("decode palette");
        assert_eq!(rgba.len(), 64);
        assert_eq!(&rgba[0..4], &[255, 0, 0, 0]);
        assert_eq!(&rgba[4..8], &[0, 255, 0, 255]);
        assert_eq!(&rgba[8..12], &[0, 0, 255, 255]);
    }
}
