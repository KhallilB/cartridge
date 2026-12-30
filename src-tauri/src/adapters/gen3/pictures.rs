use std::collections::BTreeMap;
use std::ops::Range;

use serde::Deserialize;

use crate::adapters::gba_codec::{
    add_off, codec, decode_4bpp, decode_bgr555_palette, decompress_lz77, rom_slice,
    BYTES_PER_PALETTE, LZ77_MAGIC, TILE_SIDE,
};
use crate::adapters::gen3::map::{read_u32, u16_at, u32_at};
use crate::adapters::gen3_engine::{gba_ptr_to_offset, ProfileLoadError};
use crate::sdk::{AdapterError, Picture};

/// A pointer, then two 2-byte numbers, one of which is the entry's own.
pub(crate) const ENTRY_SIZE: usize = 8;
/// The screen is 240 by 160, so a larger picture is a mistake.
const MAX_SIDE: u16 = 256;

pub(crate) const ADDRESS_SIZE: usize = 4;
/// Every sprite's entry starts with this, so a list without it is the wrong list.
const SPRITE_MARKER: u16 = 0xFFFF;
pub(crate) const SPRITE_SIZE: usize = 36;
/// A sprite gives its own size, so a larger one is damage.
const MAX_SPRITE_SIDE: u16 = 128;

/// Pictures behind a field's numbers. Each format says how its pictures are stored.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "format")]
pub enum PictureSetConfig {
    #[serde(rename = "lz77_4bpp")]
    CompressedTiles(CompressedTiles),
    #[serde(rename = "object_sprites")]
    ObjectSprites(ObjectSprites),
}

impl PictureSetConfig {
    pub(super) fn count(&self) -> usize {
        match self {
            Self::CompressedTiles(set) => set.count,
            Self::ObjectSprites(set) => set.count,
        }
    }

    pub(crate) fn reserved_spans(&self) -> [Option<Range<usize>>; 2] {
        let span = |start: usize, count: usize, size: usize| {
            count
                .checked_mul(size)
                .and_then(|len| start.checked_add(len))
                .map(|end| start..end)
        };
        match self {
            Self::CompressedTiles(set) => [
                span(set.pictures, set.count, ENTRY_SIZE),
                span(set.palettes, set.count, ENTRY_SIZE),
            ],
            Self::ObjectSprites(set) => [
                span(set.sprites, set.count, ADDRESS_SIZE),
                span(set.palettes, set.palette_count, ENTRY_SIZE),
            ],
        }
    }
}

/// Two tables of numbered entries, one for tiles and one for colours.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompressedTiles {
    pub pictures: usize,
    pub palettes: usize,
    pub count: usize,
    pub width: u16,
    pub height: u16,
}

impl CompressedTiles {
    pub(crate) fn tiles_ptr_site(&self, index: usize) -> Result<usize, AdapterError> {
        let delta = index
            .checked_mul(ENTRY_SIZE)
            .ok_or_else(|| codec("picture table index overflow"))?;
        add_off(self.pictures, delta)
    }

    pub(crate) fn palettes_ptr_site(&self, index: usize) -> Result<usize, AdapterError> {
        let delta = index
            .checked_mul(ENTRY_SIZE)
            .ok_or_else(|| codec("palette table index overflow"))?;
        add_off(self.palettes, delta)
    }

    /// Where picture `index` is stored. The size its entry gives is often wrong, so it isn't used.
    pub(crate) fn tiles_at(&self, rom: &[u8], index: usize) -> Result<usize, AdapterError> {
        entry_data(rom, self.pictures, index, 6)
    }

    pub(crate) fn colours_at(&self, rom: &[u8], index: usize) -> Result<usize, AdapterError> {
        entry_data(rom, self.palettes, index, 4)
    }

