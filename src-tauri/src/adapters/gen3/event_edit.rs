//! Adds, changes and removes people, doors and triggers, moving a map's list when it needs room.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use crate::adapters::gba_platform::{
    encode_gba_rom_ptr, repoint_table, AllocationSession, FreeSpaceError, FreeSpaceRange,
    DEFAULT_FREE_SPACE_ALIGN,
};
use crate::adapters::gen3::event_lists::*;
use crate::adapters::gen3::event_records::*;
use crate::adapters::gen3::events::{parse_map_event_id, resolve_event_list, MapEventsConfig};
use crate::adapters::gen3::map::*;
use crate::adapters::gen3::map_names::MapNames;
use crate::adapters::gen3::script_spans::script_spans;
use crate::adapters::gen3_engine::gba_ptr_to_offset;
use crate::adapters::gen3_script::{is_valid_gen3_flag_id, is_valid_gen3_var_id};
use crate::sdk::*;

type Place = (usize, usize);
type Fields = BTreeMap<String, FieldValue>;
type Problems = Vec<AuthoringDiagnostic>;

pub(crate) enum EventChange<'c> {
    Add(&'c Fields),
    Set(&'c EntityId, &'c Fields),
    Remove(&'c EntityId),
}

pub(crate) struct EventEditor<'a> {
    pub(crate) rom: &'a [u8],
    pub(crate) base: &'a [u8],
    pub(crate) maps: &'a MapTableConfig,
    pub(crate) cfg: &'a MapEventsConfig,
    pub(crate) last_look: Option<u8>,
    pub(crate) free_space: &'a [FreeSpaceRange],
    pub(crate) names: MapNames,
    /// Why nothing can go in free space.
    pub(crate) blocked: Option<AuthoringDiagnostic>,
}

