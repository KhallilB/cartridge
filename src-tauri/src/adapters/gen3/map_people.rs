//! What can be changed about a person on a map, how far, and what else changes with it.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use crate::adapters::gen3::event_lists::OBJECT_EVENT_SIZE;
use crate::adapters::gen3::events::{
    parse_map_event_id, read_map_event, resolve_object_events, resolve_trainer_from_script,
    MapEventsConfig, PlaceNotesConfig,
};
use crate::adapters::gen3::locate::OBJECT_EVENT_FIELDS;
use crate::adapters::gen3::map::*;
use crate::adapters::gen3::map_look::{map_look, person_mark, record_ref, People};
use crate::adapters::gen3::map_names::MapNames;
use crate::adapters::gen3::outcome::NAME_SLOT;
use crate::adapters::gen3::pictures::PictureSetConfig;
use crate::adapters::gen3_engine::{check_int_bounds, require_changes, Gen3Profile};
use crate::sdk::*;

/// The highest sprite number someone can be given, or `None` when the profile doesn't say.
pub(crate) fn last_look(
    cfg: &MapEventsConfig,
    sets: &BTreeMap<String, PictureSetConfig>,
) -> Option<u8> {
    let count = sets.get(cfg.sprite_picture.as_ref()?)?.count();
    let first_taken = cfg.runtime_sprites_from.map_or(256, usize::from);
    let last = count.min(first_taken).min(256).checked_sub(1)?;
    u8::try_from(last).ok()
}

pub(crate) fn map_events_schema(
    cfg: &MapEventsConfig,
    sets: &BTreeMap<String, PictureSetConfig>,
) -> EntitySchema {
    use FieldType::{EntityRef, Pointer, Text, U16, U32, U8};
    let open = |name, label, field_type, max| {
        let mut field = ro(name, label, field_type);
        field.constraints = FieldConstraints {
            min: Some(0),
            max,
            readonly: false,
        };
        field.display.group = Some("On the map".into());
        field
    };
    let last_look = last_look(cfg, sets).map(i64::from);
    let mut look = open("graphics_id", "Look", U8, last_look);
    look.constraints.readonly = last_look.is_none();
    look.display.names = cfg.sprite_names.clone();
    look.display.picture = cfg.sprite_picture.clone();
    let mut fields = vec![
        look,
        // How far across and down depends on the map.
        open("x", "Across", U16, None),
        open("y", "Down", U16, None),
        open("trainer_range", "Sees", U16, Some(cfg.max_sight.into())),
    ];
    let target_schema = cfg.linked_trainer_schema.clone();
    let closed = [
        ("map_id", "Map ID", Text { max_len: 16 }),
        ("bank", "Map Bank", U8),
        ("map_index", "Map Index", U8),
        ("local_id", "Local ID", U8),
        ("elevation", "Elevation", U8),
        ("movement_type", "Movement Type", U8),
        ("trainer_type", "Trainer Type", U16),
        ("flag_id", "Flag ID", U16),
        ("script_ptr", "Script Pointer", Pointer),
        ("script_offset", "Script Offset", U32),
        (
            "linked_trainer",
            "Linked Trainer",
            EntityRef { target_schema },
        ),
    ];
    fields.extend(closed.map(|(name, label, field_type)| {
        let mut field = ro(name, label, field_type);
        field.display.technical = true;
        field
    }));
    EntitySchema {
        id: "map_events".into(),
        label: cfg.label.clone(),
        fields,
        operations: vec![SchemaOperation::Update],
        creation_template: None,
        members: None,
    }
}

/// The limits one person adds: their map's edges, and a sprite nobody can pick for them.
/// A map whose size can't be read adds no edges, and `stage_person` then refuses a move.
pub(crate) fn person_limits(
    rom: &[u8],
    maps: &MapTableConfig,
    cfg: &MapEventsConfig,
    person: &EntityRecord,
) -> BTreeMap<String, FieldLimit> {
    let up_to = |max: u32| FieldLimit {
        min: Some(0),
        max: Some(max.into()),
        reason: None,
    };
    let mut limits = BTreeMap::new();
    let layout = parse_map_event_id(&person.id, maps)
        .and_then(|(bank, index, _)| read_layout(rom, map_header(rom, maps, bank, index)?));
    if let Ok(layout) = layout {
        limits.insert("x".into(), up_to(layout.width.saturating_sub(1)));
        limits.insert("y".into(), up_to(layout.height.saturating_sub(1)));
    }
    if let Some(&FieldValue::U8(sprite)) = person.fields.get("graphics_id") {
        if cfg.runtime_sprites_from.is_some_and(|from| sprite >= from) {
            let only = Some(i64::from(sprite));
            let limit = FieldLimit {
                min: only,
                max: only,
                reason: Some("The game picks this while running".into()),
            };
            limits.insert("graphics_id".into(), limit);
        }
    }
    limits
}

