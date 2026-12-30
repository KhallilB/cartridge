//! How GBA games store tiles and colours, whatever the game.

use std::collections::BTreeMap;
use std::io::Cursor;

use quantette::deps::palette::Srgb;
use quantette::{PaletteSize, Pipeline, QuantizeMethod};

use crate::sdk::{
    AdapterError, AssetInput, AssetSpec, AuthoringDiagnostic, DiagnosticSeverity, EncodedGbaAsset,
    PaletteMode,
};

pub(crate) const LZ77_MAGIC: u8 = 0x10;
const MAX_LZ77_OUTPUT: usize = 256 * 1024;
const LZ77_MAX_DISP: usize = 4096;
const LZ77_MIN_MATCH: usize = 3;
const LZ77_MAX_MATCH: usize = 18;
pub(crate) const TILE_SIDE: usize = 8;
pub(crate) const BYTES_PER_4BPP_TILE: usize = 32;
const COLORS_PER_PALETTE: usize = 16;
const MAX_OPAQUE_COLORS: usize = COLORS_PER_PALETTE - 1;
pub(crate) const BYTES_PER_PALETTE: usize = COLORS_PER_PALETTE * 2;
pub const MAX_ASSET_DIMENSION: u32 = 256;
pub const MAX_ASSET_PAYLOAD_BYTES: usize = 1024 * 1024;
const ALPHA_OPAQUE_THRESHOLD: u8 = 128;

/// Decompresses a GBA BIOS LZ77 (0x10) stream, failing closed on malformed input.
pub fn decompress_lz77(rom: &[u8], offset: usize) -> Result<Vec<u8>, AdapterError> {
    decompress_lz77_with_len(rom, offset).map(|(out, _)| out)
}

/// Decompresses a GBA BIOS LZ77 (0x10) stream and returns `(decompressed, compressed_len)`.
pub(crate) fn decompress_lz77_with_len(
    rom: &[u8],
    offset: usize,
) -> Result<(Vec<u8>, usize), AdapterError> {
    let hdr = rom_slice(rom, offset, 4)?;
    let magic = *hdr.first().ok_or_else(|| codec("truncated LZ77 header"))?;
    if magic != LZ77_MAGIC {
        return Err(codec(format!(
            "invalid LZ77 magic 0x{magic:02X} at 0x{offset:X}"
        )));
    }
    let b1 = *hdr.get(1).ok_or_else(|| codec("truncated LZ77 header"))?;
    let b2 = *hdr.get(2).ok_or_else(|| codec("truncated LZ77 header"))?;
    let b3 = *hdr.get(3).ok_or_else(|| codec("truncated LZ77 header"))?;
    let out_len = usize::from(b1) | (usize::from(b2) << 8) | (usize::from(b3) << 16);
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
                let p0 = *pair.first().ok_or_else(|| codec("truncated LZ77 pair"))?;
                let p1 = *pair.get(1).ok_or_else(|| codec("truncated LZ77 pair"))?;
                let len = usize::from(p0 >> 4) + 3;
                let disp = ((usize::from(p0 & 0x0F) << 8) | usize::from(p1)) + 1;
                if disp > out.len() {
                    return Err(codec(format!("LZ77 back-ref disp {disp} exceeds output")));
                }
                if out.len().checked_add(len).is_none_or(|e| e > out_len) {
                    return Err(codec("LZ77 back-ref overflows declared output length"));
                }
                for _ in 0..len {
                    let src_idx = out
                        .len()
                        .checked_sub(disp)
                        .ok_or_else(|| codec("LZ77 OOB"))?;
                    let b = *out.get(src_idx).ok_or_else(|| codec("LZ77 OOB"))?;
                    out.push(b);
                }
            }
        }
    }
    let consumed = pos
        .checked_sub(offset)
        .ok_or_else(|| codec("LZ77 length underflow"))?;
    Ok((out, consumed))
}