    pub(crate) fn palette_bytes(&self, rom: &[u8], index: usize) -> Result<Vec<u8>, AdapterError> {
        let colours = decompress_lz77(rom, self.colours_at(rom, index)?)?;
        colours
            .get(..BYTES_PER_PALETTE)
            .map(<[u8]>::to_vec)
            .ok_or_else(|| codec("picture has too few colours"))
    }

    pub(crate) fn palette_bgr555(
        &self,
        rom: &[u8],
        index: usize,
    ) -> Result<Vec<u16>, AdapterError> {
        bytes_to_bgr555(&self.palette_bytes(rom, index)?)
    }

    fn check(&self, rom: &[u8]) -> Result<(), AdapterError> {
        for index in 0..self.count {
            self.tiles_at(rom, index)?;
            self.colours_at(rom, index)?;
        }
        Ok(())
    }

    fn draw(&self, rom: &[u8], index: usize) -> Result<Picture, AdapterError> {
        let (width, height) = (usize::from(self.width), usize::from(self.height));
        let tiles = decompress_lz77(rom, self.tiles_at(rom, index)?)?;
        // Later frames follow the first.
        let tiles = tiles
            .get(..width * height / 2)
            .ok_or_else(|| codec("picture data is shorter than one picture"))?;
        let colours = decompress_lz77(rom, self.colours_at(rom, index)?)?;
        let colours = colours
            .get(..BYTES_PER_PALETTE)
            .ok_or_else(|| codec("picture has too few colours"))?;
        let rgba = decode_4bpp(tiles, &decode_bgr555_palette(colours)?, width / TILE_SIDE)?;
        Ok(Picture {
            width: self.width,
            height: self.height,
            rgba,
        })
    }
}

/// A list of addresses of sprites, and a table of colours that each sprite picks from by tag.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectSprites {
    pub sprites: usize,
    pub count: usize,
    pub palettes: usize,
    pub palette_count: usize,
}

/// A sprite whose size, first frame and colours are all in the file.
struct Sprite<'a> {
    width: u16,
    height: u16,
    tiles: &'a [u8],
    colours: &'a [u8],
}

/// Verified pointer sites and target offsets for one `ObjectSprites` slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ObjectSpriteLayout {
    pub(crate) width: u16,
    pub(crate) height: u16,
    pub(crate) sprite_ptr_site: usize,
    pub(crate) entry_offset: usize,
    pub(crate) frames_ptr_site: usize,
    pub(crate) frames_offset: usize,
    pub(crate) tiles_offset: usize,
    pub(crate) tiles_len: usize,
    pub(crate) palette_tag: u16,
    pub(crate) palette_entry_offset: usize,
    pub(crate) palette_offset: usize,
}

impl ObjectSprites {
    fn check(&self, rom: &[u8]) -> Result<(), AdapterError> {
        self.palette_table(rom)?;
        for index in 0..self.count {
            self.entry(rom, index)?;
        }
        Ok(())
    }

    pub(crate) fn entry_offset(&self, rom: &[u8], index: usize) -> Result<usize, AdapterError> {
        let delta = index
            .checked_mul(ADDRESS_SIZE)
            .ok_or_else(|| codec("sprite table index overflow"))?;
        let address_at = add_off(self.sprites, delta)?;
        let offset = gba_ptr_to_offset(read_u32(rom, address_at)?, rom.len())?;
        let entry = rom_slice(rom, offset, SPRITE_SIZE)?;
        if u16_at(entry, 0)? != SPRITE_MARKER {
            return Err(codec(format!("sprite {index} has no marker")));
        }
        Ok(offset)
    }

