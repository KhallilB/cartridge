//! Where maps keep their people, doors, triggers and signs, and proof that they may be there.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use crate::adapters::gba_platform::FreeSpaceRange;
use crate::adapters::gen3::events::MapEventsConfig;
use crate::adapters::gen3::map::*;
use crate::adapters::gen3::script_spans::{ScriptWalk, Unread};
use crate::adapters::gen3::sprite_import::verify_descendant_span;
use crate::adapters::gen3_engine::gba_ptr_to_offset;
use crate::sdk::*;

pub(super) const MAP_EVENTS_SIZE: usize = 20;
pub(super) const OBJECT_EVENT_SIZE: usize = 24;
pub(super) const DOOR_SIZE: usize = 8;
pub(super) const TRIGGER_SIZE: usize = 16;
pub(super) const SIGN_SIZE: usize = 12;
/// The game keeps room for this many people on one map.
pub(super) const MAX_PEOPLE: usize = 64;
/// Where a map's header keeps the address of the scripts it runs by itself.
const MAP_SCRIPTS_AT: usize = 8;
const SIGN_KIND_AT: usize = 5;
/// Signs of a higher kind hold an item or a room where others hold a script.
const LAST_SCRIPT_SIGN: u8 = 4;

/// The kind of record that lists what people, triggers and signs run.
pub(crate) const MAP_SCRIPTS: &str = "map_scripts";

pub(crate) fn script_id(offset: usize) -> String {
    format!("0x{offset:06X}")
}

/// A reason one value, or the whole change, is refused.
pub(crate) fn problem(code: &str, path: &str, message: String, fix: &str) -> AuthoringDiagnostic {
    AuthoringDiagnostic {
        code: code.into(),
        severity: DiagnosticSeverity::Error,
        resource_ref: None,
        field_path: (!path.is_empty()).then(|| path.into()),
        message,
        constraints: BTreeMap::new(),
        suggested_fix: Some(fix.into()),
    }
}

/// One of the lists of things on a map: where its count and address are, and an entry's size.
pub(super) struct EventList {
    /// What to call one entry.
    pub(super) one: &'static str,
    pub(super) count_at: usize,
    pub(super) pointer_at: usize,
    pub(super) entry_size: usize,
    pub(super) max_count: usize,
    script_at: Option<usize>,
}

pub(super) const PEOPLE: EventList = EventList {
    one: "Person",
    count_at: 0,
    pointer_at: 4,
    entry_size: OBJECT_EVENT_SIZE,
    max_count: MAX_PEOPLE,
    script_at: Some(0x10),
};
pub(super) const DOORS: EventList = EventList {
    one: "Door",
    count_at: 1,
    pointer_at: 8,
    entry_size: DOOR_SIZE,
    max_count: 255,
    script_at: None,
};
pub(super) const TRIGGERS: EventList = EventList {
    one: "Trigger",
    count_at: 2,
    pointer_at: 12,
    entry_size: TRIGGER_SIZE,
    max_count: 255,
    script_at: Some(12),
};
pub(super) const SIGNS: EventList = EventList {
    one: "Sign",
    count_at: 3,
    pointer_at: 16,
    entry_size: SIGN_SIZE,
    max_count: 255,
    script_at: Some(8),
};
pub(super) const LISTS: [&EventList; 4] = [&PEOPLE, &DOORS, &TRIGGERS, &SIGNS];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ListAt {
    pub(super) count: usize,
    pub(super) ptr: u32,
}

impl EventList {
    pub(super) fn read(&self, events: &[u8]) -> Result<ListAt, AdapterError> {
        let count = events.get(self.count_at).copied();
        Ok(ListAt {
            count: count.ok_or_else(|| codec("truncated map events"))?.into(),
            ptr: u32_at(events, self.pointer_at)?,
        })
    }