/// Converts packed 16-bit LE GBA BGR555 palettes to RGBA8888 (index 0 transparent).
pub fn decode_bgr555_palette(raw: &[u8]) -> Result<Vec<u8>, AdapterError> {
    if !raw.len().is_multiple_of(2) {
        return Err(codec("BGR555 palette byte length must be even"));
    }
    let mut rgba = Vec::with_capacity(raw.len() * 2);
    for (idx, &chunk) in raw.as_chunks::<2>().0.iter().enumerate() {
        let [r, g, b] = bgr555_to_rgb8(u16::from_le_bytes(chunk));
        let a = u8::from(idx % COLORS_PER_PALETTE != 0) * 255;
        rgba.extend_from_slice(&[r, g, b, a]);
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

/// Converts an 8-bit RGB triple to GBA 15-bit BGR555 (`0b0_BBBBB_GGGGG_RRRRR`).
#[inline]
pub const fn rgb8_to_bgr555(r: u8, g: u8, b: u8) -> u16 {
    ((r as u16) >> 3) | (((g as u16) >> 3) << 5) | (((b as u16) >> 3) << 10)
}

#[inline]
const fn bgr555_to_rgb8(c: u16) -> [u8; 3] {
    let r = c & 0x1F;
    let g = (c >> 5) & 0x1F;
    let b = (c >> 10) & 0x1F;
    [
        ((r << 3) | (r >> 2)) as u8,
        ((g << 3) | (g >> 2)) as u8,
        ((b << 3) | (b >> 2)) as u8,
    ]
}

/// Converts RGBA8888 palette entries into packed 16-bit LE GBA BGR555 bytes.
pub fn encode_bgr555_palette(rgba: &[u8]) -> Result<Vec<u8>, AdapterError> {
    if !rgba.len().is_multiple_of(4) {
        return Err(codec("RGBA palette byte length must be a multiple of 4"));
    }
    let mut out = Vec::with_capacity(rgba.len() / 2);
    for px in rgba.as_chunks::<4>().0 {
        out.extend_from_slice(&rgb8_to_bgr555(px[0], px[1], px[2]).to_le_bytes());
    }
    Ok(out)
}

/// Packs 4-bit palette indices (`0..16`) in scanline order into GBA 8x8 4bpp tiles.
pub fn encode_4bpp(indices: &[u8], width: usize, height: usize) -> Result<Vec<u8>, AdapterError> {
    if width == 0
        || height == 0
        || !width.is_multiple_of(TILE_SIDE)
        || !height.is_multiple_of(TILE_SIDE)
    {
        return Err(codec("4bpp dimensions must be positive multiples of 8"));
    }
    if width.checked_mul(height) != Some(indices.len()) {
        return Err(codec("4bpp index buffer length does not match dimensions"));
    }
    let tiles_wide = width / TILE_SIDE;
    let tiles_high = height / TILE_SIDE;
    let mut out = Vec::with_capacity(tiles_wide * tiles_high * BYTES_PER_4BPP_TILE);
    for ty in 0..tiles_high {
        for tx in 0..tiles_wide {
            for line in 0..TILE_SIDE {
                let y = ty
                    .checked_mul(TILE_SIDE)
                    .and_then(|v| v.checked_add(line))
                    .ok_or_else(|| codec("4bpp row offset overflow"))?;
                let row_start = y
                    .checked_mul(width)
                    .and_then(|v| tx.checked_mul(TILE_SIDE).and_then(|x| v.checked_add(x)))
                    .ok_or_else(|| codec("4bpp pixel offset overflow"))?;
                for pair in 0..4 {
                    let left_idx = row_start
                        .checked_add(pair * 2)
                        .ok_or_else(|| codec("4bpp index overflow"))?;
                    let right_idx = left_idx
                        .checked_add(1)
                        .ok_or_else(|| codec("4bpp index overflow"))?;
                    let left = *indices
                        .get(left_idx)
                        .ok_or_else(|| codec("4bpp index out of bounds"))?;
                    let right = *indices
                        .get(right_idx)
                        .ok_or_else(|| codec("4bpp index out of bounds"))?;
                    if left >= COLORS_PER_PALETTE as u8 || right >= COLORS_PER_PALETTE as u8 {
                        return Err(codec("4bpp palette index exceeds 15"));
                    }
                    out.push(left | (right << 4));
                }
            }
        }
    }
    Ok(out)
}

/// Compresses `data` into a GBA BIOS LZ77 (`0x10`) stream; `vram_safe` enforces `distance >= 2`.
pub fn compress_lz77(data: &[u8], vram_safe: bool) -> Result<Vec<u8>, AdapterError> {
    if data.is_empty() || data.len() > MAX_LZ77_OUTPUT {
        return Err(codec(format!(
            "LZ77 input length {} out of bounds (1..={MAX_LZ77_OUTPUT})",
            data.len()
        )));
    }
    let min_disp = if vram_safe { 2 } else { 1 };
    let len = data.len();
    let mut out = Vec::with_capacity(len + 4);
    out.push(LZ77_MAGIC);
    out.push((len & 0xFF) as u8);
    out.push(((len >> 8) & 0xFF) as u8);
    out.push(((len >> 16) & 0xFF) as u8);

    let mut pos = 0usize;
    let mut group = Vec::with_capacity(16);
    while pos < len {
        let mut flags = 0u8;
        group.clear();
        for bit in 0..8 {
            if pos >= len {
                break;
            }
            let max_match = LZ77_MAX_MATCH.min(len - pos);
            let mut best_len = 0usize;
            let mut best_disp = 0usize;
            if max_match >= LZ77_MIN_MATCH && pos >= min_disp {
                let max_disp = pos.min(LZ77_MAX_DISP);
                for disp in min_disp..=max_disp {
                    let mut mlen = 0usize;
                    while mlen < max_match {
                        let cur_idx = pos
                            .checked_add(mlen)
                            .ok_or_else(|| codec("LZ77 cursor overflow"))?;
                        let ref_idx = pos
                            .checked_sub(disp)
                            .and_then(|base| base.checked_add(mlen))
                            .ok_or_else(|| codec("LZ77 back-ref overflow"))?;
                        let Some(&cur) = data.get(cur_idx) else {
                            break;
                        };
                        let Some(&prev) = data.get(ref_idx) else {
                            break;
                        };
                        if cur != prev {
                            break;
                        }
                        mlen += 1;
                    }
                    if mlen >= LZ77_MIN_MATCH && mlen > best_len {
                        best_len = mlen;
                        best_disp = disp;
                        if best_len == max_match {
                            break;
                        }
                    }
                }
            }
            if best_len >= LZ77_MIN_MATCH {
                flags |= 0x80 >> bit;
                let encoded_disp = best_disp - 1;
                let b0 = (((best_len - LZ77_MIN_MATCH) as u8) << 4) | ((encoded_disp >> 8) as u8);
                let b1 = (encoded_disp & 0xFF) as u8;
                group.push(b0);
                group.push(b1);
                pos = pos
                    .checked_add(best_len)
                    .ok_or_else(|| codec("LZ77 cursor overflow"))?;
            } else {
                let byte = *data
                    .get(pos)
                    .ok_or_else(|| codec("LZ77 literal out of bounds"))?;
                group.push(byte);
                pos = pos
                    .checked_add(1)
                    .ok_or_else(|| codec("LZ77 cursor overflow"))?;
            }
        }
        out.push(flags);
        out.extend_from_slice(&group);
    }
    Ok(out)
}

/// Decodes and encodes a game-agnostic `AssetSpec` into hardware GBA 4bpp, BGR555, and LZ77 data.
pub fn encode_gba_asset(spec: &AssetSpec) -> Result<EncodedGbaAsset, Vec<AuthoringDiagnostic>> {
    let decoded = decode_asset_input(&spec.input, &spec.palette_mode)?;
    let (width, height) = decoded.dimensions();
    let (palette_u16, indices) = match &spec.palette_mode {
        PaletteMode::IndexedExact => map_indexed_exact(decoded)?,
        PaletteMode::PreservePalette { palette_bgr555 } => {
            let rgba = decoded.into_rgba();
            map_preserve_palette(&rgba, palette_bgr555)?
        }
        PaletteMode::Quantize => {
            let rgba = decoded.into_rgba();
            map_quantized(&rgba)
        }
    };

    let mut palette_bgr555 = Vec::with_capacity(BYTES_PER_PALETTE);
    for color in palette_u16 {
        palette_bgr555.extend_from_slice(&color.to_le_bytes());
    }
    let encode_err = |path: &str, err: AdapterError| {
        vec![asset_diag(
            "ASSET_ENCODE_FAILED",
            path,
            err.to_string(),
            BTreeMap::new(),
            "Verify image dimensions are multiples of 8 and encoded data fits GBA LZ77 limits.",
        )]
    };
    let tiles_4bpp = encode_4bpp(&indices, width as usize, height as usize)
        .map_err(|err| encode_err("/input", err))?;
    let tiles_lz77 = compress_lz77(&tiles_4bpp, spec.vram_safe_lz77)
        .map_err(|err| encode_err("/vram_safe_lz77", err))?;
    let palette_lz77 = compress_lz77(&palette_bgr555, spec.vram_safe_lz77)
        .map_err(|err| encode_err("/vram_safe_lz77", err))?;

    Ok(EncodedGbaAsset {
        tiles_4bpp,
        tiles_lz77,
        palette_bgr555,
        palette_lz77,
        width,
        height,
    })
}

enum DecodedImage {
    Indexed {
        width: u32,
        height: u32,
        palette_rgb: Vec<[u8; 3]>,
        trns: Option<Vec<u8>>,
        indices: Vec<u8>,
    },
    Rgba {
        width: u32,
        height: u32,
        bytes: Vec<u8>,
    },
}

impl DecodedImage {
    const fn dimensions(&self) -> (u32, u32) {
        match self {
            Self::Indexed { width, height, .. } | Self::Rgba { width, height, .. } => {
                (*width, *height)
            }
        }
    }

    fn into_rgba(self) -> Vec<u8> {
        match self {
            Self::Rgba { bytes, .. } => bytes,
            Self::Indexed {
                palette_rgb,
                trns,
                indices,
                ..
            } => {
                let mut rgba = Vec::with_capacity(indices.len() * 4);
                for idx in indices {
                    let i = usize::from(idx);
                    let rgb = palette_rgb.get(i).copied().unwrap_or([0, 0, 0]);
                    let alpha = trns.as_ref().and_then(|t| t.get(i).copied()).unwrap_or(255);
                    rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], alpha]);
                }
                rgba
            }
        }
    }
}

