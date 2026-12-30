//! Which squares of a map are solid, and who and what stands on it.

use crate::adapters::gen3::event_lists::{DOORS, DOOR_SIZE, OBJECT_EVENT_SIZE, SIGNS, SIGN_SIZE};
use crate::adapters::gen3::events::{
    resolve_event_list, resolve_object_events, resolve_trainer_from_script, FixedBattle,
    MapEventsConfig,
};
use crate::adapters::gen3::map::*;
use crate::adapters::gen3::map_names::MapNames;
use crate::adapters::gen3::names::NameReader;
use crate::adapters::gen3::outcome::shown_or_number;
use crate::adapters::gen3::pictures::PictureReader;
use crate::adapters::gen3_engine::Gen3Profile;
use crate::sdk::*;

/// The bits of a square that say whether it can be walked on. Any of them makes it solid.
const COLLISION_BITS: u16 = 0x0C00;

/// What it takes to describe the people on a map.
pub(crate) struct People<'a> {
    cfg: &'a MapEventsConfig,
    /// How many trainers there are to link to.
    trainers: usize,
    /// `None` when the profile has no set, or the set fails its check.
    sprites: Option<PictureReader<'a>>,
    sprite_names: Option<NameReader<'a>>,
}

impl<'a> People<'a> {
    pub(crate) fn open(
        rom: &'a [u8],
        profile: &'a Gen3Profile,
        cfg: &'a MapEventsConfig,
        trainers: usize,
    ) -> Self {
        let set = cfg.sprite_picture.as_ref();
        let set = set.and_then(|id| profile.picture_sets.get_key_value(id));
        let list = cfg.sprite_names.as_ref();
        let list = list.and_then(|id| profile.name_lists.get(id));
        Self {
            cfg,
            trainers,
            sprites: set.and_then(|(id, set)| PictureReader::open(rom, id, set).ok()),
            sprite_names: list.and_then(|list| NameReader::open(rom, list).ok()),
        }
    }

    fn picture(&self, sprite: u8) -> Option<OutcomePicture> {
        let picked_later = |from| sprite >= from;
        if self.cfg.runtime_sprites_from.is_some_and(picked_later) {
            return None;
        }
        let id = u32::from(sprite);
        let set = self.sprites.filter(|set| set.has(id))?;
        Some(OutcomePicture {
            set: set.id().to_owned(),
            id,
            label: shown_or_number(self.sprite_names.as_ref(), id),
            field: Some("graphics_id".into()),
        })
    }
}

pub(crate) fn map_look(
    rom: &[u8],
    maps: &MapTableConfig,
    people: Option<&People<'_>>,
    names: &MapNames,
    can_edit_doors: bool,
    id: &EntityId,
) -> Result<MapLook, AdapterError> {
    let (bank, index) = parse_map_id(id, maps)?;
    let layout = read_layout(rom, map_header(rom, maps, bank, index)?)?;
    let side = |n: u32| u16::try_from(n).map_err(|_| codec("map is too large"));
    let (width, height) = (side(layout.width)?, side(layout.height)?);

    let mut marks = match people {
        Some(people) => people_on(rom, maps, people, names, (bank, index))?,
        None => Vec::new(),
    };
    // Nothing else reads these two lists, so damage in one hides only what it holds.
    let list = |list| resolve_event_list(rom, maps, bank, index, list).unwrap_or_default();
    let doors = list(&DOORS).1.as_chunks::<DOOR_SIZE>().0;
    marks.extend(
        doors
            .iter()
            .map(|door| door_mark(door, maps, names, can_edit_doors)),
    );
    let signs = list(&SIGNS).1.as_chunks::<SIGN_SIZE>().0;
    marks.extend(signs.iter().filter_map(sign_mark));
    marks.retain(|mark| mark.x < width && mark.y < height);

    Ok(MapLook {
        map: record_ref("maps", format!("{bank}:{index}")),
        name: names.map_name(bank, index),
        width,
        height,
        rows: rows(layout.grid, usize::from(width)),
        marks,
    })
}

fn rows(grid: &[u8], width: usize) -> Vec<String> {
    let square = |&word: &[u8; 2]| match u16::from_le_bytes(word) & COLLISION_BITS {
        0 => '.',
        _ => '#',
    };
    let squares = grid.as_chunks::<2>().0;
    let rows = squares.chunks(width.max(1));
    rows.map(|row| row.iter().map(square).collect()).collect()
}

pub(super) fn record_ref(schema_id: &str, id: String) -> RecordRef {
    RecordRef {
        schema_id: schema_id.into(),
        id: id.into(),
    }
}