/// What a number may be. One that is already there is never refused.
enum Allowed {
    UpTo(u16),
    OneOf(Vec<u16>),
    If(fn(u16) -> bool, &'static str),
    Never(&'static str),
}

/// One entry as it is being changed.
struct Entry {
    held: Option<Vec<u8>>,
    now: Vec<u8>,
    problems: Problems,
}

fn field_problem(code: &str, name: &str, message: String, fix: &str) -> AuthoringDiagnostic {
    problem(code, &format!("/fields/{name}"), message, fix)
}

impl Entry {
    fn holds(&self, at: usize, bytes: &[u8]) -> bool {
        let held = self.held.as_ref();
        held.and_then(|held| held.get(at..at.checked_add(bytes.len())?)) == Some(bytes)
    }

    fn write(&mut self, at: usize, bytes: &[u8]) {
        let end = at.saturating_add(bytes.len());
        if let Some(target) = self.now.get_mut(at..end) {
            target.copy_from_slice(bytes);
        }
    }

    fn wrong_kind(&mut self, name: &str, wanted: &str) {
        let message = format!("{name} needs {wanted}");
        let fix = format!("Send {name} as {wanted}.");
        let diagnostic = field_problem("TYPE_MISMATCH", name, message, &fix);
        self.problems.push(diagnostic);
    }

    fn number(&mut self, fields: &Fields, name: &str, (at, len): (usize, usize), allowed: Allowed) {
        let number = match (fields.get(name), len) {
            (None, _) => return,
            (Some(&FieldValue::U8(v)), 1) => u16::from(v),
            (Some(&FieldValue::U16(v)), 2) => v,
            _ => return self.wrong_kind(name, if len == 1 { "a u8" } else { "a u16" }),
        };
        let bytes = number.to_le_bytes();
        let bytes = bytes.get(..len).unwrap_or_default();
        let wanted = match &allowed {
            _ if self.holds(at, bytes) => None,
            Allowed::UpTo(max) => (number > *max).then(|| format!("0 to {max}")),
            Allowed::OneOf(some) => (!some.contains(&number)).then(|| {
                let some: Vec<_> = some.iter().map(u16::to_string).collect();
                some.join(" or ")
            }),
            Allowed::If(check, wanted) => (!check(number)).then(|| (*wanted).to_owned()),
            Allowed::Never(why) => {
                let fix = format!("Leave {name} out.");
                let message = format!("{name} can't be set: {why}");
                let diagnostic = field_problem("FIELD_NOT_AVAILABLE", name, message, &fix);
                return self.problems.push(diagnostic);
            }
        };
        if let Some(wanted) = wanted {
            let (message, fix) = (
                format!("{name} is {number}, and must be {wanted}"),
                format!("Set {name} to {wanted}."),
            );
            let mut diagnostic = field_problem("FIELD_OUT_OF_RANGE", name, message, &fix);
            diagnostic.constraints = BTreeMap::from([
                ("allowed".into(), wanted),
                ("actual".into(), number.to_string()),
            ]);
            return self.problems.push(diagnostic);
        }
        self.write(at, bytes);
    }

    fn missing(&mut self, fields: &Fields, names: &[&str]) {
        for name in names.iter().filter(|name| !fields.contains_key(**name)) {
            let message = format!("A new one needs {name}");
            let fix = format!("Add {name}.");
            let diagnostic = field_problem("MISSING_FIELD", name, message, &fix);
            self.problems.push(diagnostic);
        }
    }
}

fn refused(problems: Problems) -> StagedAuthoring {
    StagedAuthoring {
        resolved_id: String::new(),
        patches: Vec::new(),
        diagnostics: problems,
    }
}

fn is_flag(flag: u16) -> bool {
    flag == 0 || is_valid_gen3_flag_id(flag)
}

/// The places a map's list is written to, and what is there now.
struct ListSite<'a> {
    list: &'static EventList,
    /// Where the map's counts and addresses are.
    block: usize,
    now: ListAt,
    was: ListAt,
    entries: &'a [u8],
}

impl EventEditor<'_> {
    /// Every reason a change is refused comes back at once, and then nothing else does.
    pub(crate) fn plan(
        &self,
        kind: EventKind,
        change: &EventChange<'_>,
        session: &mut AllocationSession<'_>,
    ) -> Result<StagedAuthoring, AdapterError> {
        let list = kind.list();
        let (place, nth) = match change {
            EventChange::Add(fields) => match self.map_of(fields) {
                Ok(place) => (place, None),
                Err(diagnostic) => {
                    return self.refused_with(*diagnostic, kind, None, fields, session);
                }
            },
            EventChange::Set(id, _) | EventChange::Remove(id) => {
                let (bank, index, nth) = self.find(kind, id)?;
                ((bank, index), Some(nth))
            }
        };
        let block = events_block(self.rom, self.maps, place)?;
        let closed = match block {
            Some(_) => self.shared_block(place)?,
            None => {
                let name = self.names.map_name(place.0, place.1);
                Some(problem(
                    "MAP_HOLDS_NOTHING",
                    "/fields/map_id",
                    format!("{name} was made without people, doors or triggers, so it has nowhere to list them"),
                    "Pick a map that already has something on it.",
                ))
            }
        };
        let block = match (block, closed, change) {
            (Some(block), None, _) => block,
            (_, Some(diagnostic), EventChange::Add(fields)) => {
                return self.refused_with(diagnostic, kind, Some((place, 0)), fields, session);
            }
            (_, closed, _) => return Ok(refused(closed.into_iter().collect())),
        };
        let read = |rom| list.read(rom_slice(rom, block, MAP_EVENTS_SIZE)?);
        let now = read(self.rom)?;
        let entries = match list.span(now, self.rom.len()) {
            Some(span) => rom_slice(self.rom, span.start, span.len())?,
            None if now.count == 0 => &[],
            None => return Err(codec("this map's list can't be read")),
        };
        let site = ListSite {
            list,
            block,
            now,
            was: read(self.base)?,
            entries,
        };

        let mut after = entries.to_vec();
        let mut notes = Vec::new();
        let at = nth.unwrap_or(now.count).saturating_mul(list.entry_size);
        let resolved = nth.unwrap_or(now.count);
        match change {
            EventChange::Remove(_) => {
                if kind == EventKind::Door {
                    if let Some(diagnostic) = self.still_led_to(place, resolved)? {
                        return Ok(refused(vec![diagnostic]));
                    }
                    notes.push(AuthoringDiagnostic {
                        severity: DiagnosticSeverity::Warning,
                        ..problem(
                            "SCRIPT_WARPS_NOT_CHECKED",
                            "",
                            "Scripts can also send the player to a numbered door, and those weren't checked".into(),
                            "Play through anything that sends the player to this map.",
                        )
                    });
                }
                after.drain(at..at.saturating_add(list.entry_size).min(after.len()));
            }
            EventChange::Add(fields) | EventChange::Set(_, fields) => {
                let mut entry = self.new_entry(kind);
                if nth.is_some() {
                    let held = rom_slice(entries, at, list.entry_size)?.to_vec();
                    entry.now.clone_from(&held);
                    entry.held = Some(held);
                }
                let spot = Some((place, resolved));
                self.set_fields(kind, spot, fields, entries, &mut entry, session)?;
                if nth.is_none() && now.count >= list.max_count {
                    let (max, name) = (list.max_count, self.names.map_name(place.0, place.1));
                    let one = list.one.to_lowercase();
                    let mut diagnostic = problem(
                        "MAP_LIST_FULL",
                        "/fields/map_id",
                        format!("{name} already has {max} of this kind, the most a map can have, so another {one} doesn't fit"),
                        "Remove one first, or pick another map.",
                    );
                    diagnostic.constraints = BTreeMap::from([
                        ("max".into(), max.to_string()),
                        ("actual".into(), now.count.saturating_add(1).to_string()),
                    ]);
                    entry.problems.push(diagnostic);
                }
                if !entry.problems.is_empty() {
                    return Ok(refused(entry.problems));
                }
                match after.get_mut(at..at.saturating_add(list.entry_size)) {
                    Some(target) => target.copy_from_slice(&entry.now),
                    None => after.extend_from_slice(&entry.now),
                }
            }
        }
        let (bank, index) = place;
        match self.write_list(&site, &after, session)? {
            Ok(patches) => Ok(StagedAuthoring {
                resolved_id: format!("{bank}:{index}:{resolved}"),
                patches,
                diagnostics: notes,
            }),
            Err(diagnostic) => Ok(refused(vec![*diagnostic])),
        }
    }