/// Each change with its field, so the caller can name it. A value already there is never refused:
/// a map can borrow a bigger map's people, who then stand outside it.
pub(crate) fn stage_person<'e>(
    rom: &[u8],
    maps: &MapTableConfig,
    cfg: &MapEventsConfig,
    schema: &EntitySchema,
    trainer_count: usize,
    edit: &'e StagedEdit,
) -> Result<Vec<(&'e str, BytePatch)>, AdapterError> {
    require_changes(edit)?;
    let person = read_map_event(rom, maps, cfg, trainer_count, &edit.id)?;
    let (bank, index, nth) = parse_map_event_id(&edit.id, maps)?;
    let (first, _) = resolve_object_events(rom, maps, bank, index)?;
    let entry = add_off(first, nth.saturating_mul(OBJECT_EVENT_SIZE))?;
    let limits = person_limits(rom, maps, cfg, &person);

    let stage = |(name, value): (&'e String, &FieldValue)| {
        let refuse = |message: &str| AdapterError::ConstraintViolation {
            field: name.clone(),
            message: message.into(),
        };
        let unknown = || AdapterError::UnknownField {
            schema_id: edit.schema_id.clone(),
            field: name.clone(),
        };
        let field = schema.fields.iter().find(|f| f.name == *name);
        let field = field.ok_or_else(unknown)?;
        if field.constraints.readonly {
            return Err(refuse("can't be changed"));
        }
        let held = person.fields.get(name);
        let held = held.ok_or_else(|| refuse("only someone who fights on sight has this"))?;
        let (number, bytes) = match (&field.field_type, value) {
            (FieldType::U8, &FieldValue::U8(v)) => (i64::from(v), vec![v]),
            (FieldType::U16, &FieldValue::U16(v)) => (i64::from(v), v.to_le_bytes().to_vec()),
            (kind, _) => {
                return Err(AdapterError::TypeMismatch {
                    field: name.clone(),
                    expected: if *kind == FieldType::U8 { "u8" } else { "u16" },
                })
            }
        };
        if held != value {
            let limit = limits.get(name);
            if let Some(reason) = limit.and_then(|l| l.reason.as_ref()) {
                return Err(refuse(reason));
            }
            let bounds = &field.constraints;
            let (min, max) = limit.map_or((bounds.min, bounds.max), |l| (l.min, l.max));
            if max.is_none() {
                return Err(refuse("can't be changed, as this map's size can't be read"));
            }
            check_int_bounds(name, number, min, max)?;
        }
        let stored = OBJECT_EVENT_FIELDS.iter().find(|(f, ..)| f == name);
        let &(_, at, len) = stored.ok_or_else(unknown)?;
        if bytes.len() != len {
            return Err(codec(format!(
                "{name} is not stored in {} bytes",
                bytes.len()
            )));
        }
        let offset = add_off(entry, at)?;
        Ok((name.as_str(), BytePatch { offset, bytes }))
    };
    let mut patches = edit
        .changes
        .iter()
        .map(stage)
        .collect::<Result<Vec<_>, _>>()?;
    patches.sort_by_key(|(_, patch)| patch.offset);
    Ok(patches)
}

/// A map's bank and index.
type Place = (usize, usize);

fn map_ref((bank, index): Place) -> RecordRef {
    record_ref("maps", format!("{bank}:{index}"))
}

/// Where each map's list of people is. A map whose list can't be read is left out.
fn lists_of_people(rom: &[u8], maps: &MapTableConfig) -> Vec<(Place, Range<usize>)> {
    #[cfg(test)]
    effects_tests::WHOLE_GAME_READS.with(|n| n.set(n.get() + 1));
    let list = |(bank, index)| {
        let (start, bytes) = resolve_object_events(rom, maps, bank, index).ok()?;
        Some(((bank, index), start..start.checked_add(bytes.len())?))
    };
    maps.places().filter_map(list).collect()
}