fn people_on(
    rom: &[u8],
    maps: &MapTableConfig,
    people: &People<'_>,
    names: &MapNames,
    (bank, index): (usize, usize),
) -> Result<Vec<MapMark>, AdapterError> {
    let (_, stored) = resolve_object_events(rom, maps, bank, index)?;
    let stored = stored.as_chunks::<OBJECT_EVENT_SIZE>().0.iter();
    let mark = |(nth, person)| person_mark(rom, people, names, (bank, index, nth), person);
    stored.enumerate().map(mark).collect()
}

/// One person, even when they stand outside the map.
pub(super) fn person_mark(
    rom: &[u8],
    people: &People<'_>,
    names: &MapNames,
    (bank, index, nth): (usize, usize, usize),
    person: &[u8; OBJECT_EVENT_SIZE],
) -> Result<MapMark, AdapterError> {
    let cfg = people.cfg;
    let script = u32_at(person, 0x10)?;
    let (_, battle) = resolve_trainer_from_script(rom, script, cfg, people.trainers);
    let fight = |b: &FixedBattle| record_ref(&cfg.linked_trainer_schema, b.trainer.to_string());
    Ok(MapMark {
        kind: MarkKind::Person,
        name: names.person_name(person[0], battle.as_ref()),
        x: u16_at(person, 4)?,
        y: u16_at(person, 6)?,
        record: Some(record_ref("map_events", format!("{bank}:{index}:{nth}"))),
        linked: battle.as_ref().map(fight),
        picture: people.picture(person[1]),
        reach: reach(cfg, u16_at(person, 0x0C)?, u16_at(person, 0x0E)?, person[9]),
        leads_to: None,
        note: None,
    })
}

/// `None` for anyone who won't start a fight, or whose movement the profile doesn't list.
fn reach(cfg: &MapEventsConfig, trainer_type: u16, squares: u16, movement: u8) -> Option<Reach> {
    if !cfg.sight_types.contains(&trainer_type) || !(1..=cfg.max_sight).contains(&squares) {
        return None;
    }
    let directions = if cfg.sight_all_ways_types.contains(&trainer_type) {
        use Direction::{Down, Left, Right, Up};
        vec![Up, Down, Left, Right]
    } else {
        let listed = cfg.directions.iter().find(|d| d.moves.contains(&movement));
        listed?.look.clone()
    };
    Some(Reach {
        squares,
        directions,
    })
}

/// Something shown that has no record to change. A place left of or above the map reads as far
/// past its other edge, so it is dropped with the rest that fall outside.
fn fixed_mark(kind: MarkKind, name: &str, [x0, x1, y0, y1]: [u8; 4], note: String) -> MapMark {
    MapMark {
        kind,
        name: name.into(),
        x: u16::from_le_bytes([x0, x1]),
        y: u16::from_le_bytes([y0, y1]),
        record: None,
        linked: None,
        picture: None,
        reach: None,
        leads_to: None,
        note: Some(note),
    }
}

fn door_mark(
    door: &[u8; DOOR_SIZE],
    maps: &MapTableConfig,
    names: &MapNames,
    can_edit: bool,
) -> MapMark {
    let &[x0, x1, y0, y1, _, _, index, bank] = door;
    let (bank, index) = (usize::from(bank), usize::from(index));
    // Some doors get their map while the game runs, and hold a number no map has.
    let known = maps.bank_sizes.get(bank).is_some_and(|&n| index < n);
    let goes_to = known.then(|| format!("Goes to {}.", names.map_name(bank, index)));
    let fixed = (!can_edit).then(|| "Doors can't be changed yet.".to_owned());
    let words: Vec<_> = goes_to.into_iter().chain(fixed).collect();
    let mark = fixed_mark(MarkKind::Door, "Door", [x0, x1, y0, y1], words.join(" "));
    MapMark {
        leads_to: known.then(|| format!("{bank}:{index}").into()),
        note: mark.note.filter(|note| !note.is_empty()),
        ..mark
    }
}

fn sign_mark(sign: &[u8; SIGN_SIZE]) -> Option<MapMark> {
    let &[x0, x1, y0, y1, _, kind, ..] = sign;
    let (kind, name, note) = match kind {
        0..=4 => (MarkKind::Sign, "Sign", "Signs can't be changed yet."),
        7 => (
            MarkKind::Item,
            "Hidden item",
            "Hidden item. Can't be changed yet.",
        ),
        8 => (
            MarkKind::Sign,
            "Hidden room",
            "Hidden room. Can't be changed yet.",
        ),
        _ => return None,
    };
    Some(fixed_mark(kind, name, [x0, x1, y0, y1], note.into()))
}

#[cfg(test)]
#[path = "map_look_test.rs"]
pub(super) mod tests;