    /// `first`, and everything else wrong with the values of a new one.
    fn refused_with(
        &self,
        first: AuthoringDiagnostic,
        kind: EventKind,
        spot: Option<(Place, usize)>,
        fields: &Fields,
        session: &AllocationSession<'_>,
    ) -> Result<StagedAuthoring, AdapterError> {
        let mut entry = self.new_entry(kind);
        self.set_fields(kind, spot, fields, &[], &mut entry, session)?;
        entry.problems.insert(0, first);
        Ok(refused(entry.problems))
    }

    fn find(&self, kind: EventKind, id: &EntityId) -> Result<(usize, usize, usize), AdapterError> {
        let unknown = || AdapterError::UnknownEntity {
            schema_id: kind.schema_id().into(),
            id: id.clone(),
        };
        let found = parse_map_event_id(id, self.maps).map_err(|_| unknown())?;
        let (bank, index, nth) = found;
        let count = self.count_on((bank, index), kind.list())?;
        (nth < count).then_some(found).ok_or_else(unknown)
    }

    fn count_on(&self, place: Place, list: &EventList) -> Result<usize, AdapterError> {
        let Some(block) = events_block(self.rom, self.maps, place)? else {
            return Ok(0);
        };
        let events = rom_slice(self.rom, block, MAP_EVENTS_SIZE)?;
        Ok(list.read(events)?.count)
    }

    fn map_of(&self, fields: &Fields) -> Result<Place, Box<AuthoringDiagnostic>> {
        let (code, message) = match fields.get("map_id") {
            None => ("MISSING_FIELD", "A new one needs map_id".to_owned()),
            Some(FieldValue::Text(id) | FieldValue::EntityRef(id)) => {
                if let Some(place) = self.known_map(id) {
                    return Ok(place);
                }
                ("ENTITY_REF_MISSING", format!("There is no map {id}"))
            }
            Some(_) => ("TYPE_MISMATCH", "map_id needs a map".to_owned()),
        };
        let fix = "Set map_id to the id of a map from entity_search, such as {\"kind\":\"entity_ref\",\"value\":\"0:0\"}.";
        Err(Box::new(field_problem(code, "map_id", message, fix)))
    }

    fn known_map(&self, id: &str) -> Option<Place> {
        let place = parse_map_id(&id.into(), self.maps).ok()?;
        (id == format!("{}:{}", place.0, place.1)).then_some(place)
    }

    fn shared_block(&self, place: Place) -> Result<Option<AuthoringDiagnostic>, AdapterError> {
        let others = sharing_block(self.rom, self.maps, place)?;
        let why = shared_words(&self.names, place, &others);
        Ok(why.map(|why| {
            problem(
                "SHARED_MAP_EVENTS",
                "",
                why,
                "Pick a map that doesn't share its people, doors and triggers.",
            )
        }))
    }

    /// Doors anywhere that arrive at door `nth` of this map or a later one, which would shift.
    fn still_led_to(
        &self,
        place: Place,
        nth: usize,
    ) -> Result<Option<AuthoringDiagnostic>, AdapterError> {
        let (mut doors, mut ids) = (Vec::new(), Vec::new());
        for (&block, &from) in &events_blocks(self.rom, self.maps)? {
            let events = rom_slice(self.rom, block, MAP_EVENTS_SIZE)?;
            let span = DOORS.span(DOORS.read(events)?, self.rom.len());
            let entries = span.and_then(|span| self.rom.get(span)).unwrap_or_default();
            for (door, entry) in entries.as_chunks::<DOOR_SIZE>().0.iter().enumerate() {
                let &[x0, x1, y0, y1, _, arrives, index, bank] = entry;
                let to = (usize::from(bank), usize::from(index));
                let is_itself = from == place && door == nth;
                let is_aimed_later = self.cfg.special_warp_ids.contains(&arrives);
                if to == place && usize::from(arrives) >= nth && !is_itself && !is_aimed_later {
                    let map = self.names.map_name(from.0, from.1);
                    let (x, y) = (u16::from_le_bytes([x0, x1]), u16::from_le_bytes([y0, y1]));
                    let number = door.saturating_add(1);
                    doors.push(format!(
                        "Door {number} on {map}, at {x} across and {y} down"
                    ));
                    ids.push(format!("{}:{}:{door}", from.0, from.1));
                }
            }
        }
        Ok((!doors.is_empty()).then(|| {
            let mut diagnostic = problem(
                "DOOR_STILL_USED",
                "/id",
                format!("These doors arrive at this door or a later one, so removing it would send them to the wrong place: {}", doors.join("; ")),
                "Point those doors somewhere else first. That can be in the same bundle, before this. To send a door to one that is left, remove this one first and do that in a second suggestion.",
            );
            diagnostic.constraints = BTreeMap::from([("used_by".into(), ids.join(", "))]);
            diagnostic
        }))
    }

