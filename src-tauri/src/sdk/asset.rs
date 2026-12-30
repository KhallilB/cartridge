use serde::{Deserialize, Serialize};

const fn default_vram_safe_lz77() -> bool {
    true
}

/// How an imported image is mapped onto a 16-color GBA 4bpp palette (index 0 transparent).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum PaletteMode {
    /// Preserve exact colors (and `PLTE`/`tRNS` order for indexed PNGs); fail if > 15 opaque colors.
    #[default]
    IndexedExact,
    /// Remap opaque pixels onto the caller-supplied BGR555 palette (index 0 transparent).
    PreservePalette { palette_bgr555: Vec<u16> },
    /// Deterministically quantize opaque pixels to at most 15 colors plus transparent index 0.
    Quantize,
}

/// Raw or encoded image payload accepted by Layer 1 GBA asset codecs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "format", content = "data", rename_all = "snake_case")]
pub enum AssetInput {
    Rgba {
        width: u32,
        height: u32,
        bytes: Vec<u8>,
    },
    PngBase64(String),
}

/// Game-agnostic specification for encoding a 2D image into GBA hardware tile/palette formats.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetSpec {
    pub input: AssetInput,
    #[serde(default)]
    pub palette_mode: PaletteMode,
    #[serde(default = "default_vram_safe_lz77")]
    pub vram_safe_lz77: bool,
}

/// Hardware-ready GBA 4bpp tiles, BGR555 palette, and BIOS LZ77 (`0x10`) streams.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncodedGbaAsset {
    pub tiles_4bpp: Vec<u8>,
    pub tiles_lz77: Vec<u8>,
    pub palette_bgr555: Vec<u8>,
    pub palette_lz77: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_spec_and_encoded_asset_round_trip_as_json() {
        let specs = [
            AssetSpec {
                input: AssetInput::Rgba {
                    width: 8,
                    height: 8,
                    bytes: vec![0; 8 * 8 * 4],
                },
                palette_mode: PaletteMode::IndexedExact,
                vram_safe_lz77: true,
            },
            AssetSpec {
                input: AssetInput::PngBase64("iVBORw0KGgo=".to_string()),
                palette_mode: PaletteMode::PreservePalette {
                    palette_bgr555: vec![0x0000, 0x001F, 0x03E0],
                },
                vram_safe_lz77: false,
            },
            AssetSpec {
                input: AssetInput::PngBase64("iVBORw0KGgo=".to_string()),
                palette_mode: PaletteMode::Quantize,
                vram_safe_lz77: true,
            },
        ];

        for spec in specs {
            let json = serde_json::to_string(&spec).expect("serialize AssetSpec");
            let back: AssetSpec = serde_json::from_str(&json).expect("deserialize AssetSpec");
            assert_eq!(back, spec);
        }

        let minimal: AssetSpec =
            serde_json::from_str(r#"{"input":{"format":"png_base64","data":"AAAA"}}"#)
                .expect("deserialize minimal AssetSpec");
        assert_eq!(minimal.palette_mode, PaletteMode::IndexedExact);
        assert!(minimal.vram_safe_lz77);

        let encoded = EncodedGbaAsset {
            tiles_4bpp: vec![0x10; 32],
            tiles_lz77: vec![0x10, 0x20, 0x00, 0x00],
            palette_bgr555: vec![0x00; 32],
            palette_lz77: vec![0x10, 0x20, 0x00, 0x00],
            width: 8,
            height: 8,
        };
        let json = serde_json::to_string(&encoded).expect("serialize EncodedGbaAsset");
        let back: EncodedGbaAsset =
            serde_json::from_str(&json).expect("deserialize EncodedGbaAsset");
        assert_eq!(back, encoded);
    }
}