    fn entry<'a>(&self, rom: &'a [u8], index: usize) -> Result<&'a [u8], AdapterError> {
        let offset = self.entry_offset(rom, index)?;
        rom_slice(rom, offset, SPRITE_SIZE)
    }

    pub(crate) fn palette_entry_and_offset(
        &self,
        rom: &[u8],
        tag: u16,
    ) -> Result<(usize, usize), AdapterError> {
        let table = self.palette_table(rom)?;
        let (pal_idx, palette) = table
            .iter()
            .enumerate()
            .find(|&(_, &[.., low, high, _, _])| u16::from_le_bytes([low, high]) == tag)
            .ok_or_else(|| codec(format!("no colours have the tag {tag}")))?;
        let delta = pal_idx
            .checked_mul(ENTRY_SIZE)
            .ok_or_else(|| codec("palette table index overflow"))?;
        let entry_offset = add_off(self.palettes, delta)?;
        let data_offset = gba_ptr_to_offset(u32_at(palette, 0)?, rom.len())?;
        rom_slice(rom, data_offset, BYTES_PER_PALETTE)?;
        Ok((entry_offset, data_offset))
    }

    pub(crate) fn resolve_sprite(
        &self,
        rom: &[u8],
        index: usize,
    ) -> Result<ObjectSpriteLayout, AdapterError> {
        let delta = index
            .checked_mul(ADDRESS_SIZE)
            .ok_or_else(|| codec("sprite table index overflow"))?;
        let sprite_ptr_site = add_off(self.sprites, delta)?;
        let entry_offset = self.entry_offset(rom, index)?;
        let entry = rom_slice(rom, entry_offset, SPRITE_SIZE)?;
        let (width, height) = (u16_at(entry, 8)?, u16_at(entry, 10)?);
        if !whole_tiles(width, MAX_SPRITE_SIDE) || !whole_tiles(height, MAX_SPRITE_SIDE) {
            return Err(codec(format!(
                "sprite {index} can't be {width} by {height}"
            )));
        }
        let tiles_len = usize::from(width)
            .checked_mul(usize::from(height))
            .map(|px| px / 2)
            .ok_or_else(|| codec("sprite dimensions overflow"))?;
        let frames_ptr_site = add_off(entry_offset, 28)?;
        let frames_offset = gba_ptr_to_offset(u32_at(entry, 28)?, rom.len())?;
        let frame = rom_slice(rom, frames_offset, ENTRY_SIZE)?;
        if usize::from(u16_at(frame, 4)?) < tiles_len {
            return Err(codec(format!(
                "sprite {index}'s first frame is shorter than its size needs"
            )));
        }
        let tiles_offset = gba_ptr_to_offset(u32_at(frame, 0)?, rom.len())?;
        rom_slice(rom, tiles_offset, tiles_len)?;
        let palette_tag = u16_at(entry, 2)?;
        let (palette_entry_offset, palette_offset) =
            self.palette_entry_and_offset(rom, palette_tag)?;
        Ok(ObjectSpriteLayout {
            width,
            height,
            sprite_ptr_site,
            entry_offset,
            frames_ptr_site,
            frames_offset,
            tiles_offset,
            tiles_len,
            palette_tag,
            palette_entry_offset,
            palette_offset,
        })
    }

    pub(crate) fn palette_bgr555(
        &self,
        rom: &[u8],
        index: usize,
    ) -> Result<Vec<u16>, AdapterError> {
        let sprite = self.sprite(rom, index)?;
        bytes_to_bgr555(sprite.colours)
    }

    /// Checks everything a drawing needs without decoding a pixel.
    fn sprite<'a>(&self, rom: &'a [u8], index: usize) -> Result<Sprite<'a>, AdapterError> {
        let layout = self.resolve_sprite(rom, index)?;
        Ok(Sprite {
            width: layout.width,
            height: layout.height,
            tiles: rom_slice(rom, layout.tiles_offset, layout.tiles_len)?,
            colours: rom_slice(rom, layout.palette_offset, BYTES_PER_PALETTE)?,
        })
    }

    fn palette_table<'a>(&self, rom: &'a [u8]) -> Result<&'a [[u8; ENTRY_SIZE]], AdapterError> {
        let len = self
            .palette_count
            .checked_mul(ENTRY_SIZE)
            .ok_or_else(|| codec("palette table size overflow"))?;
        Ok(rom_slice(rom, self.palettes, len)?.as_chunks().0)
    }

    fn draw(&self, rom: &[u8], index: usize) -> Result<Picture, AdapterError> {
        let sprite = self.sprite(rom, index)?;
        let colours = decode_bgr555_palette(sprite.colours)?;
        let tiles_wide = usize::from(sprite.width) / TILE_SIDE;
        Ok(Picture {
            width: sprite.width,
            height: sprite.height,
            rgba: decode_4bpp(sprite.tiles, &colours, tiles_wide)?,
        })
    }
}