    fn new_entry(&self, kind: EventKind) -> Entry {
        let mut entry = Entry {
            held: None,
            now: vec![0; kind.list().entry_size],
            problems: Vec::new(),
        };
        match kind {
            EventKind::Person => entry.write(8, &[GROUND, LOOKS_AROUND]),
            EventKind::Door => {}
            EventKind::Trigger => entry.write(4, &[GROUND]),
        }
        entry
    }

    /// `spot` is the map and number the entry has, or `None` when the map isn't known.
    fn set_fields(
        &self,
        kind: EventKind,
        spot: Option<(Place, usize)>,
        fields: &Fields,
        entries: &[u8],
        entry: &mut Entry,
        session: &AllocationSession<'_>,
    ) -> Result<(), AdapterError> {
        let is_new = entry.held.is_none();
        self.check_names(kind, spot, fields, entry);
        if let Some(((bank, index), _)) = spot {
            let layout = read_layout(self.rom, map_header(self.rom, self.maps, bank, index)?).ok();
            let edge = |side: Option<u32>| match side.and_then(|n| u16::try_from(n).ok()) {
                Some(side) => Allowed::UpTo(side.saturating_sub(1)),
                None => Allowed::Never("this map's size can't be read"),
            };
            let x_at = if kind == EventKind::Person { 4 } else { 0 };
            let y_at = x_at + 2;
            entry.number(
                fields,
                "x",
                (x_at, 2),
                edge(layout.as_ref().map(|l| l.width)),
            );
            entry.number(
                fields,
                "y",
                (y_at, 2),
                edge(layout.as_ref().map(|l| l.height)),
            );
        }
        if is_new {
            entry.missing(fields, &["x", "y"]);
        }
        let elevation_at = if kind == EventKind::Person { 8 } else { 4 };
        let elevations = Allowed::UpTo(LAST_ELEVATION.into());
        entry.number(fields, "elevation", (elevation_at, 1), elevations);
        match kind {
            EventKind::Person => {
                self.set_person(fields, entries, entry);
                self.set_script(fields, 0x10, entry, session)?;
            }
            EventKind::Door => {
                if is_new {
                    entry.missing(fields, &["dest_map", "dest_warp"]);
                }
                self.set_destination(spot, fields, entry)?;
            }
            EventKind::Trigger => {
                if is_new {
                    entry.missing(fields, &["var", "script"]);
                }
                let vars = Allowed::If(is_valid_gen3_var_id, "16384 to 16639, or 32768 to 32789");
                entry.number(fields, "var", (6, 2), vars);
                entry.number(fields, "value", (8, 2), Allowed::UpTo(u16::MAX));
                self.set_script(fields, 12, entry, session)?;
            }
        }
        Ok(())
    }

    fn check_names(
        &self,
        kind: EventKind,
        spot: Option<(Place, usize)>,
        fields: &Fields,
        entry: &mut Entry,
    ) {
        const PERSON: &[&str] = &[
            "local_id",
            "graphics_id",
            "sprite",
            "movement_type",
            "trainer_type",
            "trainer_range",
            "flag_id",
            "script",
        ];
        const SET_BY_OTHERS: &[&str] = &[
            "bank",
            "map_index",
            "script_ptr",
            "script_offset",
            "linked_trainer",
        ];
        let own = match kind {
            EventKind::Person => PERSON,
            EventKind::Door => &["dest_map", "dest_warp"][..],
            EventKind::Trigger => &["var", "value", "script"][..],
        };
        let own: BTreeSet<_> = own
            .iter()
            .chain(&["map_id", "x", "y", "elevation"])
            .collect();
        for (name, value) in fields {
            let is_own = own.contains(&name.as_str());
            if !is_own && kind == EventKind::Person && SET_BY_OTHERS.contains(&name.as_str()) {
                let message = format!("{name} follows from other values and can't be set");
                let fix = format!(
                    "Leave {name} out. Use map_id for the map and script for what they do."
                );
                let diagnostic = field_problem("FIELD_NOT_AVAILABLE", name, message, &fix);
                entry.problems.push(diagnostic);
            } else if !is_own {
                let message = format!("{} has no value called '{name}'", kind.schema_id());
                let fix = "Use a name from entity_schemas.";
                let diagnostic = field_problem("UNKNOWN_FIELD", name, message, fix);
                entry.problems.push(diagnostic);
            } else if name == "map_id" && entry.held.is_some() {
                let here = spot.map(|((bank, index), _)| format!("{bank}:{index}"));
                let (FieldValue::Text(map) | FieldValue::EntityRef(map)) = value else {
                    entry.wrong_kind(name, "a map");
                    continue;
                };
                if here.as_ref() != Some(map) {
                    entry.problems.push(field_problem(
                        "FIELD_NOT_AVAILABLE",
                        name,
                        CANT_MOVE_MAPS.into(),
                        "Leave map_id out.",
                    ));
                }
            }
        }
    }

