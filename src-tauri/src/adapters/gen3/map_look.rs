//! Which squares of a map are solid, and who and what stands on it.

use crate::adapters::gen3::events::{
    resolve_event_list, resolve_object_events, resolve_trainer_from_script, FixedBattle,
    MapEventsConfig, DOORS, DOOR_SIZE, OBJECT_EVENT_SIZE, SIGNS, SIGN_SIZE,
};
use crate::adapters::gen3::map::*;
use crate::adapters::gen3::map_names::MapNames;
use crate::sdk::*;

/// The bits of a square that say whether it can be walked on. Any of them makes it solid.
const COLLISION_BITS: u16 = 0x0C00;

/// `people` is the character table's settings and the number of trainers it can link to.
pub(crate) fn map_look(
    rom: &[u8],
    maps: &MapTableConfig,
    people: Option<(&MapEventsConfig, usize)>,
    names: &MapNames,
    id: &EntityId,
) -> Result<MapLook, AdapterError> {
    let (bank, index) = parse_map_id(id, maps)?;
    let layout = read_layout(rom, map_header(rom, maps, bank, index)?)?;
    let side = |n: u32| u16::try_from(n).map_err(|_| codec("map is too large"));
    let (width, height) = (side(layout.width)?, side(layout.height)?);

    let mut marks = match people {
        Some((cfg, trainers)) => people_on(rom, maps, cfg, trainers, names, (bank, index))?,
        None => Vec::new(),
    };
    // Nothing else reads these two lists, so damage in one hides only what it holds.
    let list = |list| resolve_event_list(rom, maps, bank, index, list).unwrap_or_default();
    let doors = list(&DOORS).1.as_chunks::<DOOR_SIZE>().0;
    marks.extend(doors.iter().map(|door| door_mark(door, maps, names)));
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

fn record_ref(schema_id: &str, id: String) -> RecordRef {
    RecordRef {
        schema_id: schema_id.into(),
        id: id.into(),
    }
}

fn people_on(
    rom: &[u8],
    maps: &MapTableConfig,
    cfg: &MapEventsConfig,
    trainer_count: usize,
    names: &MapNames,
    (bank, index): (usize, usize),
) -> Result<Vec<MapMark>, AdapterError> {
    let (_, people) = resolve_object_events(rom, maps, bank, index)?;
    let people = people.as_chunks::<OBJECT_EVENT_SIZE>().0.iter();
    let mark = |(nth, person): (usize, &[u8; OBJECT_EVENT_SIZE])| {
        let script = u32_at(person, 0x10)?;
        let (_, battle) = resolve_trainer_from_script(rom, script, cfg, trainer_count);
        let fight = |b: &FixedBattle| record_ref(&cfg.linked_trainer_schema, b.trainer.to_string());
        Ok(MapMark {
            kind: MarkKind::Person,
            name: names.person_name(person[0], battle.as_ref()),
            x: u16_at(person, 4)?,
            y: u16_at(person, 6)?,
            record: Some(record_ref("map_events", format!("{bank}:{index}:{nth}"))),
            linked: battle.as_ref().map(fight),
            picture: None,
            reach: reach(cfg, u16_at(person, 0x0C)?, u16_at(person, 0x0E)?, person[9]),
            leads_to: None,
            note: None,
        })
    };
    people.enumerate().map(mark).collect()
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

fn door_mark(door: &[u8; DOOR_SIZE], maps: &MapTableConfig, names: &MapNames) -> MapMark {
    let &[x0, x1, y0, y1, _, _, index, bank] = door;
    let (bank, index) = (usize::from(bank), usize::from(index));
    // Some doors get their map while the game runs, and hold a number no map has.
    let known = maps.bank_sizes.get(bank).is_some_and(|&n| index < n);
    let goes_to = if known {
        format!("Goes to {}. ", names.map_name(bank, index))
    } else {
        String::new()
    };
    let note = format!("{goes_to}Doors can't be changed yet.");
    MapMark {
        leads_to: known.then(|| format!("{bank}:{index}").into()),
        ..fixed_mark(MarkKind::Door, "Door", [x0, x1, y0, y1], note)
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
mod tests;