fn bytes_to_bgr555(raw: &[u8]) -> Result<Vec<u16>, AdapterError> {
    if raw.len() != BYTES_PER_PALETTE {
        return Err(codec(format!(
            "expected {BYTES_PER_PALETTE}-byte BGR555 palette, got {}",
            raw.len()
        )));
    }
    Ok(raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .collect())
}

/// Where entry `index`'s data starts, once the entry holds its own number and its data is compressed.
fn entry_data(
    rom: &[u8],
    table: usize,
    index: usize,
    number_at: usize,
) -> Result<usize, AdapterError> {
    let start = add_off(table, index.saturating_mul(ENTRY_SIZE))?;
    let entry = rom_slice(rom, start, ENTRY_SIZE)?;
    if usize::from(u16_at(entry, number_at)?) != index {
        return Err(codec(format!(
            "picture table entry {index} is out of order"
        )));
    }
    let data = gba_ptr_to_offset(u32_at(entry, 0)?, rom.len())?;
    if rom.get(data) != Some(&LZ77_MAGIC) {
        return Err(codec(format!(
            "picture table entry {index} has no picture data"
        )));
    }
    Ok(data)
}

/// Rejects mistakes in the profile itself. A ROM's tables are checked only when they are read.
pub(crate) fn validate_picture_sets(
    sets: &BTreeMap<String, PictureSetConfig>,
    rom_size: usize,
) -> Result<(), ProfileLoadError> {
    for (id, config) in sets {
        // Each table's start, entries and entry size.
        let tables = match config {
            PictureSetConfig::CompressedTiles(set) => [
                (set.pictures, set.count, ENTRY_SIZE),
                (set.palettes, set.count, ENTRY_SIZE),
            ],
            PictureSetConfig::ObjectSprites(set) => [
                (set.sprites, set.count, ADDRESS_SIZE),
                (set.palettes, set.palette_count, ENTRY_SIZE),
            ],
        };
        let fits = |(start, count, size): (usize, usize, usize)| {
            let len = count.checked_mul(size).filter(|&len| len > 0);
            len.and_then(|len| start.checked_add(len))
                .is_some_and(|end| end <= rom_size)
        };
        if !tables.into_iter().all(fits) {
            return Err(ProfileLoadError(format!(
                "picture set '{id}' table is empty or exceeds rom_size {rom_size}"
            )));
        }
        let PictureSetConfig::CompressedTiles(set) = config else {
            continue;
        };
        if !whole_tiles(set.width, MAX_SIDE) || !whole_tiles(set.height, MAX_SIDE) {
            return Err(ProfileLoadError(format!(
                "picture set '{id}' width and height must be multiples of 8, up to {MAX_SIDE}"
            )));
        }
    }
    Ok(())
}

fn whole_tiles(side: u16, most: u16) -> bool {
    (1..=most).contains(&side) && usize::from(side).is_multiple_of(TILE_SIDE)
}

/// A set ready to draw from. Opening it checks every entry once for all its pictures.
#[derive(Clone, Copy)]
pub(crate) struct PictureReader<'a> {
    rom: &'a [u8],
    id: &'a str,
    set: &'a PictureSetConfig,
}