fn asset_diag(
    code: &str,
    field_path: &str,
    message: impl Into<String>,
    constraints: BTreeMap<String, String>,
    suggested_fix: &str,
) -> AuthoringDiagnostic {
    AuthoringDiagnostic {
        code: code.to_string(),
        severity: DiagnosticSeverity::Error,
        resource_ref: None,
        field_path: Some(field_path.to_string()),
        message: message.into(),
        constraints,
        suggested_fix: Some(suggested_fix.to_string()),
    }
}

fn validate_dimensions(width: u32, height: u32) -> Result<(), Vec<AuthoringDiagnostic>> {
    if width == 0
        || height == 0
        || width > MAX_ASSET_DIMENSION
        || height > MAX_ASSET_DIMENSION
        || !width.is_multiple_of(TILE_SIDE as u32)
        || !height.is_multiple_of(TILE_SIDE as u32)
    {
        let mut constraints = BTreeMap::new();
        constraints.insert("width".to_string(), width.to_string());
        constraints.insert("height".to_string(), height.to_string());
        constraints.insert("tile_multiple".to_string(), TILE_SIDE.to_string());
        constraints.insert("max_dimension".to_string(), MAX_ASSET_DIMENSION.to_string());
        return Err(vec![asset_diag(
            "INVALID_TILE_DIMENSIONS",
            "/input",
            format!(
                "image dimensions {width}x{height} must be non-zero multiples of {TILE_SIDE} and at most {MAX_ASSET_DIMENSION}x{MAX_ASSET_DIMENSION}"
            ),
            constraints,
            "Resize or pad the image so width and height are multiples of 8 within 8..=256 pixels.",
        )]);
    }
    Ok(())
}

fn decode_asset_input(
    input: &AssetInput,
    palette_mode: &PaletteMode,
) -> Result<DecodedImage, Vec<AuthoringDiagnostic>> {
    match input {
        AssetInput::Rgba {
            width,
            height,
            bytes,
        } => {
            if bytes.len() > MAX_ASSET_PAYLOAD_BYTES {
                return Err(vec![payload_too_large_diag(bytes.len())]);
            }
            validate_dimensions(*width, *height)?;
            let expected = (*width as usize) * (*height as usize) * 4;
            if bytes.len() != expected {
                let mut constraints = BTreeMap::new();
                constraints.insert("expected_bytes".to_string(), expected.to_string());
                constraints.insert("actual_bytes".to_string(), bytes.len().to_string());
                return Err(vec![asset_diag(
                    "INVALID_ASSET_INPUT",
                    "/input/data/bytes",
                    format!(
                        "RGBA buffer length {} does not match {}x{}x4 ({expected} bytes)",
                        bytes.len(),
                        width,
                        height
                    ),
                    constraints,
                    "Supply exactly width * height * 4 RGBA8888 bytes.",
                )]);
            }
            Ok(DecodedImage::Rgba {
                width: *width,
                height: *height,
                bytes: bytes.clone(),
            })
        }
        AssetInput::PngBase64(encoded) => {
            let png_bytes = decode_base64(encoded)?;
            decode_png(
                &png_bytes,
                matches!(palette_mode, PaletteMode::IndexedExact),
            )
        }
    }
}

fn payload_too_large_diag(actual: usize) -> AuthoringDiagnostic {
    let mut constraints = BTreeMap::new();
    constraints.insert("actual_bytes".to_string(), actual.to_string());
    constraints.insert("max_bytes".to_string(), MAX_ASSET_PAYLOAD_BYTES.to_string());
    asset_diag(
        "ASSET_PAYLOAD_TOO_LARGE",
        "/input",
        format!("asset payload size {actual} bytes exceeds {MAX_ASSET_PAYLOAD_BYTES}-byte limit"),
        constraints,
        "Reduce the image dimensions or re-encode the PNG under 1 MiB.",
    )
}

fn input_err(message: impl Into<String>, suggested_fix: &str) -> Vec<AuthoringDiagnostic> {
    vec![asset_diag(
        "INVALID_ASSET_INPUT",
        "/input/data",
        message,
        BTreeMap::new(),
        suggested_fix,
    )]
}

fn decode_base64(input: &str) -> Result<Vec<u8>, Vec<AuthoringDiagnostic>> {
    const B64_FIX: &str = "Provide a valid RFC 4648 base64-encoded PNG payload.";
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() || !clean.len().is_multiple_of(4) {
        return Err(input_err(
            "PNG base64 payload is empty or has invalid length",
            B64_FIX,
        ));
    }
    let decoded_bound = (clean.len() / 4) * 3;
    if decoded_bound > MAX_ASSET_PAYLOAD_BYTES + 2 {
        return Err(vec![payload_too_large_diag(decoded_bound)]);
    }
    let val = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(decoded_bound);
    let chunks = clean.as_chunks::<4>().0;
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_last = idx + 1 == chunks.len();
        let pad = if chunk[3] == b'=' {
            if chunk[2] == b'=' {
                2
            } else {
                1
            }
        } else {
            0
        };
        if pad > 0 && !is_last {
            return Err(input_err(
                "unexpected '=' padding before end of base64 payload",
                B64_FIX,
            ));
        }
        let (Some(a), Some(b), Some(c), Some(d)) = (
            val(chunk[0]),
            val(chunk[1]),
            if pad == 2 { Some(0) } else { val(chunk[2]) },
            if pad >= 1 { Some(0) } else { val(chunk[3]) },
        ) else {
            return Err(input_err(
                "invalid base64 character in PNG payload",
                B64_FIX,
            ));
        };
        out.push((a << 2) | (b >> 4));
        if pad < 2 {
            out.push((b << 4) | (c >> 2));
        }
        if pad == 0 {
            out.push((c << 6) | d);
        }
    }
    if out.len() > MAX_ASSET_PAYLOAD_BYTES {
        return Err(vec![payload_too_large_diag(out.len())]);
    }
    Ok(out)
}