    fn set_person(&self, fields: &Fields, entries: &[u8], entry: &mut Entry) {
        self.set_local_id(fields, entries, entry);
        let held_look = entry.held.as_ref().and_then(|held| held.get(1)).copied();
        let picked_later = |look| {
            self.cfg
                .runtime_sprites_from
                .is_some_and(|from| look >= from)
        };
        let looks = match self.last_look {
            _ if held_look.is_some_and(picked_later) => {
                Allowed::Never("the game picks this while running")
            }
            Some(last) => Allowed::UpTo(last.into()),
            None => Allowed::Never("Cartridge doesn't know this game's sprites"),
        };
        let mut look = Fields::new();
        if let Some(value) = fields.get("graphics_id") {
            look.insert("graphics_id".into(), value.clone());
        }
        match fields.get("sprite") {
            None => {}
            Some(FieldValue::EntityRef(id)) => {
                let sprite = self.last_look.and_then(|last| parse_sprite(id, last));
                match (sprite.map(FieldValue::U8), look.get("graphics_id")) {
                    (None, _) => entry.problems.push(field_problem(
                        "ENTITY_REF_MISSING",
                        "sprite",
                        format!("There is no sprite {id} to use here"),
                        "Use the id of a sprite from entity_search, or a $ref to one in this bundle.",
                    )),
                    (Some(sprite), Some(other)) if sprite != *other => {
                        entry.problems.push(field_problem(
                            "CONFLICTING_FIELDS",
                            "sprite",
                            "sprite and graphics_id both say how they look, and they differ".into(),
                            "Keep only one of them.",
                        ));
                    }
                    (Some(sprite), _) => {
                        look.insert("graphics_id".into(), sprite);
                    }
                }
            }
            Some(_) => entry.wrong_kind("sprite", "an entity_ref"),
        }
        if entry.held.is_none() && look.is_empty() {
            // Someone new gets the first sprite, which still has to be one.
            look.insert("graphics_id".into(), FieldValue::U8(0));
        }
        entry.number(&look, "graphics_id", (1, 1), looks);

        let movements = match self.cfg.last_movement_type {
            Some(last) => Allowed::UpTo(last.into()),
            None => Allowed::OneOf(vec![LOOKS_AROUND.into()]),
        };
        entry.number(fields, "movement_type", (9, 1), movements);
        let sight = &self.cfg.sight_types;
        let types = [0].into_iter().chain(sight.iter().copied()).collect();
        entry.number(fields, "trainer_type", (0x0C, 2), Allowed::OneOf(types));
        let fights = u16_at(&entry.now, 0x0C).is_ok_and(|kind| sight.contains(&kind));
        let ranges = if fights {
            Allowed::UpTo(self.cfg.max_sight)
        } else {
            Allowed::If(
                |squares| squares == 0,
                "0, as only someone who fights on sight has this",
            )
        };
        entry.number(fields, "trainer_range", (0x0E, 2), ranges);
        let flags = Allowed::If(is_flag, "0 for always there, 1 to 2399, or 16384 to 16511");
        entry.number(fields, "flag_id", (0x14, 2), flags);
    }

    /// Scripts name people by this number, so it is only ever chosen for someone new.
    fn set_local_id(&self, fields: &Fields, entries: &[u8], entry: &mut Entry) {
        let people = entries.as_chunks::<OBJECT_EVENT_SIZE>().0.iter();
        let used: BTreeSet<u8> = people.map(|person| person[0]).collect();
        let free = (1..=u8::MAX).find(|id| !used.contains(id));
        let id = match fields.get("local_id") {
            None if entry.held.is_some() => return,
            None => free,
            Some(&FieldValue::U8(id)) if entry.holds(0, &[id]) => return,
            Some(FieldValue::U8(_)) if entry.held.is_some() => {
                return entry.problems.push(field_problem(
                    "FIELD_NOT_AVAILABLE",
                    "local_id",
                    "Scripts find someone by local_id, so it can't change".into(),
                    "Leave local_id out.",
                ));
            }
            Some(&FieldValue::U8(id)) => Some(id).filter(|id| *id != 0 && !used.contains(id)),
            Some(_) => return entry.wrong_kind("local_id", "a u8"),
        };
        match id {
            Some(id) => entry.write(0, &[id]),
            None => entry.problems.push(field_problem(
                "LOCAL_ID_TAKEN",
                "local_id",
                "local_id must be 1 to 255, and one nobody else on the map has".into(),
                "Leave local_id out to get the lowest free number.",
            )),
        }
    }

