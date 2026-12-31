//! 16-colour PNG and palette files in the form the folder's own `gbagfx` reads.

use crate::adapters::gba_codec::decode_bgr555_palette;
use crate::sdk::EncodedGbaAsset;

/// Width and height from a PNG's header.
pub(super) fn size(png: &[u8]) -> Option<(u32, u32)> {
    png.get(..8).filter(|s| *s == b"\x89PNG\r\n\x1a\n")?;
    let number = |at: usize| {
        Some(u32::from_be_bytes(
            png.get(at..at.checked_add(4)?)?.try_into().ok()?,
        ))
    };
    Some((number(16)?, number(20)?))
}

fn colours(asset: &EncodedGbaAsset) -> Option<Vec<[u8; 3]>> {
    let rgba = decode_bgr555_palette(&asset.palette_bgr555).ok()?;
    let (colours, _) = rgba.as_chunks::<4>();
    Some(colours.iter().map(|&[r, g, b, _]| [r, g, b]).collect())
}

pub(super) fn encode(asset: &EncodedGbaAsset) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, asset.width, asset.height);
    encoder.set_color(png::ColorType::Indexed);
    encoder.set_depth(png::BitDepth::Four);
    encoder.set_palette(colours(asset)?.concat());
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&rows(asset)?).ok()?;
    writer.finish().ok()?;
    Some(out)
}

/// The picture's rows, two pixels a byte with the left one high, from 8 by 8 tiles that hold it low.
fn rows(asset: &EncodedGbaAsset) -> Option<Vec<u8>> {
    let (across, height) = (asset.width as usize / 8, asset.height as usize);
    let mut out = Vec::with_capacity(asset.tiles_4bpp.len());
    for y in 0..height {
        for tile in 0..across {
            let start = ((y / 8) * across + tile) * 32 + (y % 8) * 4;
            let row = asset.tiles_4bpp.get(start..start + 4)?;
            out.extend(row.iter().map(|b| b.rotate_left(4)));
        }
    }
    Some(out)
}

/// The JASC palette text `gbagfx` takes, which must use CRLF.
pub(super) fn palette(asset: &EncodedGbaAsset) -> Option<String> {
    let colours = colours(asset)?;
    let mut out = format!("JASC-PAL\r\n0100\r\n{}\r\n", colours.len());
    for [r, g, b] in colours {
        out.push_str(&format!("{r} {g} {b}\r\n"));
    }
    Some(out)
}