    /// `None` for an empty list, wherever it points.
    pub(super) fn span(&self, at: ListAt, rom_len: usize) -> Option<Range<usize>> {
        let len = at.count.checked_mul(self.entry_size).filter(|&n| n > 0)?;
        let start = gba_ptr_to_offset(at.ptr, rom_len).ok()?;
        Some(start..start.checked_add(len).filter(|&end| end <= rom_len)?)
    }
}

/// Where a map's counts and list addresses are, or `None` for a map with nothing on it.
pub(super) fn events_block(
    rom: &[u8],
    maps: &MapTableConfig,
    (bank, index): (usize, usize),
) -> Result<Option<usize>, AdapterError> {
    let ptr = u32_at(map_header(rom, maps, bank, index)?, 4)?;
    if ptr == 0 {
        return Ok(None);
    }
    gba_ptr_to_offset(ptr, rom.len()).map(Some)
}

/// Each block once, with the first map that uses it: maps can share one.
pub(super) fn events_blocks(
    rom: &[u8],
    maps: &MapTableConfig,
) -> Result<BTreeMap<usize, (usize, usize)>, AdapterError> {
    let mut blocks = BTreeMap::new();
    for place in maps.places() {
        if let Some(block) = events_block(rom, maps, place)? {
            blocks.entry(block).or_insert(place);
        }
    }
    Ok(blocks)
}

/// The other maps that use this one's block, and so share everything on it.
pub(crate) fn sharing_block(
    rom: &[u8],
    maps: &MapTableConfig,
    place: (usize, usize),
) -> Result<Vec<(usize, usize)>, AdapterError> {
    let own = events_block(rom, maps, place)?;
    let mut others = Vec::new();
    for other in maps.places().filter(|other| *other != place) {
        if own.is_some() && events_block(rom, maps, other)? == own {
            others.push(other);
        }
    }
    Ok(others)
}

pub(super) fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

/// Someone or something on a map that runs a script.
pub(super) struct ScriptUse {
    pub(super) place: (usize, usize),
    pub(super) list: &'static EventList,
    pub(super) nth: usize,
    pub(super) script: usize,
    /// Where its address is kept.
    site: usize,
}

/// Every script that an entry on a map runs. A pointer to no place in the game is left out.
pub(super) fn script_uses(
    rom: &[u8],
    maps: &MapTableConfig,
) -> Result<Vec<ScriptUse>, AdapterError> {
    let mut uses = Vec::new();
    for (block, place) in events_blocks(rom, maps)? {
        let events = rom_slice(rom, block, MAP_EVENTS_SIZE)?;
        for list in LISTS {
            let Some(script_at) = list.script_at else {
                continue;
            };
            let entries = list.span(list.read(events)?, rom.len());
            let first = entries.as_ref().map_or(0, |span| span.start);
            let entries = entries.and_then(|span| rom.get(span)).unwrap_or_default();
            for (nth, entry) in entries.chunks_exact(list.entry_size).enumerate() {
                let is_sign = list.count_at == SIGNS.count_at;
                let kind = entry.get(SIGN_KIND_AT).copied().unwrap_or_default();
                if is_sign && kind > LAST_SCRIPT_SIGN {
                    continue;
                }
                if let Ok(script) = gba_ptr_to_offset(u32_at(entry, script_at)?, rom.len()) {
                    uses.push(ScriptUse {
                        place,
                        list,
                        nth,
                        script,
                        site: nth
                            .saturating_mul(list.entry_size)
                            .saturating_add(script_at)
                            .saturating_add(first),
                    });
                }
            }
        }
    }
    Ok(uses)
}

/// What the things on maps keep in free space.
#[derive(Default)]
pub(crate) struct EventSpace {
    pub(crate) lists: Vec<Range<usize>>,
    pub(crate) scripts: Vec<Range<usize>>,
    /// Why the size of something there isn't known. Nothing can be added safely until it is.
    pub(crate) unreadable: Option<String>,
}