/// `None` when this record is the only one. `kinds` is what to call one other and several.
fn also_changes(others: usize, kinds: [&str; 2], records: Vec<RecordRef>) -> Option<Shared> {
    let [one, several] = kinds;
    let kind = if others == 1 { one } else { several };
    let text = format!("Also changes {others} other {kind}");
    (others > 0).then_some(Shared { text, records })
}

/// Everyone who fights each trainer. Open it once per call: it reads every map.
pub(crate) struct Fighters(BTreeMap<String, Vec<RecordRef>>);

impl Fighters {
    /// Someone several maps share is listed under the first of them.
    pub(crate) fn open(
        rom: &[u8],
        maps: &MapTableConfig,
        cfg: &MapEventsConfig,
        trainers: usize,
    ) -> Self {
        let mut fighters: BTreeMap<String, Vec<RecordRef>> = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for ((bank, index), list) in lists_of_people(rom, maps) {
            for (nth, entry) in list.step_by(OBJECT_EVENT_SIZE).enumerate() {
                let script = add_off(entry, 0x10).and_then(|at| read_u32(rom, at));
                let (true, Ok(script)) = (seen.insert(entry), script) else {
                    continue;
                };
                let (_, battle) = resolve_trainer_from_script(rom, script, cfg, trainers);
                if let Some(battle) = battle {
                    let person = record_ref("map_events", format!("{bank}:{index}:{nth}"));
                    let fighters = fighters.entry(battle.trainer.to_string());
                    fighters.or_default().push(person);
                }
            }
        }
        Self(fighters)
    }

    /// Lists everyone, as the trainer's view can't know who it was opened from.
    pub(crate) fn shared(&self, trainer: &EntityRecord) -> Option<Shared> {
        let fighters = self.0.get(trainer.id.as_str())?;
        let others = fighters.len().saturating_sub(1);
        also_changes(others, ["person", "people"], fighters.clone())
    }
}

/// One record before and after a change.
type Change<'r> = (&'r EntityRecord, &'r EntityRecord);

/// What views and notes about people need. Open it once per call: it reads every map.
pub(crate) struct MapPeople<'a> {
    rom: &'a [u8],
    maps: &'a MapTableConfig,
    cfg: &'a MapEventsConfig,
    people: People<'a>,
    names: MapNames,
    lists: Vec<(Place, Range<usize>)>,
    /// The trainer value that says how they look in battle.
    battle_picture: Option<&'a str>,
    /// Maps already looked at, by id. `None` for one that can't be read.
    looks: BTreeMap<String, Option<MapLook>>,
}

impl<'a> MapPeople<'a> {
    pub(crate) fn open(
        rom: &'a [u8],
        profile: &'a Gen3Profile,
        (maps, cfg, trainers): (&'a MapTableConfig, &'a MapEventsConfig, usize),
        names: MapNames,
    ) -> Self {
        let table = profile.tables.records.get(&cfg.linked_trainer_schema);
        let outcome = table.and_then(|t| t.outcome.as_ref());
        Self {
            rom,
            maps,
            cfg,
            people: People::open(rom, profile, cfg, trainers),
            names,
            lists: lists_of_people(rom, maps),
            battle_picture: outcome.and_then(|o| o.picture.as_deref()),
            looks: BTreeMap::new(),
        }
    }

    pub(crate) fn outcome(&self, person: &EntityRecord) -> Option<Outcome> {
        let (bank, index, nth) = parse_map_event_id(&person.id, self.maps).ok()?;
        let (_, stored) = resolve_object_events(self.rom, self.maps, bank, index).ok()?;
        let entry = stored.as_chunks().0.get(nth)?;
        let place = (bank, index, nth);
        let mark = person_mark(self.rom, &self.people, &self.names, place, entry).ok()?;
        let on_sight = person.fields.contains_key("trainer_range");
        let lost = on_sight && mark.linked.is_none();
        Some(Outcome {
            main: OutcomePiece {
                picture: mark.picture,
                title: OutcomePart {
                    text: mark.name,
                    field: None,
                    label: None,
                },
                details: Vec::new(),
                summary: None,
            },
            members: Vec::new(),
            place: Some(OutcomePlace {
                map: map_ref((bank, index)),
                map_name: self.names.map_name(bank, index),
                x: mark.x,
                y: mark.y,
                x_field: "x".into(),
                y_field: "y".into(),
                reach: mark.reach,
                reach_field: on_sight.then(|| "trainer_range".into()),
            }),
            linked: mark.linked,
            link_problem: lost.then(|| "This person's fight can't be read".into()),
        })
    }

