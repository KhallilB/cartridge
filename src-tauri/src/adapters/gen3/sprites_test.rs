use super::tests::{one_colour_tile, opaque, palette, point_to, CLEAR};
use super::*;
use crate::adapters::gen3_engine::tests::retail_emerald;
use crate::sdk::GameAdapter;

const SPRITES: usize = 0x0100;
const PALETTES: usize = 0x0140;
const COLOURS: usize = 0x0180;
const OTHER_COLOURS: usize = 0x01A0;
const DATA: [usize; 3] = [0x0200, 0x0300, 0x0400];
const ROM_LEN: usize = 0x1000;

const TAG: u16 = 0x0105;
const OTHER_TAG: u16 = 0x0109;

/// What `put_sprite` writes, as distances from where it starts.
const FRAMES: usize = 0x28;
const TILES: usize = 0x40;

fn put16(rom: &mut [u8], at: usize, value: u16) {
    rom[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

/// A 16 by 16 sprite of red, green, blue and clear squares, 0xC0 bytes long.
pub(crate) fn put_sprite(rom: &mut [u8], at: usize, tag: u16) {
    for (field, value) in [(0, 0xFFFF), (2, tag), (8, 16), (10, 16)] {
        put16(rom, at + field, value);
    }
    point_to(rom, at + 28, at + FRAMES);
    point_to(rom, at + FRAMES, at + TILES);
    put16(rom, at + FRAMES + 4, 128);
    for (i, colour) in [1, 2, 3, 0].into_iter().enumerate() {
        let tile = at + TILES + i * 32;
        rom[tile..tile + 32].copy_from_slice(&one_colour_tile(colour));
    }
}

pub(crate) fn put_colours(rom: &mut [u8], entry: usize, tag: u16, at: usize) {
    point_to(rom, entry, at);
    put16(rom, entry + 4, tag);
    rom[at..at + 32].copy_from_slice(&palette());
}

fn walkers() -> (Vec<u8>, ObjectSprites) {
    let mut rom = vec![0; ROM_LEN];
    put_colours(&mut rom, PALETTES, OTHER_TAG, OTHER_COLOURS);
    rom[OTHER_COLOURS..OTHER_COLOURS + 32].fill(0xFF);
    put_colours(&mut rom, PALETTES + 8, TAG, COLOURS);
    for (i, at) in DATA.into_iter().enumerate() {
        point_to(&mut rom, SPRITES + i * 4, at);
        put_sprite(&mut rom, at, TAG);
    }
    let set = ObjectSprites {
        sprites: SPRITES,
        count: DATA.len(),
        palettes: PALETTES,
        palette_count: 2,
    };
    (rom, set)
}

/// Whether each sprite has a picture. `None` when the whole set is off.
fn drawable(rom: &[u8], set: &ObjectSprites) -> Option<Vec<bool>> {
    let config = PictureSetConfig::ObjectSprites(set.clone());
    let reader = PictureReader::open(rom, "walkers", &config).ok()?;
    let ids = 0..u32::try_from(set.count).expect("count");
    let each = ids.map(|id| {
        let has = reader.has(id);
        assert_eq!(has, reader.draw(id).is_ok(), "sprite {id}");
        has
    });
    Some(each.collect())
}

fn after(damage: impl Fn(&mut [u8])) -> Option<Vec<bool>> {
    let (mut rom, set) = walkers();
    damage(&mut rom);
    drawable(&rom, &set)
}

/// The second sprite with another size, and a frame as long as an entry can say.
fn resized(width: u16, height: u16) -> Option<Vec<bool>> {
    after(|rom| {
        put16(rom, DATA[1] + 8, width);
        put16(rom, DATA[1] + 10, height);
        put16(rom, DATA[1] + FRAMES + 4, u16::MAX);
    })
}

fn all_on() -> Option<Vec<bool>> {
    Some(vec![true; 3])
}

fn second_off() -> Option<Vec<bool>> {
    Some(vec![true, false, true])
}

#[test]
fn draws_the_first_frame_with_its_tagged_colours() {
    let (mut rom, set) = walkers();
    // The second frame would be all blue.
    let second = 0x0600;
    rom[second..second + 128].fill(0x33);
    point_to(&mut rom, DATA[0] + FRAMES + 8, second);
    put16(&mut rom, DATA[0] + FRAMES + 12, 128);

    let config = PictureSetConfig::ObjectSprites(set);
    let reader = PictureReader::open(&rom, "walkers", &config).expect("open");
    let picture = reader.draw(0).expect("draw");
    assert_eq!((picture.width, picture.height), (16, 16));
    assert_eq!(picture.rgba.len(), 16 * 16 * 4);
    let dot = |x: usize, y: usize| &picture.rgba[(y * 16 + x) * 4..][..4];
    let corners = [
        ((0, 0), (7, 7), opaque(1)),
        ((8, 0), (15, 7), opaque(2)),
        ((0, 8), (7, 15), opaque(3)),
        ((8, 8), (15, 15), CLEAR),
    ];
    for (first, last, colour) in corners {
        assert_eq!(dot(first.0, first.1), colour, "{first:?}");
        assert_eq!(dot(last.0, last.1), colour, "{last:?}");
    }

    assert!(!reader.has(3));
    let past_the_end = reader.draw(3);
    assert!(matches!(
        past_the_end,
        Err(AdapterError::UnknownPicture { .. })
    ));
}

#[test]
fn a_missing_colour_tag_turns_off_that_sprite_only() {
    assert_eq!(after(|_| {}), all_on());
    assert_eq!(after(|rom| put16(rom, DATA[1] + 2, 0x0777)), second_off());
    // The tag is listed, but its colours run past the end of the file.
    let lost = |rom: &mut [u8]| {
        put16(rom, DATA[1] + 2, OTHER_TAG);
        point_to(rom, PALETTES, ROM_LEN - 16);
    };
    assert_eq!(after(lost), second_off());
}

#[test]
fn a_frame_shorter_than_the_picture_is_refused() {
    const FRAME: usize = DATA[1] + FRAMES;
    type Damage = fn(&mut [u8]);
    let damages: [(&str, Damage); 6] = [
        ("one byte short", |rom| put16(rom, FRAME + 4, 127)),
        ("empty", |rom| put16(rom, FRAME + 4, 0)),
        ("cut off", |rom| point_to(rom, FRAME, ROM_LEN - 127)),
        ("no data", |rom| rom[FRAME..FRAME + 4].fill(0)),
        ("list cut off", |rom| {
            point_to(rom, DATA[1] + 28, ROM_LEN - 4);
        }),
        ("no list", |rom| rom[DATA[1] + 28..][..4].fill(0xFF)),
    ];
    for (what, damage) in damages {
        assert_eq!(after(damage), second_off(), "{what}");
    }
}

#[test]
fn a_size_over_128_or_not_in_eights_is_refused() {
    // The frame has room for each of these, so only the size can be at fault.
    for side in [0, 4, 12, 136] {
        assert_eq!(resized(side, 8), second_off(), "{side} wide");
        assert_eq!(resized(8, side), second_off(), "{side} high");
    }
    assert_eq!(resized(128, 8), all_on());
    assert_eq!(resized(8, 128), all_on());
}

#[test]
fn a_huge_size_is_refused_without_a_panic() {
    for (width, height) in [(0xFFF8, 0xFFF8), (u16::MAX, u16::MAX), (0xFFF8, 8)] {
        assert_eq!(resized(width, height), second_off(), "{width} by {height}");
    }
}

#[test]
fn a_table_without_its_marker_turns_off_the_set() {
    assert_eq!(after(|rom| put16(rom, DATA[2], 0xFFFE)), None);
    assert_eq!(after(|rom| rom[SPRITES + 4..SPRITES + 8].fill(0)), None);
    // The marker fits in the file, but the rest of the sprite's entry doesn't.
    let cut_off = |rom: &mut [u8]| {
        put16(rom, ROM_LEN - 2, 0xFFFF);
        point_to(rom, SPRITES, ROM_LEN - 2);
    };
    assert_eq!(after(cut_off), None);

    let (rom, set) = walkers();
    let moved = |change: fn(&mut ObjectSprites)| {
        let mut set = set.clone();
        change(&mut set);
        drawable(&rom, &set)
    };
    assert_eq!(moved(|set| set.sprites = ROM_LEN - 4), None);
    assert_eq!(moved(|set| set.palettes = ROM_LEN - 8), None);
    assert_eq!(moved(|set| set.palettes = usize::MAX), None);
}

#[test]
fn a_profile_with_wrong_sprite_tables_is_refused() {
    let load = |[sprites, count, palettes, palette_count]: [usize; 4]| {
        let text = format!(
            "[walkers]\nformat = \"object_sprites\"\nsprites = {sprites}\ncount = {count}\n\
             palettes = {palettes}\npalette_count = {palette_count}\n"
        );
        let sets = toml::from_str(&text).expect("parse");
        validate_picture_sets(&sets, ROM_LEN).is_ok()
    };
    let huge = usize::MAX / 2;
    assert!(load([SPRITES, 3, PALETTES, 2]));
    assert!(load([ROM_LEN - 12, 3, ROM_LEN - 16, 2]));
    assert!(!load([ROM_LEN - 11, 3, PALETTES, 2]));
    assert!(!load([SPRITES, 3, ROM_LEN - 15, 2]));
    assert!(!load([SPRITES, 0, PALETTES, 2]));
    assert!(!load([SPRITES, 3, PALETTES, 0]));
    assert!(!load([SPRITES, huge, PALETTES, 2]));
    assert!(!load([huge, 3, PALETTES, 2]));
}

#[test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
fn nearly_every_retail_sprite_draws() {
    let (rom, adapter) = retail_emerald();
    let config = &adapter.profile().picture_sets["map_people"];
    let PictureSetConfig::ObjectSprites(set) = config else {
        panic!("expected sprites");
    };
    let reader = PictureReader::open(&rom, "map_people", config).expect("open");
    let (mut drawn, mut short) = (0, Vec::new());
    for id in 0..u32::try_from(set.count).expect("count") {
        match adapter.picture(&rom, "map_people", id) {
            Ok(picture) => {
                let dots = usize::from(picture.width) * usize::from(picture.height);
                assert_eq!(picture.rgba.len(), dots * 4, "sprite {id}");
                let mut alphas = picture.rgba.iter().skip(3).step_by(4);
                assert!(alphas.any(|&a| a > 0), "sprite {id} is blank");
                assert!(reader.has(id), "sprite {id}");
                drawn += 1;
            }
            Err(e) => {
                assert!(
                    e.to_string().contains("first frame is shorter"),
                    "{id}: {e}"
                );
                assert!(!reader.has(id), "sprite {id}");
                short.push(id);
            }
        }
    }
    println!("{drawn} of {} sprites drawn, short: {short:?}", set.count);
    assert!(drawn * 10 >= set.count * 9);
}