pub(crate) fn live_event_space(
    rom: &[u8],
    base: &[u8],
    maps: &MapTableConfig,
    free_space: &[FreeSpaceRange],
    name: impl Fn((usize, usize)) -> String,
) -> Result<EventSpace, AdapterError> {
    let mut space = EventSpace::default();
    let in_free_space = |at: usize| free_space.iter().any(|r| r.span().contains(&at));
    for &block in events_blocks(rom, maps)?.keys() {
        let events = rom_slice(rom, block, MAP_EVENTS_SIZE)?;
        for list in LISTS {
            let span = list.span(list.read(events)?, rom.len());
            space
                .lists
                .extend(span.filter(|span| in_free_space(span.start)));
        }
    }
    // Nothing was in free space to begin with.
    if rom == base {
        return Ok(space);
    }
    let mut walk = ScriptWalk::new(rom, base, free_space);
    let mut unread = |found: Result<(), Unread>, who: &dyn Fn() -> String| {
        if let Err(why) = found {
            let first = || why_unread(why, &who());
            space.unreadable.get_or_insert_with(first);
        }
    };
    for user in script_uses(rom, maps)? {
        let nth = user.nth.saturating_add(1);
        if walk.target(user.site).is_some() {
            let who = || format!("{} {nth} on {}", user.list.one, name(user.place));
            unread(walk.follow(user.script), &who);
        }
    }
    let mut seen = BTreeSet::new();
    for (bank, index) in maps.places() {
        let header = resolve_map_header_offset(rom, maps, bank, index)?;
        let table = walk.target(add_off(header, MAP_SCRIPTS_AT)?);
        if let Some(table) = table.filter(|&table| seen.insert(table)) {
            unread(walk.follow_map_scripts(table), &|| name((bank, index)));
        }
    }
    space.scripts = walk.spans;
    Ok(space)
}

fn why_unread(unread: Unread, who: &str) -> String {
    match unread {
        Unread::Script => format!("{who} runs a script Cartridge can't read to its end"),
        Unread::TooMany => "The scripts in this game are too long to check".into(),
    }
}

/// Why bytes may not make `after` from `before`: they add to a map's list, give two people one
/// number, or leave a door that leads nowhere.
pub(crate) fn why_not_as_bytes(
    before: &[u8],
    after: &[u8],
    (maps, cfg): (&MapTableConfig, &MapEventsConfig),
    name: impl Fn((usize, usize)) -> String,
) -> Result<Option<String>, AdapterError> {
    for (block, place) in events_blocks(before, maps)? {
        let was = rom_slice(before, block, MAP_EVENTS_SIZE)?;
        let now = rom_slice(after, block, MAP_EVENTS_SIZE)?;
        for list in LISTS {
            if list.read(now)?.count <= list.read(was)?.count {
                continue;
            }
            let (one, map) = (list.one.to_lowercase(), name(place));
            let instead = if list.count_at == SIGNS.count_at {
                "Signs can't be added yet."
            } else {
                "Raw bytes can't do that."
            };
            return Ok(Some(format!("This adds a {one} to {map}. {instead}")));
        }
        let had = people_by_number(before, was)?;
        let more = |&(id, count): &(u8, usize)| count > had.get(&id).copied().unwrap_or(0).max(1);
        if let Some((id, _)) = people_by_number(after, now)?.into_iter().find(more) {
            let map = name(place);
            return Ok(Some(format!("After this, more than one person on {map} would have local_id {id}, and scripts find people by it. Give each their own.")));
        }
    }
    let lost = doors_to_nowhere(before, maps, cfg)?;
    let new = doors_to_nowhere(after, maps, cfg)?;
    let new = new.into_iter().find(|door| !lost.contains(door));
    Ok(new.map(|(place, nth)| {
        let (nth, map) = (nth.saturating_add(1), name(place));
        format!("After this, door {nth} on {map} would lead to a door that isn't there. Pick one that is, or leave this out.")
    }))
}