    fn set_script(
        &self,
        fields: &Fields,
        at: usize,
        entry: &mut Entry,
        session: &AllocationSession<'_>,
    ) -> Result<(), AdapterError> {
        let id = match fields.get("script") {
            None => return Ok(()),
            Some(FieldValue::EntityRef(id)) => id,
            Some(_) => {
                entry.wrong_kind("script", "an entity_ref");
                return Ok(());
            }
        };
        match self.script_named(id, session)?.and_then(encode_gba_rom_ptr) {
            Some(ptr) => entry.write(at, &ptr.to_le_bytes()),
            None => entry.problems.push(field_problem(
                "ENTITY_REF_MISSING",
                "script",
                format!("There is no script {id}"),
                "Use the id of a script from entity_search, or a $ref to one in this bundle.",
            )),
        }
        Ok(())
    }

    /// One somebody runs, or a whole one in free space that nobody runs yet.
    fn script_named(
        &self,
        id: &str,
        session: &AllocationSession<'_>,
    ) -> Result<Option<usize>, AdapterError> {
        let hex = id.strip_prefix("0x");
        let at = hex.and_then(|hex| usize::from_str_radix(hex, 16).ok());
        let Some(at) = at.filter(|&at| script_id(at) == id) else {
            return Ok(None);
        };
        if script_uses(self.rom, self.maps)?
            .iter()
            .any(|user| user.script == at)
        {
            return Ok(Some(at));
        }
        let live = session.allocations();
        let is_new = |spans: Vec<Range<usize>>| {
            !spans
                .iter()
                .any(|span| live.iter().any(|used| overlaps(used, span)))
        };
        let spans = script_spans(self.rom, self.base, at, self.free_space);
        let aligned = at.is_multiple_of(DEFAULT_FREE_SPACE_ALIGN);
        Ok((aligned && spans.is_some_and(is_new)).then_some(at))
    }

    fn set_destination(
        &self,
        spot: Option<(Place, usize)>,
        fields: &Fields,
        entry: &mut Entry,
    ) -> Result<(), AdapterError> {
        let others = entry.problems.len();
        match fields.get("dest_map") {
            None => {}
            Some(FieldValue::EntityRef(id)) => {
                let special = self.cfg.special_warp_maps.iter();
                let mut special = special.filter(|(bank, map)| *id == format!("{bank}:{map}"));
                let known = self.known_map(id).and_then(|(bank, index)| {
                    Some((u8::try_from(bank).ok()?, u8::try_from(index).ok()?))
                });
                match special.next().copied().or(known) {
                    Some((bank, index)) => entry.write(6, &[index, bank]),
                    None => entry.problems.push(field_problem(
                        "ENTITY_REF_MISSING",
                        "dest_map",
                        format!("There is no map {id}"),
                        "Use the id of a map from entity_search.",
                    )),
                }
            }
            Some(_) => entry.wrong_kind("dest_map", "an entity_ref"),
        }
        entry.number(fields, "dest_warp", (5, 1), Allowed::UpTo(255));
        let ends = entry.now.get(5..8).map(<[u8]>::to_vec);
        let Some(&[door, index, bank]) = ends.as_deref() else {
            return Ok(());
        };
        let given = fields.contains_key("dest_map") && fields.contains_key("dest_warp");
        let is_readable = entry.problems.len() == others && (given || entry.held.is_some());
        if !is_readable || entry.holds(5, &[door, index, bank]) {
            return Ok(());
        }
        let is_special = self.cfg.special_warp_maps.contains(&(bank, index))
            || self.cfg.special_warp_ids.contains(&door);
        if is_special {
            return Ok(());
        }
        let to = (usize::from(bank), usize::from(index));
        let own = spot.is_some_and(|(here, _)| here == to) && entry.held.is_none();
        let doors = self.count_on(to, &DOORS)?.saturating_add(usize::from(own));
        if usize::from(door) >= doors {
            let map = self.names.map_name(to.0, to.1);
            let mut diagnostic = field_problem(
                "ENTITY_REF_MISSING",
                "dest_warp",
                format!("{map} has {doors} doors, numbered from 0, so there is no door {door} to arrive at"),
                "Pick a door that is there, or add that door first. Two new doors that lead to each other take two suggestions.",
            );
            diagnostic.constraints = BTreeMap::from([("doors".into(), doors.to_string())]);
            entry.problems.push(diagnostic);
        }
        Ok(())
    }