    /// The other maps that list this person.
    pub(crate) fn shared(&self, person: &EntityRecord) -> Option<Shared> {
        let (bank, index, nth) = parse_map_event_id(&person.id, self.maps).ok()?;
        let own = (bank, index);
        let (_, list) = self.lists.iter().find(|(place, _)| *place == own)?;
        let entry = add_off(list.start, nth.saturating_mul(OBJECT_EVENT_SIZE)).ok()?;
        let others = self.lists.iter();
        let others = others.filter(|(place, list)| *place != own && list.contains(&entry));
        let others: Vec<_> = others.map(|(place, _)| map_ref(*place)).collect();
        also_changes(others.len(), ["map", "maps"], others)
    }

    /// `all` is every change made together, as a trainer's look can change with the person's.
    pub(crate) fn notes(
        &mut self,
        (before, after): Change<'_>,
        all: &[Change<'_>],
    ) -> Vec<OutcomeNote> {
        let Some(words) = &self.cfg.place_notes else {
            return Vec::new();
        };
        let changed = |field: &str| before.fields.get(field) != after.fields.get(field);
        let moved = ["x", "y"].into_iter().find(|field| changed(field));
        let mut notes = Vec::new();
        if let Some(field) = moved {
            let square = self.square_notes(words, after).unwrap_or_default();
            notes.extend(square.into_iter().map(|text| (field, text)));
        }
        if changed("graphics_id") && self.keeps_battle_look(after, all) {
            notes.push(("graphics_id", words.look_only.clone()));
        }
        let note = |(field, text): (&str, String)| OutcomeNote {
            field: field.into(),
            text,
            offer: None,
        };
        notes.into_iter().map(note).collect()
    }

    fn square_notes(
        &mut self,
        words: &PlaceNotesConfig,
        person: &EntityRecord,
    ) -> Option<Vec<String>> {
        let (bank, index, _) = parse_map_event_id(&person.id, self.maps).ok()?;
        let (Some(&FieldValue::U16(x)), Some(&FieldValue::U16(y))) =
            (person.fields.get("x"), person.fields.get("y"))
        else {
            return None;
        };
        let map = format!("{bank}:{index}");
        let id = EntityId::from(map.as_str());
        let look = self.looks.entry(map).or_insert_with(|| {
            map_look(
                self.rom,
                self.maps,
                Some(&self.people),
                &self.names,
                false,
                &id,
            )
            .ok()
        });
        let look = look.as_ref()?;
        let square = look
            .rows
            .get(usize::from(y))?
            .as_bytes()
            .get(usize::from(x));
        let here = || look.marks.iter().filter(|mark| (mark.x, mark.y) == (x, y));
        let is_other = |mark: &&MapMark| {
            let own = |record: &RecordRef| record.id == person.id;
            mark.kind == MarkKind::Person && !mark.record.as_ref().is_some_and(own)
        };
        let solid = (square? == &b'#').then(|| words.solid.clone());
        let mut doors = here().filter(|mark| mark.kind == MarkKind::Door);
        let door = doors.next().map(|_| words.door.clone());
        let taken = here().find(is_other);
        let taken = taken.map(|mark| words.taken.replace(NAME_SLOT, &mark.name));
        Some([solid, door, taken].into_iter().flatten().collect())
    }

    /// Whether they have a trainer whose battle picture stays the same.
    fn keeps_battle_look(&self, person: &EntityRecord, all: &[Change<'_>]) -> bool {
        let Some(FieldValue::EntityRef(trainer)) = person.fields.get("linked_trainer") else {
            return false;
        };
        let is_theirs = |r: &EntityRecord| {
            r.schema_id == self.cfg.linked_trainer_schema && r.id.as_str() == trainer
        };
        let looks_new = |(before, after): &Change<'_>| {
            let field = self.battle_picture;
            is_theirs(after) && field.is_some_and(|f| before.fields.get(f) != after.fields.get(f))
        };
        !all.iter().any(looks_new)
    }
}

#[cfg(test)]
#[path = "map_people_test.rs"]
mod tests;

#[cfg(test)]
#[path = "map_people_effects_test.rs"]
mod effects_tests;