/// How many people in this block's list have each `local_id`.
fn people_by_number(rom: &[u8], events: &[u8]) -> Result<BTreeMap<u8, usize>, AdapterError> {
    let mut found = BTreeMap::new();
    let people = PEOPLE.span(PEOPLE.read(events)?, rom.len());
    let people = people.and_then(|span| rom.get(span)).unwrap_or_default();
    for [id, ..] in people.as_chunks::<OBJECT_EVENT_SIZE>().0 {
        let count: &mut usize = found.entry(*id).or_default();
        *count = count.saturating_add(1);
    }
    Ok(found)
}

/// The first map that has a door, and the door's number.
type DoorAt = ((usize, usize), usize);

/// Doors to a map or a door that isn't there.
fn doors_to_nowhere(
    rom: &[u8],
    maps: &MapTableConfig,
    cfg: &MapEventsConfig,
) -> Result<BTreeSet<DoorAt>, AdapterError> {
    let mut lost = BTreeSet::new();
    for (block, place) in events_blocks(rom, maps)? {
        let doors = DOORS.read(rom_slice(rom, block, MAP_EVENTS_SIZE)?)?;
        let doors = DOORS.span(doors, rom.len()).and_then(|span| rom.get(span));
        let doors = doors.unwrap_or_default().as_chunks::<DOOR_SIZE>().0;
        for (nth, &[_, _, _, _, _, door, index, bank]) in doors.iter().enumerate() {
            let is_special = cfg.special_warp_maps.contains(&(bank, index))
                || cfg.special_warp_ids.contains(&door);
            let to = (usize::from(bank), usize::from(index));
            let is_map = maps.bank_sizes.get(to.0).is_some_and(|&n| to.1 < n);
            let there = match events_block(rom, maps, to) {
                Ok(Some(block)) if is_map => {
                    DOORS.read(rom_slice(rom, block, MAP_EVENTS_SIZE)?)?.count
                }
                _ => 0,
            };
            if !is_special && usize::from(door) >= there {
                lost.insert((place, nth));
            }
        }
    }
    Ok(lost)
}

/// Each list must be where rev-0 has it with no more entries, or on its own in empty free space.
/// `ledger` already holds every other moved table, and no script may share bytes with any.
pub(crate) fn verify_event_lists(
    rom: &[u8],
    base: &[u8],
    maps: &MapTableConfig,
    free_space: &[FreeSpaceRange],
    ledger: &mut Vec<Range<usize>>,
) -> Result<(), String> {
    let text = |e: AdapterError| e.to_string();
    for (&block, (bank, index)) in &events_blocks(rom, maps).map_err(text)? {
        let read = |rom| rom_slice(rom, block, MAP_EVENTS_SIZE);
        let (events, base_events) = (read(rom).map_err(text)?, read(base).map_err(text)?);
        for list in LISTS {
            let now = list.read(events).map_err(text)?;
            let was = list.read(base_events).map_err(text)?;
            let refuse = |why: &str| Err(format!("{} list of map {bank}:{index} {why}", list.one));
            if now.ptr == was.ptr {
                if now.count > was.count {
                    return refuse("grew where it was");
                }
                continue;
            }
            // With nothing in it, a list needs no place.
            if (now.count, now.ptr) == (0, 0) {
                continue;
            }
            if now.count > list.max_count {
                return refuse("has too many entries");
            }
            let Some(span) = list.span(now, rom.len()) else {
                return refuse("moved to no place it can be");
            };
            verify_descendant_span(base, free_space, span.start, span.len()).map_err(text)?;
            if ledger.iter().any(|used| overlaps(used, &span)) {
                return refuse("overlaps another moved table");
            }
            ledger.push(span);
        }
    }
    // Only the places count here, not the words.
    let scripts = live_event_space(rom, base, maps, free_space, |_| String::new())
        .map_err(text)?
        .scripts;
    let taken = |script: &Range<usize>| ledger.iter().any(|used| overlaps(used, script));
    if scripts.iter().any(taken) {
        return Err("a script overlaps a moved table".into());
    }
    Ok(())
}