fn read_png_frame(
    reader: &mut png::Reader<Cursor<&[u8]>>,
) -> Result<(Vec<u8>, png::ColorType), Vec<AuthoringDiagnostic>> {
    let buf_len = reader.output_buffer_size().ok_or_else(|| {
        input_err(
            "PNG frame buffer size overflow",
            "Supply a valid PNG within 256x256 pixels.",
        )
    })?;
    let mut raw = vec![0u8; buf_len];
    let frame = reader.next_frame(&mut raw).map_err(|err| {
        input_err(
            format!("failed to decode PNG: {err}"),
            "Supply a valid 8-bit indexed or RGBA PNG image.",
        )
    })?;
    raw.truncate(frame.buffer_size());
    Ok((raw, frame.color_type))
}

fn decode_png(
    raw_png: &[u8],
    preserve_indexed: bool,
) -> Result<DecodedImage, Vec<AuthoringDiagnostic>> {
    if raw_png.len() > MAX_ASSET_PAYLOAD_BYTES {
        return Err(vec![payload_too_large_diag(raw_png.len())]);
    }
    let png_err = |err: png::DecodingError| {
        input_err(
            format!("failed to decode PNG: {err}"),
            "Supply a valid 8-bit indexed or RGBA PNG image.",
        )
    };

    let mut probe = png::Decoder::new(Cursor::new(raw_png));
    probe.set_transformations(png::Transformations::IDENTITY);
    let mut reader = probe.read_info().map_err(png_err)?;
    let width = reader.info().width;
    let height = reader.info().height;
    let color_type = reader.info().color_type;
    let bit_depth = reader.info().bit_depth;
    validate_dimensions(width, height)?;

    if preserve_indexed && color_type == png::ColorType::Indexed {
        let palette_rgb: Vec<[u8; 3]> = reader
            .info()
            .palette
            .as_deref()
            .unwrap_or_default()
            .as_chunks::<3>()
            .0
            .to_vec();
        let trns = reader.info().trns.as_deref().map(<[u8]>::to_vec);
        let (raw, _) = read_png_frame(&mut reader)?;
        let indices = unpack_indexed_rows(&raw, width, height, bit_depth)?;
        if indices.iter().any(|&i| usize::from(i) >= palette_rgb.len()) {
            return Err(input_err(
                "indexed PNG references a palette entry beyond PLTE length",
                "Re-export the indexed PNG with a valid PLTE chunk.",
            ));
        }
        return Ok(DecodedImage::Indexed {
            width,
            height,
            palette_rgb,
            trns,
            indices,
        });
    }

    let mut decoder = png::Decoder::new(Cursor::new(raw_png));
    decoder.set_transformations(
        png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info().map_err(png_err)?;
    let (raw, frame_color) = read_png_frame(&mut reader)?;
    let bytes = expand_frame_to_rgba(&raw, frame_color)?;
    if bytes.len() != (width as usize) * (height as usize) * 4 {
        return Err(input_err(
            "decoded PNG frame size does not match image dimensions",
            "Re-export the PNG file.",
        ));
    }
    Ok(DecodedImage::Rgba {
        width,
        height,
        bytes,
    })
}

fn unpack_indexed_rows(
    raw: &[u8],
    width: u32,
    height: u32,
    bit_depth: png::BitDepth,
) -> Result<Vec<u8>, Vec<AuthoringDiagnostic>> {
    let w = width as usize;
    let h = height as usize;
    let bpp = match bit_depth {
        png::BitDepth::One => 1usize,
        png::BitDepth::Two => 2,
        png::BitDepth::Four => 4,
        png::BitDepth::Eight => 8,
        png::BitDepth::Sixteen => {
            return Err(vec![asset_diag(
                "INVALID_ASSET_INPUT",
                "/input/data",
                "16-bit indexed PNG is not supported",
                BTreeMap::new(),
                "Export the indexed PNG with 1, 2, 4, or 8 bits per pixel.",
            )]);
        }
    };
    let truncated = || {
        vec![asset_diag(
            "INVALID_ASSET_INPUT",
            "/input/data",
            "truncated indexed PNG image data",
            BTreeMap::new(),
            "Re-export the PNG file.",
        )]
    };
    let row_bytes = w.checked_mul(bpp).ok_or_else(truncated)?.div_ceil(8);
    let expected_len = row_bytes.checked_mul(h).ok_or_else(truncated)?;
    if raw.len() < expected_len {
        return Err(truncated());
    }
    let pixel_count = w.checked_mul(h).ok_or_else(truncated)?;
    if bpp == 8 {
        return raw
            .get(..pixel_count)
            .map(<[u8]>::to_vec)
            .ok_or_else(truncated);
    }
    let mask = (1u8 << bpp) - 1;
    let mut out = Vec::with_capacity(pixel_count);
    for row in 0..h {
        let start = row.checked_mul(row_bytes).ok_or_else(truncated)?;
        let end = start.checked_add(row_bytes).ok_or_else(truncated)?;
        let slice = raw.get(start..end).ok_or_else(truncated)?;
        for x in 0..w {
            let bit_pos = x.checked_mul(bpp).ok_or_else(truncated)?;
            let byte = *slice.get(bit_pos / 8).ok_or_else(truncated)?;
            let shift = 8 - bpp - (bit_pos % 8);
            out.push((byte >> shift) & mask);
        }
    }
    Ok(out)
}

fn expand_frame_to_rgba(
    raw: &[u8],
    color_type: png::ColorType,
) -> Result<Vec<u8>, Vec<AuthoringDiagnostic>> {
    match color_type {
        png::ColorType::Rgba => Ok(raw.to_vec()),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((raw.len() / 3) * 4);
            for rgb in raw.as_chunks::<3>().0 {
                out.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            }
            Ok(out)
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(raw.len() * 2);
            for ga in raw.as_chunks::<2>().0 {
                out.extend_from_slice(&[ga[0], ga[0], ga[0], ga[1]]);
            }
            Ok(out)
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(raw.len() * 4);
            for &g in raw {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            Ok(out)
        }
        png::ColorType::Indexed => Err(vec![asset_diag(
            "INVALID_ASSET_INPUT",
            "/input/data",
            "unexpected unexpanded indexed PNG frame",
            BTreeMap::new(),
            "Supply a valid indexed or RGBA PNG image.",
        )]),
    }
}

fn palette_limit_diag(opaque_count: usize) -> AuthoringDiagnostic {
    let mut constraints = BTreeMap::new();
    constraints.insert("opaque_colors".to_string(), opaque_count.to_string());
    constraints.insert(
        "max_opaque_colors".to_string(),
        MAX_OPAQUE_COLORS.to_string(),
    );
    asset_diag(
        "PALETTE_COLOR_LIMIT_EXCEEDED",
        "/palette_mode",
        format!(
            "image uses {opaque_count} opaque colors, exceeding the GBA 4bpp limit of {MAX_OPAQUE_COLORS} opaque colors (+ 1 transparent)"
        ),
        constraints,
        "Switch palette_mode to 'quantize' or reduce the source image to at most 15 opaque colors.",
    )
}

fn map_indexed_exact(
    decoded: DecodedImage,
) -> Result<([u16; COLORS_PER_PALETTE], Vec<u8>), Vec<AuthoringDiagnostic>> {
    match decoded {
        DecodedImage::Indexed {
            palette_rgb,
            trns,
            indices,
            ..
        } => {
            let is_transparent = |i: usize| {
                trns.as_ref()
                    .is_some_and(|t| t.get(i).copied().unwrap_or(255) < ALPHA_OPAQUE_THRESHOLD)
            };
            let invalid_index = || {
                vec![asset_diag(
                    "INVALID_ASSET_INPUT",
                    "/input/data",
                    "indexed PNG pixel references a missing palette entry",
                    BTreeMap::new(),
                    "Re-export the PNG with a valid PLTE chunk covering all pixel indices.",
                )]
            };
            if is_transparent(0) && palette_rgb.len() <= COLORS_PER_PALETTE {
                let mut pal = [0u16; COLORS_PER_PALETTE];
                for (slot, rgb) in pal.iter_mut().zip(palette_rgb.iter()) {
                    *slot = rgb8_to_bgr555(rgb[0], rgb[1], rgb[2]);
                }
                let mapped = indices
                    .into_iter()
                    .map(|idx| {
                        if usize::from(idx) >= palette_rgb.len() {
                            Err(invalid_index())
                        } else if is_transparent(usize::from(idx)) {
                            Ok(0)
                        } else {
                            Ok(idx)
                        }
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                return Ok((pal, mapped));
            }

            // Reserve slot 0 as transparent and map only referenced opaque entries in PLTE order.
            let mut referenced = vec![false; palette_rgb.len()];
            for &idx in &indices {
                let slot = referenced
                    .get_mut(usize::from(idx))
                    .ok_or_else(invalid_index)?;
                *slot = true;
            }
            let mut pal = [0u16; COLORS_PER_PALETTE];
            let mut remap = vec![0u8; palette_rgb.len()];
            let mut opaque_slots = 0usize;
            for (i, ((rgb, &is_ref), remap_slot)) in palette_rgb
                .iter()
                .zip(referenced.iter())
                .zip(remap.iter_mut())
                .enumerate()
            {
                if is_transparent(i) {
                    if i == 0 {
                        pal[0] = rgb8_to_bgr555(rgb[0], rgb[1], rgb[2]);
                    }
                    *remap_slot = 0;
                } else if is_ref {
                    opaque_slots += 1;
                    if let Some(pal_slot) = pal.get_mut(opaque_slots) {
                        *pal_slot = rgb8_to_bgr555(rgb[0], rgb[1], rgb[2]);
                        *remap_slot = opaque_slots as u8;
                    }
                }
            }
            if opaque_slots > MAX_OPAQUE_COLORS {
                return Err(vec![palette_limit_diag(opaque_slots)]);
            }
            let mapped = indices
                .into_iter()
                .map(|i| remap.get(usize::from(i)).copied().ok_or_else(invalid_index))
                .collect::<Result<Vec<_>, _>>()?;
            Ok((pal, mapped))
        }
        DecodedImage::Rgba { bytes, .. } => {
            let mut pal = [0u16; COLORS_PER_PALETTE];
            let mut color_to_slot: BTreeMap<u16, u8> = BTreeMap::new();
            let mut indices = Vec::with_capacity(bytes.len() / 4);
            let mut distinct_opaque = 0usize;
            for px in bytes.as_chunks::<4>().0 {
                if px[3] < ALPHA_OPAQUE_THRESHOLD {
                    indices.push(0);
                    continue;
                }
                let bgr = rgb8_to_bgr555(px[0], px[1], px[2]);
                if let Some(&slot) = color_to_slot.get(&bgr) {
                    indices.push(slot);
                } else {
                    distinct_opaque += 1;
                    if distinct_opaque <= MAX_OPAQUE_COLORS {
                        let slot = distinct_opaque as u8;
                        pal[distinct_opaque] = bgr;
                        color_to_slot.insert(bgr, slot);
                        indices.push(slot);
                    } else {
                        color_to_slot.insert(bgr, 0);
                    }
                }
            }
            if distinct_opaque > MAX_OPAQUE_COLORS {
                return Err(vec![palette_limit_diag(distinct_opaque)]);
            }
            Ok((pal, indices))
        }
    }
}

fn nearest_palette_slot(rgb: [u8; 3], candidates: &[[u8; 3]]) -> u8 {
    let mut best_idx = 0usize;
    let mut best_dist = u32::MAX;
    for (i, cand) in candidates.iter().enumerate() {
        let dr = i32::from(rgb[0]) - i32::from(cand[0]);
        let dg = i32::from(rgb[1]) - i32::from(cand[1]);
        let db = i32::from(rgb[2]) - i32::from(cand[2]);
        let dist = (dr * dr + dg * dg + db * db) as u32;
        if dist < best_dist {
            best_dist = dist;
            best_idx = i;
        }
    }
    (best_idx + 1) as u8
}

fn map_preserve_palette(
    rgba: &[u8],
    caller_palette: &[u16],
) -> Result<([u16; COLORS_PER_PALETTE], Vec<u8>), Vec<AuthoringDiagnostic>> {
    if caller_palette.is_empty() || caller_palette.len() > COLORS_PER_PALETTE {
        let mut constraints = BTreeMap::new();
        constraints.insert("palette_len".to_string(), caller_palette.len().to_string());
        constraints.insert("max_len".to_string(), COLORS_PER_PALETTE.to_string());
        return Err(vec![asset_diag(
            "INVALID_PALETTE",
            "/palette_mode/palette_bgr555",
            format!(
                "caller palette has {} entries; expected 1..={COLORS_PER_PALETTE}",
                caller_palette.len()
            ),
            constraints,
            "Provide between 1 and 16 BGR555 colors (index 0 is transparent).",
        )]);
    }
    let mut pal = [0u16; COLORS_PER_PALETTE];
    for (i, &c) in caller_palette.iter().enumerate() {
        pal[i] = c & 0x7FFF;
    }
    let opaque_candidates: Vec<[u8; 3]> = caller_palette
        .iter()
        .skip(1)
        .map(|&c| bgr555_to_rgb8(c))
        .collect();

    let mut indices = Vec::with_capacity(rgba.len() / 4);
    for px in rgba.as_chunks::<4>().0 {
        if px[3] < ALPHA_OPAQUE_THRESHOLD {
            indices.push(0);
            continue;
        }
        if opaque_candidates.is_empty() {
            return Err(vec![asset_diag(
                "INVALID_PALETTE",
                "/palette_mode/palette_bgr555",
                "caller palette has no opaque slots (index 0 is reserved for transparency)",
                BTreeMap::new(),
                "Provide at least 2 BGR555 colors so opaque pixels can map onto slots 1..15.",
            )]);
        }
        indices.push(nearest_palette_slot(
            [px[0], px[1], px[2]],
            &opaque_candidates,
        ));
    }
    Ok((pal, indices))
}

fn map_quantized(rgba: &[u8]) -> ([u16; COLORS_PER_PALETTE], Vec<u8>) {
    let mut pal = [0u16; COLORS_PER_PALETTE];
    let opaque_srgb: Vec<Srgb<u8>> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[3] >= ALPHA_OPAQUE_THRESHOLD)
        .map(|px| Srgb::new(px[0], px[1], px[2]))
        .collect();
    if opaque_srgb.is_empty() {
        return (pal, vec![0u8; rgba.len() / 4]);
    }

    let Ok(pipeline) = Pipeline::new()
        .palette_size(PaletteSize::from_u8_clamped(MAX_OPAQUE_COLORS as u8))
        .quantize_method(QuantizeMethod::Wu)
        .ditherer(None)
        .dedup(false)
        .input_slice(&opaque_srgb)
    else {
        return (pal, vec![0u8; rgba.len() / 4]);
    };
    let quantized = pipeline.output_srgb8_palette();

    let mut opaque_candidates = Vec::with_capacity(MAX_OPAQUE_COLORS);
    for color in quantized.into_vec() {
        let bgr = rgb8_to_bgr555(color.red, color.green, color.blue);
        if !pal[1..=opaque_candidates.len()].contains(&bgr)
            && opaque_candidates.len() < MAX_OPAQUE_COLORS
        {
            opaque_candidates.push(bgr555_to_rgb8(bgr));
            pal[opaque_candidates.len()] = bgr;
        }
    }

    let mut indices = Vec::with_capacity(rgba.len() / 4);
    for px in rgba.as_chunks::<4>().0 {
        if px[3] < ALPHA_OPAQUE_THRESHOLD {
            indices.push(0);
        } else {
            indices.push(nearest_palette_slot(
                [px[0], px[1], px[2]],
                &opaque_candidates,
            ));
        }
    }
    (pal, indices)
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

    fn base64_encode_test(input: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
        for chunk in input.chunks(3) {
            let b0 = u32::from(chunk[0]);
            let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
            let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
            let triple = (b0 << 16) | (b1 << 8) | b2;
            out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
            out.push(if chunk.len() > 1 {
                TABLE[((triple >> 6) & 0x3F) as usize] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                TABLE[(triple & 0x3F) as usize] as char
            } else {
                '='
            });
        }
        out
    }

    fn make_indexed_png(
        width: u32,
        height: u32,
        palette: &[[u8; 3]],
        trns: Option<&[u8]>,
        indices: &[u8],
    ) -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut buf, width, height);
            encoder.set_color(png::ColorType::Indexed);
            encoder.set_depth(png::BitDepth::Eight);
            let flat_palette: Vec<u8> = palette.iter().flatten().copied().collect();
            encoder.set_palette(flat_palette);
            if let Some(alpha) = trns {
                encoder.set_trns(alpha.to_vec());
            }
            let mut writer = encoder.write_header().expect("write indexed png header");
            writer.write_image_data(indices).expect("write indexed png");
        }
        buf
    }

    fn make_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut buf, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().expect("write rgba png header");
            writer.write_image_data(rgba).expect("write rgba png");
        }
        buf
    }

    /// Parses an LZ77 (0x10) stream and returns every `(len, disp)` back-reference.
    fn lz77_backrefs(stream: &[u8]) -> Vec<(usize, usize)> {
        let out_len =
            usize::from(stream[1]) | (usize::from(stream[2]) << 8) | (usize::from(stream[3]) << 16);
        let mut pos = 4;
        let mut produced = 0;
        let mut refs = Vec::new();
        while produced < out_len {
            let flags = stream[pos];
            pos += 1;
            for bit in 0..8 {
                if produced >= out_len {
                    break;
                }
                if (flags & (0x80 >> bit)) == 0 {
                    pos += 1;
                    produced += 1;
                } else {
                    let b0 = stream[pos];
                    let b1 = stream[pos + 1];
                    pos += 2;
                    let len = usize::from(b0 >> 4) + 3;
                    let disp = ((usize::from(b0 & 0x0F) << 8) | usize::from(b1)) + 1;
                    refs.push((len, disp));
                    produced += len;
                }
            }
        }
        refs
    }

    #[test]
    fn encodes_bgr555_palette_and_4bpp_tiles_with_exact_decode_parity() {
        let rgba_pal = [
            255u8, 0, 0, 0, // slot 0 (transparent)
            0, 255, 0, 255, // slot 1
            0, 0, 255, 255, // slot 2
            255, 255, 0, 255, // slot 3
        ];
        let encoded_pal = encode_bgr555_palette(&rgba_pal).expect("encode palette");
        assert_eq!(
            encoded_pal,
            vec![0x1F, 0x00, 0xE0, 0x03, 0x00, 0x7C, 0xFF, 0x03]
        );
        assert_eq!(
            decode_bgr555_palette(&encoded_pal).expect("decode palette"),
            rgba_pal
        );
        assert!(matches!(
            encode_bgr555_palette(&[0, 1, 2]),
            Err(AdapterError::CodecError(_))
        ));

        // 16x8 (2 tiles wide, 1 tile high) pattern exercising tile order and nibble packing.
        let mut indices = vec![0u8; 16 * 8];
        for y in 0..8 {
            for x in 0..16 {
                indices[y * 16 + x] = ((x + y) % 4) as u8;
            }
        }
        let tiles = encode_4bpp(&indices, 16, 8).expect("encode 4bpp");
        assert_eq!(tiles.len(), 2 * BYTES_PER_4BPP_TILE);
        // Tile 0, row 0, pixels (0,0)=0 and (1,0)=1 -> low nibble 0, high nibble 1 => 0x10.
        assert_eq!(tiles[0], 0x10);
        // Tile 1 starts at byte 32; pixel (8,0)=0 and (9,0)=1 => 0x10.
        assert_eq!(tiles[32], 0x10);

        let mut full_pal = vec![0u8; BYTES_PER_PALETTE];
        full_pal[..encoded_pal.len()].copy_from_slice(&encoded_pal);
        let decoded_pal = decode_bgr555_palette(&full_pal).expect("decode full pal");
        let decoded_rgba = decode_4bpp(&tiles, &decoded_pal, 2).expect("decode 4bpp");
        let expected_rgba: Vec<u8> = indices
            .iter()
            .flat_map(|&idx| {
                let off = usize::from(idx) * 4;
                decoded_pal[off..off + 4].iter().copied()
            })
            .collect();
        assert_eq!(decoded_rgba, expected_rgba);
    }

    #[test]
    fn compresses_lz77_vram_safe_with_disp_ge_2_and_exact_round_trip() {
        let mut payload = vec![0xAAu8; 64];
        payload.extend_from_slice(b"ABABABABABABABAB");
        payload.extend((0u8..32).map(|i| i.wrapping_mul(7)));

        let vram_compressed = compress_lz77(&payload, true).expect("vram-safe compress");
        assert_eq!(vram_compressed[0], LZ77_MAGIC);
        assert!(vram_compressed.len() < payload.len());
        let refs = lz77_backrefs(&vram_compressed);
        assert!(
            !refs.is_empty(),
            "expected back-references in repetitive input"
        );
        assert!(
            refs.iter().all(|&(_len, disp)| disp >= 2),
            "VRAM-safe LZ77 must never emit disp == 1, got {refs:?}"
        );
        assert_eq!(
            decompress_lz77(&vram_compressed, 0).expect("decompress vram-safe"),
            payload
        );

        let non_vram = compress_lz77(&payload, false).expect("non-vram compress");
        assert_eq!(
            decompress_lz77(&non_vram, 0).expect("decompress non-vram"),
            payload
        );
        assert!(matches!(
            compress_lz77(&[], true),
            Err(AdapterError::CodecError(_))
        ));
    }

    #[test]
    fn encode_gba_asset_round_trips_all_three_palette_modes() {
        use crate::sdk::{AssetInput, AssetSpec, PaletteMode};

        // 1. IndexedExact with indexed PNG preserving PLTE/tRNS order.
        let plte = [
            [0xFF, 0x00, 0xFF], // slot 0: transparent key
            [0xF8, 0x00, 0x00], // slot 1: red
            [0x00, 0xF8, 0x00], // slot 2: green
            [0x00, 0x00, 0xF8], // slot 3: blue
        ];
        let trns = [0u8, 255, 255, 255];
        let idx_pixels: Vec<u8> = (0..64).map(|i| (i % 4) as u8).collect();
        let png_bytes = make_indexed_png(8, 8, &plte, Some(&trns), &idx_pixels);
        let indexed_spec = AssetSpec {
            input: AssetInput::PngBase64(base64_encode_test(&png_bytes)),
            palette_mode: PaletteMode::IndexedExact,
            vram_safe_lz77: true,
        };
        let encoded = encode_gba_asset(&indexed_spec).expect("encode indexed exact");
        assert_eq!((encoded.width, encoded.height), (8, 8));
        assert_eq!(
            decompress_lz77(&encoded.tiles_lz77, 0).expect("lz77 tiles"),
            encoded.tiles_4bpp
        );
        assert_eq!(
            decompress_lz77(&encoded.palette_lz77, 0).expect("lz77 palette"),
            encoded.palette_bgr555
        );
        // Verify PLTE order preserved in slots 0..4.
        assert_eq!(
            u16::from_le_bytes([encoded.palette_bgr555[0], encoded.palette_bgr555[1]]),
            0x7C1F
        );
        assert_eq!(
            u16::from_le_bytes([encoded.palette_bgr555[2], encoded.palette_bgr555[3]]),
            0x001F
        );
        assert_eq!(
            u16::from_le_bytes([encoded.palette_bgr555[4], encoded.palette_bgr555[5]]),
            0x03E0
        );
        assert_eq!(
            u16::from_le_bytes([encoded.palette_bgr555[6], encoded.palette_bgr555[7]]),
            0x7C00
        );
        let pal_rgba = decode_bgr555_palette(&encoded.palette_bgr555).expect("decode pal");
        let decoded = decode_4bpp(&encoded.tiles_4bpp, &pal_rgba, 1).expect("decode 4bpp");
        for (px_i, &slot) in idx_pixels.iter().enumerate() {
            let got = &decoded[px_i * 4..px_i * 4 + 4];
            let exp_off = usize::from(slot) * 4;
            assert_eq!(got, &pal_rgba[exp_off..exp_off + 4]);
        }

        // 2. PreservePalette remapping onto caller BGR555 palette (index 0 transparent).
        let caller_pal = vec![0x0000u16, 0x001F, 0x03E0, 0x7C00];
        let mut rgba = vec![0u8; 8 * 8 * 4];
        for i in 0..64 {
            let px = match i % 4 {
                0 => [10, 20, 30, 0],    // transparent -> index 0
                1 => [240, 12, 8, 255],  // near red -> index 1
                2 => [10, 245, 14, 255], // near green -> index 2
                _ => [8, 16, 250, 255],  // near blue -> index 3
            };
            rgba[i * 4..i * 4 + 4].copy_from_slice(&px);
        }
        let preserve_spec = AssetSpec {
            input: AssetInput::Rgba {
                width: 8,
                height: 8,
                bytes: rgba,
            },
            palette_mode: PaletteMode::PreservePalette {
                palette_bgr555: caller_pal,
            },
            vram_safe_lz77: true,
        };
        let preserved = encode_gba_asset(&preserve_spec).expect("encode preserve palette");
        let pal_rgba = decode_bgr555_palette(&preserved.palette_bgr555).expect("decode pal");
        let decoded = decode_4bpp(&preserved.tiles_4bpp, &pal_rgba, 1).expect("decode 4bpp");
        for i in 0..64 {
            let got = &decoded[i * 4..i * 4 + 4];
            let expected = match i % 4 {
                0 => [0, 0, 0, 0],
                1 => [255, 0, 0, 255],
                2 => [0, 255, 0, 255],
                _ => [0, 0, 255, 255],
            };
            assert_eq!(got, expected);
        }

        // 3. Quantize reducing 32 distinct opaque colors + transparency into <=15+1 deterministically.
        let mut rich_rgba = vec![0u8; 8 * 8 * 4];
        for i in 0..64 {
            let px = if i % 8 == 0 {
                [0, 0, 0, 0]
            } else {
                let c = (i * 4) as u8;
                [c, 255 - c, (i as u8).wrapping_mul(19), 255]
            };
            rich_rgba[i * 4..i * 4 + 4].copy_from_slice(&px);
        }
        let rich_png = make_rgba_png(8, 8, &rich_rgba);
        let quant_spec = AssetSpec {
            input: AssetInput::PngBase64(base64_encode_test(&rich_png)),
            palette_mode: PaletteMode::Quantize,
            vram_safe_lz77: true,
        };
        let quantized = encode_gba_asset(&quant_spec).expect("encode quantize");
        assert_eq!(quantized.tiles_4bpp.len(), BYTES_PER_4BPP_TILE);
        assert_eq!(quantized.palette_bgr555.len(), BYTES_PER_PALETTE);
        let pal_rgba = decode_bgr555_palette(&quantized.palette_bgr555).expect("decode pal");
        let decoded = decode_4bpp(&quantized.tiles_4bpp, &pal_rgba, 1).expect("decode 4bpp");
        for i in 0..64 {
            let expected_alpha = if i % 8 == 0 { 0 } else { 255 };
            assert_eq!(decoded[i * 4 + 3], expected_alpha);
        }
    }

    #[test]
    fn encode_gba_asset_emits_structured_diagnostics_on_invalid_inputs() {
        use crate::sdk::{AssetInput, AssetSpec, DiagnosticSeverity, PaletteMode};

        // Non-8px dimensions -> INVALID_TILE_DIMENSIONS + suggested_fix
        let bad_dim = AssetSpec {
            input: AssetInput::Rgba {
                width: 10,
                height: 8,
                bytes: vec![0; 10 * 8 * 4],
            },
            palette_mode: PaletteMode::IndexedExact,
            vram_safe_lz77: true,
        };
        let diags = encode_gba_asset(&bad_dim).expect_err("reject non-8px width");
        assert_eq!(diags[0].code, "INVALID_TILE_DIMENSIONS");
        assert_eq!(diags[0].severity, DiagnosticSeverity::Error);
        assert!(diags[0].suggested_fix.is_some());

        // >256px dimensions -> INVALID_TILE_DIMENSIONS + suggested_fix
        let huge_dim = AssetSpec {
            input: AssetInput::Rgba {
                width: 264,
                height: 8,
                bytes: vec![0; 264 * 8 * 4],
            },
            palette_mode: PaletteMode::IndexedExact,
            vram_safe_lz77: true,
        };
        let diags = encode_gba_asset(&huge_dim).expect_err("reject >256 width");
        assert_eq!(diags[0].code, "INVALID_TILE_DIMENSIONS");
        assert!(diags[0].suggested_fix.is_some());

        // >1 MiB payload -> rejected with suggested_fix
        let huge_b64 = AssetSpec {
            input: AssetInput::PngBase64("A".repeat(1024 * 1024 + 4)),
            palette_mode: PaletteMode::IndexedExact,
            vram_safe_lz77: true,
        };
        let diags = encode_gba_asset(&huge_b64).expect_err("reject >1 MiB payload");
        assert_eq!(diags[0].severity, DiagnosticSeverity::Error);
        assert!(diags[0].suggested_fix.is_some());

        // >15 opaque colors in IndexedExact -> PALETTE_COLOR_LIMIT_EXCEEDED + suggested_fix
        let mut too_many = vec![0u8; 8 * 8 * 4];
        for i in 0..20 {
            let r = ((i * 12) & 0xF8) as u8;
            let g = (((20 - i) * 12) & 0xF8) as u8;
            too_many[i * 4..i * 4 + 4].copy_from_slice(&[r, g, 0x80, 255]);
        }
        let limit_spec = AssetSpec {
            input: AssetInput::Rgba {
                width: 8,
                height: 8,
                bytes: too_many,
            },
            palette_mode: PaletteMode::IndexedExact,
            vram_safe_lz77: true,
        };
        let diags = encode_gba_asset(&limit_spec).expect_err("reject >15 opaque colors");
        assert_eq!(diags[0].code, "PALETTE_COLOR_LIMIT_EXCEEDED");
        assert_eq!(diags[0].severity, DiagnosticSeverity::Error);
        assert!(diags[0].suggested_fix.is_some());
    }

    #[test]
    fn indexed_png_without_trns_keeps_index_zero_opaque() {
        use crate::sdk::{AssetInput, AssetSpec, PaletteMode};

        let plte = [
            [0xF8, 0x00, 0x00], // index 0: opaque red
            [0x00, 0xF8, 0x00], // index 1: opaque green
        ];
        let idx_pixels: Vec<u8> = (0..64).map(|i| (i % 2) as u8).collect();
        let png_bytes = make_indexed_png(8, 8, &plte, None, &idx_pixels);
        let spec = AssetSpec {
            input: AssetInput::PngBase64(base64_encode_test(&png_bytes)),
            palette_mode: PaletteMode::IndexedExact,
            vram_safe_lz77: true,
        };
        let encoded = encode_gba_asset(&spec).expect("encode opaque indexed png");
        let pal_rgba = decode_bgr555_palette(&encoded.palette_bgr555).expect("decode pal");
        let decoded = decode_4bpp(&encoded.tiles_4bpp, &pal_rgba, 1).expect("decode 4bpp");
        for (i, &src_idx) in idx_pixels.iter().enumerate() {
            let got = &decoded[i * 4..i * 4 + 4];
            let expected = if src_idx == 0 {
                [255, 0, 0, 255]
            } else {
                [0, 255, 0, 255]
            };
            assert_eq!(got, expected, "pixel {i} must remain opaque");
        }
    }

    #[test]
    fn indexed_png_with_padded_256_plte_counts_only_referenced_entries() {
        use crate::sdk::{AssetInput, AssetSpec, PaletteMode};

        let mut plte = vec![[0x10u8, 0x20, 0x30]; 256];
        plte[10] = [0xF8, 0x00, 0x00]; // referenced opaque red
        plte[200] = [0x00, 0x00, 0xF8]; // referenced opaque blue
        let idx_pixels: Vec<u8> = (0..64).map(|i| if i % 2 == 0 { 10 } else { 200 }).collect();
        let png_bytes = make_indexed_png(8, 8, &plte, None, &idx_pixels);
        let spec = AssetSpec {
            input: AssetInput::PngBase64(base64_encode_test(&png_bytes)),
            palette_mode: PaletteMode::IndexedExact,
            vram_safe_lz77: true,
        };
        let encoded = encode_gba_asset(&spec).expect("padded 256-entry PLTE with 2 used colors");
        // Relative PLTE order preserved: slot 1 = plte[10] (red), slot 2 = plte[200] (blue).
        assert_eq!(
            u16::from_le_bytes([encoded.palette_bgr555[2], encoded.palette_bgr555[3]]),
            0x001F
        );
        assert_eq!(
            u16::from_le_bytes([encoded.palette_bgr555[4], encoded.palette_bgr555[5]]),
            0x7C00
        );
        let pal_rgba = decode_bgr555_palette(&encoded.palette_bgr555).expect("decode pal");
        let decoded = decode_4bpp(&encoded.tiles_4bpp, &pal_rgba, 1).expect("decode 4bpp");
        for i in 0..64 {
            let expected = if i % 2 == 0 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
            assert_eq!(&decoded[i * 4..i * 4 + 4], expected);
        }
    }
}