impl<'a> PictureReader<'a> {
    pub(crate) fn open(
        rom: &'a [u8],
        id: &'a str,
        config: &'a PictureSetConfig,
    ) -> Result<Self, AdapterError> {
        match config {
            PictureSetConfig::CompressedTiles(set) => set.check(rom),
            PictureSetConfig::ObjectSprites(set) => set.check(rom),
        }?;
        Ok(Self {
            rom,
            id,
            set: config,
        })
    }

    pub(crate) fn id(&self) -> &'a str {
        self.id
    }

    /// Cheap enough to ask for everyone on a map.
    pub(crate) fn has(&self, picture: u32) -> bool {
        self.index(picture).is_some_and(|index| match self.set {
            PictureSetConfig::CompressedTiles(_) => true,
            PictureSetConfig::ObjectSprites(set) => set.sprite(self.rom, index).is_ok(),
        })
    }

    pub(crate) fn draw(&self, picture: u32) -> Result<Picture, AdapterError> {
        let index = self
            .index(picture)
            .ok_or_else(|| AdapterError::UnknownPicture {
                set: self.id.to_owned(),
                id: picture,
            })?;
        match self.set {
            PictureSetConfig::CompressedTiles(set) => set.draw(self.rom, index),
            PictureSetConfig::ObjectSprites(set) => set.draw(self.rom, index),
        }
    }

    pub(crate) fn palette_bgr555(&self, picture: u32) -> Result<Vec<u16>, AdapterError> {
        let index = self
            .index(picture)
            .ok_or_else(|| AdapterError::UnknownPicture {
                set: self.id.to_owned(),
                id: picture,
            })?;
        match self.set {
            PictureSetConfig::CompressedTiles(set) => set.palette_bgr555(self.rom, index),
            PictureSetConfig::ObjectSprites(set) => set.palette_bgr555(self.rom, index),
        }
    }

    fn index(&self, picture: u32) -> Option<usize> {
        let index = usize::try_from(picture).ok()?;
        (index < self.set.count()).then_some(index)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::time::Instant;

    use super::*;
    use crate::adapters::gba_platform::GbaPlatformAdapter;
    use crate::adapters::gen3_engine::tests::{
        retail_emerald, synthetic_emerald_fixture, PICTURE_TABLES_AT,
    };
    use crate::adapters::gen3_engine::{Gen3Adapter, Gen3Profile, GBA_ROM_BASE_ADDR};
    use crate::sdk::{
        BaseProvenance, EntityId, FieldValue, GameAdapter, Outcome, OutcomePicture,
        PlatformAdapter, StagedEdit,
    };

    /// Where each set's tables start in the fixture, as (pictures, palettes).
    const TRAINERS: (usize, usize) = (PICTURE_TABLES_AT, PICTURE_TABLES_AT + 24);
    const SPECIES: (usize, usize) = (PICTURE_TABLES_AT + 48, PICTURE_TABLES_AT + 72);
    const DATA_AT: usize = 0x0D80;
    const UNUSED_AT: usize = 0x0600;

    pub(super) const CLEAR: [u8; 4] = [0, 0, 0, 0];

    /// Compressed data that never refers back to earlier bytes.
    fn compress(bytes: &[u8]) -> Vec<u8> {
        let len = u32::try_from(bytes.len()).expect("length").to_le_bytes();
        let mut out = vec![0x10, len[0], len[1], len[2]];
        for eight in bytes.chunks(8) {
            out.push(0);
            out.extend_from_slice(eight);
        }
        out
    }

    /// Colour 1 is red, 2 green, 3 blue.
    pub(super) fn palette() -> Vec<u8> {
        let mut raw = vec![0; 32];
        for (i, colour) in [0x001Fu16, 0x03E0, 0x7C00].iter().enumerate() {
            raw[2 + i * 2..4 + i * 2].copy_from_slice(&colour.to_le_bytes());
        }
        raw
    }

    pub(super) fn opaque(index: u8) -> [u8; 4] {
        let mut rgba = [0, 0, 0, 255];
        rgba[usize::from(index) - 1] = 255;
        rgba
    }

    pub(super) fn one_colour_tile(index: u8) -> [u8; 32] {
        [index << 4 | index; 32]
    }

    pub(super) fn point_to(rom: &mut [u8], entry: usize, data: usize) {
        let address = GBA_ROM_BASE_ADDR + u32::try_from(data).expect("offset");
        rom[entry..entry + 4].copy_from_slice(&address.to_le_bytes());
    }

    /// The fixture with both sets drawn: picture n is one 8 by 8 tile of colour n + 1.
    fn rom_with_pictures() -> (Vec<u8>, Vec<u8>, Gen3Adapter) {
        let (base, adapter) = synthetic_emerald_fixture();
        let mut rom = base.clone();
        let mut free = DATA_AT;
        for (pictures, palettes) in [TRAINERS, SPECIES] {
            for number in 0..3u8 {
                let at = usize::from(number) * 8;
                rom[pictures + at + 4] = 32;
                rom[pictures + at + 6] = number;
                rom[palettes + at + 4] = number;
                for (entry, raw) in [
                    (pictures + at, one_colour_tile(number + 1).to_vec()),
                    (palettes + at, palette()),
                ] {
                    let data = compress(&raw);
                    rom[free..free + data.len()].copy_from_slice(&data);
                    point_to(&mut rom, entry, free);
                    free += data.len();
                }
            }
        }
        (base, rom, adapter)
    }

    /// Gives trainer picture 0 other data.
    fn replace_first_picture(rom: &mut [u8], data: &[u8]) {
        rom[UNUSED_AT..UNUSED_AT + data.len()].copy_from_slice(data);
        point_to(rom, TRAINERS.0, UNUSED_AT);
    }

    fn outcome(adapter: &Gen3Adapter, rom: &[u8]) -> Outcome {
        let view = adapter.view_entity(rom, "trainers", &EntityId::from("1"));
        view.expect("view").outcome.expect("outcome")
    }

    #[test]
    fn draws_tiles_in_reading_order_with_clear_background() {
        let mut tiles: Vec<u8> = [1, 2, 3, 0].into_iter().flat_map(one_colour_tile).collect();
        // The first tile's second row starts with one clear dot, then a green one.
        tiles[4] = 0x20;
        let colours = decode_bgr555_palette(&palette()).expect("palette");
        let rgba = decode_4bpp(&tiles, &colours, 2).expect("decode");
        assert_eq!(rgba.len(), 16 * 16 * 4);
        let dot = |x: usize, y: usize| &rgba[(y * 16 + x) * 4..][..4];

        assert_eq!(dot(0, 0), opaque(1));
        assert_eq!((dot(0, 1), dot(1, 1)), (&CLEAR[..], &opaque(2)[..]));
        assert_eq!(dot(7, 7), opaque(1));
        assert_eq!(dot(8, 0), opaque(2));
        assert_eq!(dot(7, 8), opaque(3));
        assert_eq!(dot(15, 15), CLEAR);

        for (tiles, width) in [(&tiles[..], 0), (&tiles[..], 3), (&tiles[..33], 1)] {
            assert!(decode_4bpp(tiles, &colours, width).is_err());
        }
        assert!(decode_4bpp(&tiles, &colours[..8], 2).is_err());
    }

    #[test]
    fn uses_only_the_first_frame() {
        let (_, mut rom, adapter) = rom_with_pictures();
        let frames = [one_colour_tile(3), one_colour_tile(2)].concat();
        replace_first_picture(&mut rom, &compress(&frames));

        let picture = adapter.picture(&rom, "trainers", 0).expect("picture");
        assert_eq!((picture.width, picture.height), (8, 8));
        assert_eq!(picture.rgba, opaque(3).repeat(64));
    }

    #[test]
    fn ignores_the_size_written_in_the_table() {
        let (_, mut rom, adapter) = rom_with_pictures();
        let listed = TRAINERS.0 + 8 + 4;
        rom[listed..listed + 2].copy_from_slice(&0x1000u16.to_le_bytes());

        let picture = adapter.picture(&rom, "trainers", 1).expect("picture");
        assert_eq!(picture.rgba, opaque(2).repeat(64));
    }

    #[test]
    fn an_entry_out_of_order_turns_off_the_whole_set() {
        type Damage = fn(&mut [u8]);
        let damages: [(&str, Damage); 4] = [
            ("picture number", |rom| rom[TRAINERS.0 + 8 + 6] = 2),
            ("palette number", |rom| rom[TRAINERS.1 + 8 + 4] = 2),
            ("pointer", |rom| rom[TRAINERS.0 + 8 + 3] = 0),
            ("data", |rom| rom[DATA_AT + 2 * 40] = 0x11),
        ];
        for (what, damage) in damages {
            let (base, mut rom, adapter) = rom_with_pictures();
            damage(&mut rom);
            for id in 0..3 {
                assert!(adapter.picture(&rom, "trainers", id).is_err(), "{what}");
            }
            assert!(adapter.picture(&rom, "species", 1).is_ok(), "{what}");

            let after = outcome(&adapter, &rom);
            assert_eq!(after.main.picture, None, "{what}");
            assert_eq!(after.main.title.text, "GUARD MAY", "{what}");
            assert!(adapter.name_list(&rom, "trainer_classes").is_ok());

            let platform = GbaPlatformAdapter::new();
            let base_sha = platform.probe_header(&base).expect("probe base").sha256;
            let header = platform.probe_header(&rom).expect("probe");
            let prov = Some(BaseProvenance {
                sha256: &base_sha,
                rom: &base,
            });
            let matched = adapter.match_rom_with_base(&header, &rom, prov);
            assert!(matched.is_matched(), "{what}");
            let edit = StagedEdit {
                schema_id: "trainers".into(),
                id: EntityId::from("1"),
                changes: BTreeMap::from([("trainer_pic".into(), FieldValue::U8(1))]),
            };
            assert!(adapter.stage_edit_with_base(&rom, &edit, prov).is_ok());
        }
    }

    #[test]
    fn data_shorter_than_one_picture_is_refused() {
        let (_, mut rom, adapter) = rom_with_pictures();
        replace_first_picture(&mut rom, &compress(&one_colour_tile(1)[..24]));
        assert!(adapter.picture(&rom, "trainers", 0).is_err());
        assert!(adapter.picture(&rom, "trainers", 1).is_ok());

        // Refused for its size, before 16 MB is set aside for it.
        replace_first_picture(&mut rom, &[0x10, 0xFF, 0xFF, 0xFF]);
        let refused = adapter.picture(&rom, "trainers", 0).expect_err("too big");
        assert!(refused.to_string().contains("output length"), "{refused}");
        assert!(adapter.picture(&rom, "trainers", 3).is_err());
        assert!(adapter.picture(&rom, "nope", 0).is_err());
    }

    #[test]
    fn a_record_names_only_pictures_its_sets_hold() {
        let (_, mut rom, adapter) = rom_with_pictures();
        rom[0x0800 + 4..0x0800 + 6].copy_from_slice(&1u16.to_le_bytes());
        let picture = |set: &str, id: u32, label: &str, field: &str| {
            Some(OutcomePicture {
                set: set.into(),
                id,
                label: label.into(),
                field: Some(field.into()),
            })
        };

        let may = outcome(&adapter, &rom);
        assert_eq!(
            may.main.picture,
            picture("trainers", 0, "Hiker", "trainer_pic")
        );
        assert_eq!(
            may.members[0].picture,
            picture("species", 1, "Emberfox", "party_0_species")
        );
        // Species 280 has no picture in this small set.
        assert_eq!(may.members[1].picture, None);
    }

    #[test]
    fn a_profile_with_a_wrong_picture_set_is_refused() {
        let (_, adapter) = synthetic_emerald_fixture();
        let load = |change: &dyn Fn(&mut Gen3Profile)| {
            let mut profile = adapter.profile().clone();
            change(&mut profile);
            Gen3Adapter::from_profile(profile).is_ok()
        };
        let resize = |change: fn(&mut CompressedTiles)| {
            load(&|p| {
                let set = p.picture_sets.get_mut("trainers").expect("set");
                let PictureSetConfig::CompressedTiles(set) = set else {
                    panic!("expected compressed tiles");
                };
                change(set);
            })
        };
        assert!(load(&|_| {}));
        assert!(resize(|set| set.width = 16));

        assert!(!load(&|p| {
            let trainers = p.tables.records.get_mut("trainers").expect("trainers");
            trainers.fields[0].picture = Some("nope".into());
        }));
        assert!(!load(&|p| {
            let trainers = p.tables.records.get_mut("trainers").expect("trainers");
            trainers.members.as_mut().expect("members").fields[0].picture = Some("nope".into());
        }));
        assert!(!resize(|set| set.width = 12));
        assert!(!resize(|set| set.height = 0));
        assert!(!resize(|set| set.height = 1024));
        assert!(!resize(|set| set.count = 0));
        assert!(!resize(|set| set.pictures = 0x0FF0));
        assert!(!resize(|set| set.palettes = usize::MAX));
    }
    #[test]
    #[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
    fn every_retail_picture_draws_and_every_trainer_has_theirs() {
        let (rom, adapter) = retail_emerald();
        let mut drawn = BTreeSet::new();
        for (set, count) in [("trainers", 93), ("species", 412)] {
            let start = Instant::now();
            for id in 0..count {
                let picture = adapter.picture(&rom, set, id).expect("picture");
                assert_eq!((picture.width, picture.height), (64, 64), "{set} {id}");
                assert_eq!(picture.rgba.len(), 64 * 64 * 4, "{set} {id}");
                let alphas = picture.rgba.iter().skip(3).step_by(4);
                let clear = alphas.clone().filter(|&&a| a == 0).count();
                let opaque = alphas.filter(|&&a| a == 255).count();
                assert_eq!(clear + opaque, 64 * 64, "{set} {id}");
                assert!(
                    clear > 0 && opaque > 0,
                    "{set} {id} is blank or has no gaps"
                );
                drawn.insert((set.to_owned(), id));
            }
            println!("{set}: {count} pictures in {:.1?}", start.elapsed());
            let past_the_end = adapter.picture(&rom, set, count);
            assert!(matches!(
                past_the_end,
                Err(AdapterError::UnknownPicture { .. })
            ));
        }

        let ids: Vec<EntityId> = (0..855).map(|id: u32| id.to_string().into()).collect();
        let (mut trainers, mut members) = (0, 0);
        let mut used = BTreeSet::new();
        for view in adapter.view_entities(&rom, "trainers", &ids) {
            let view = view.expect("view");
            let outcome = view.outcome.expect("outcome");
            for piece in std::iter::once(&outcome.main).chain(&outcome.members) {
                let id = view.record.id.as_str();
                let picture = piece.picture.as_ref().expect("picture");
                let field = picture.field.as_ref().expect("field");
                assert_eq!(Some(&picture.label), view.names.get(field), "trainer {id}");
                let key = (picture.set.clone(), picture.id);
                assert!(drawn.contains(&key), "trainer {id}: {key:?}");
                used.insert(key);
            }
            trainers += 1;
            members += outcome.members.len();
        }
        let used_in = |set: &str| used.iter().filter(|(s, _)| s == set).count();
        let used = (used_in("trainers"), used_in("species"));
        println!("{trainers} trainers, {members} members, pictures they use: {used:?}");
        assert_eq!((trainers, members), (855, 1825));
    }
}

#[cfg(test)]
#[path = "sprites_test.rs"]
pub(super) mod sprite_tests;