    /// Writes in place when the list fits where it is and no other map reads those bytes.
    /// A list that leaves free space gives its old bytes back.
    fn write_list(
        &self,
        site: &ListSite<'_>,
        after: &[u8],
        session: &mut AllocationSession<'_>,
    ) -> Result<Result<Vec<BytePatch>, Box<AuthoringDiagnostic>>, AdapterError> {
        let ListSite {
            list,
            block,
            now,
            was,
            entries,
        } = *site;
        let count = after.len() / list.entry_size;
        let moved = now.ptr != was.ptr;
        let room = if moved { now.count } else { was.count };
        let old = list.span(now, self.rom.len());
        let start = gba_ptr_to_offset(now.ptr, self.rom.len()).ok();
        let reach = start.map(|at| at..at.saturating_add(after.len().max(entries.len())));
        let is_shared = match &reach {
            Some(reach) => self.is_read_elsewhere(block, list, reach)?,
            None => false,
        };
        let fill = |at: usize| {
            let range = self.free_space.iter().find(|r| r.span().contains(&at));
            range.map_or(0, |range| range.fill_byte)
        };
        let count_at = add_off(block, list.count_at)?;
        let pointer_at = add_off(block, list.pointer_at)?;
        let mut patches = Vec::new();
        let stored = u8::try_from(count).map_err(|_| codec("too many entries for a map"))?;
        if count != now.count {
            patches.push(BytePatch {
                offset: count_at,
                bytes: vec![stored],
            });
        }
        let clear_old = |patches: &mut Vec<BytePatch>| {
            if let Some(old) = old.clone().filter(|_| moved) {
                patches.push(BytePatch {
                    offset: old.start,
                    bytes: vec![fill(old.start); old.len()],
                });
            }
        };
        if count == 0 {
            if moved {
                patches.push(BytePatch {
                    offset: pointer_at,
                    bytes: was.ptr.to_le_bytes().to_vec(),
                });
            }
            clear_old(&mut patches);
        } else if let (Some(start), true) = (start, count <= room && !is_shared) {
            let mut bytes = after.to_vec();
            bytes.resize(after.len().max(entries.len()), fill(start));
            let current = rom_slice(self.rom, start, bytes.len())?;
            patches.extend(changed_runs(start, current, &bytes));
        } else {
            let placed = match start.filter(|_| now.ptr != 0) {
                Some(start) => repoint_table(
                    session,
                    &[pointer_at],
                    start,
                    after,
                    DEFAULT_FREE_SPACE_ALIGN,
                )
                .map(|plan| plan.into_patches()),
                None => session.allocate_default(after.len()).map(|at| {
                    let ptr = encode_gba_rom_ptr(at).unwrap_or_default();
                    let pointer = (pointer_at, ptr.to_le_bytes().to_vec());
                    let patches = [pointer, (at, after.to_vec())];
                    patches
                        .map(|(offset, bytes)| BytePatch { offset, bytes })
                        .to_vec()
                }),
            };
            match placed {
                Ok(placed) => patches.extend(placed),
                Err(error) => return Ok(Err(Box::new(self.no_room(&error)))),
            }
            clear_old(&mut patches);
        }
        patches.sort_by_key(|patch| patch.offset);
        Ok(Ok(patches))
    }

    fn no_room(&self, error: &FreeSpaceError) -> AuthoringDiagnostic {
        if let Some(blocked) = &self.blocked {
            return blocked.clone();
        }
        let fix = "Remove something else you added first.";
        problem(error.code(), "", error.to_string(), fix)
    }

    /// Whether another list, on any map, has entries in these bytes.
    fn is_read_elsewhere(
        &self,
        block: usize,
        list: &EventList,
        reach: &Range<usize>,
    ) -> Result<bool, AdapterError> {
        for &other in events_blocks(self.rom, self.maps)?.keys() {
            let events = rom_slice(self.rom, other, MAP_EVENTS_SIZE)?;
            for other_list in LISTS {
                let is_own = other == block && other_list.count_at == list.count_at;
                let span = other_list.span(other_list.read(events)?, self.rom.len());
                if !is_own && span.is_some_and(|span| overlaps(&span, reach)) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

/// Why nothing on a map can change alone, or `None` when no other map shares it.
pub(crate) fn shared_words(names: &MapNames, place: Place, others: &[Place]) -> Option<String> {
    let name = |&(bank, index): &Place| names.map_name(bank, index);
    let others: Vec<_> = others.iter().map(name).collect();
    (!others.is_empty()).then(|| {
        let (map, others) = (name(&place), others.join(", "));
        format!("{map} shares everything on it with {others}, so this would change them too")
    })
}

/// Maps that share everything on them. Open it once per call: it reads every map.
pub(crate) struct SharedMaps<'a> {
    maps: &'a MapTableConfig,
    names: MapNames,
    by_block: BTreeMap<usize, Vec<Place>>,
}

impl<'a> SharedMaps<'a> {
    pub(crate) fn open(
        rom: &[u8],
        maps: &'a MapTableConfig,
        names: MapNames,
    ) -> Result<Self, AdapterError> {
        let mut by_block: BTreeMap<usize, Vec<Place>> = BTreeMap::new();
        for place in maps.places() {
            if let Some(block) = events_block(rom, maps, place)? {
                by_block.entry(block).or_default().push(place);
            }
        }
        by_block.retain(|_, places| places.len() > 1);
        Ok(Self {
            maps,
            names,
            by_block,
        })
    }

    /// Why this record can't change alone, or `None` when it can.
    pub(crate) fn why(&self, id: &EntityId) -> Option<String> {
        let (bank, index, _) = parse_map_event_id(id, self.maps).ok()?;
        let place = (bank, index);
        let mut groups = self.by_block.values();
        let mut others = groups.find(|places| places.contains(&place))?.clone();
        others.retain(|other| *other != place);
        shared_words(&self.names, place, &others)
    }
}

/// The map and number a door is sent to when `deleted` may have shifted that number. The doors before
/// every deleted one never move.
pub(crate) fn shifted_door(
    (rom, maps, cfg): (&[u8], &MapTableConfig, &MapEventsConfig),
    deleted: &[(String, EntityId)],
    mutation: &AuthoringMutation,
) -> Option<(Place, u8)> {
    let kind = EventKind::Door;
    let (fields, held) = match mutation {
        AuthoringMutation::Create { fields, .. } => (fields, None),
        AuthoringMutation::Update { id, changes, .. } => {
            (changes, read_event(rom, maps, kind, id).ok())
        }
        _ => return None,
    };
    let is_door = EventKind::of(mutation.schema_id()) == Some(kind);
    if !is_door
        || !["dest_map", "dest_warp"]
            .iter()
            .any(|end| fields.contains_key(*end))
    {
        return None;
    }
    let held = held.map(|door| door.fields).unwrap_or_default();
    let end = |name| fields.get(name).or_else(|| held.get(name));
    let (Some(FieldValue::EntityRef(map)), Some(&FieldValue::U8(door))) =
        (end("dest_map"), end("dest_warp"))
    else {
        return None;
    };
    let to = parse_map_id(&map.as_str().into(), maps).ok()?;
    let gone = deleted.iter().filter_map(|(schema_id, id)| {
        let (bank, index, nth) = parse_map_event_id(id, maps).ok()?;
        (EventKind::of(schema_id) == Some(kind) && (bank, index) == to).then_some(nth)
    });
    let first = gone.min()?;
    let is_number = !cfg.special_warp_ids.contains(&door);
    (is_number && usize::from(door) >= first).then_some((to, door))
}

/// Which of these edits can't be made together, by their place in `edits`: one gives a map its own
/// copy of a list it shares, and another still means bytes of the shared one.
pub(crate) fn split_lists(
    rom: &[u8],
    maps: &MapTableConfig,
    edits: &[StagedEdit],
) -> Result<BTreeSet<usize>, AdapterError> {
    let mut asked: Vec<(usize, Range<usize>, bool)> = Vec::new();
    for (nth, edit) in edits.iter().enumerate() {
        let place = parse_map_event_id(&edit.id, maps);
        let (Some(kind), Ok((bank, index, _))) = (EventKind::of(&edit.schema_id), place) else {
            continue;
        };
        if let Ok((start, list)) = resolve_event_list(rom, maps, bank, index, kind.list()) {
            let copies = !(kind == EventKind::Person && is_in_place(&edit.changes));
            asked.push((nth, start..start.saturating_add(list.len()), copies));
        }
    }
    if asked.len() < 2 || !asked.iter().any(|(_, _, copies)| *copies) {
        return Ok(BTreeSet::new());
    }
    let mut lists = Vec::new();
    for &block in events_blocks(rom, maps)?.keys() {
        let events = rom_slice(rom, block, MAP_EVENTS_SIZE)?;
        for list in LISTS {
            lists.extend(list.span(list.read(events)?, rom.len()));
        }
    }
    let is_shared = |span: &Range<usize>| {
        let readers = lists.iter().filter(|list| overlaps(list, span));
        readers.take(2).count() > 1
    };
    asked.retain(|(_, span, _)| is_shared(span));
    let clashes = |(nth, span, copies): &(usize, Range<usize>, bool)| {
        asked.iter().any(|(other, others, also)| {
            nth != other && (*copies || *also) && overlaps(span, others)
        })
    };
    let split = asked.iter().filter(|edit| clashes(edit));
    Ok(split.map(|(nth, ..)| *nth).collect())
}

/// Only what differs, so changes to neighbours in one list don't collide.
fn changed_runs(start: usize, before: &[u8], after: &[u8]) -> Vec<BytePatch> {
    let mut runs: Vec<BytePatch> = Vec::new();
    for (nth, (_, &byte)) in before
        .iter()
        .zip(after)
        .enumerate()
        .filter(|(_, (before, after))| before != after)
    {
        let offset = start.saturating_add(nth);
        match runs.last_mut() {
            Some(run) if run.offset.saturating_add(run.bytes.len()) == offset => {
                run.bytes.push(byte);
            }
            _ => runs.push(BytePatch {
                offset,
                bytes: vec![byte],
            }),
        }
    }
    runs
}
