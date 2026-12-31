//! Doors, triggers, scripts and sprites as records.

use std::collections::BTreeMap;

use crate::adapters::gen3::event_lists::*;
use crate::adapters::gen3::events::{parse_map_event_id, resolve_event_list, MapEventsConfig};
use crate::adapters::gen3::map::*;
use crate::adapters::gen3::map_names::MapNames;
use crate::adapters::gen3::names::NameReader;
use crate::sdk::*;

/// The game's own movement for someone who stands and looks around.
pub(super) const LOOKS_AROUND: u8 = 1;
/// The height most ground has.
pub(super) const GROUND: u8 = 3;
pub(super) const LAST_ELEVATION: u8 = 15;

pub(crate) const CANT_MOVE_MAPS: &str =
    "Nothing can move to another map. Remove it here and add it there";

/// These are written where they are, for every map that shares the person.
const IN_PLACE: [&str; 4] = ["graphics_id", "x", "y", "trainer_range"];

pub(crate) fn is_in_place(changes: &BTreeMap<String, FieldValue>) -> bool {
    changes.keys().all(|name| IN_PLACE.contains(&name.as_str()))
}

/// The kinds of thing on a map that can be added, changed and removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EventKind {
    Person,
    Door,
    Trigger,
}

impl EventKind {
    /// Saved suggestions use `map_events` for people, so `map_npcs` is only another way to ask.
    pub(crate) fn of(schema_id: &str) -> Option<Self> {
        match schema_id {
            "map_events" | "map_npcs" => Some(Self::Person),
            "map_warps" => Some(Self::Door),
            "map_triggers" => Some(Self::Trigger),
            _ => None,
        }
    }

    pub(crate) fn schema_id(self) -> &'static str {
        match self {
            Self::Person => "map_events",
            Self::Door => "map_warps",
            Self::Trigger => "map_triggers",
        }
    }

    pub(super) fn list(self) -> &'static EventList {
        match self {
            Self::Person => &PEOPLE,
            Self::Door => &DOORS,
            Self::Trigger => &TRIGGERS,
        }
    }

    /// (field, offset, length) in one entry. People have their own table in `locate`.
    pub(super) fn stored(self) -> &'static [(&'static str, usize, usize)] {
        match self {
            Self::Person => &[],
            Self::Door => &[
                ("x", 0, 2),
                ("y", 2, 2),
                ("elevation", 4, 1),
                ("dest_warp", 5, 1),
                ("dest_map", 6, 2),
            ],
            Self::Trigger => &[
                ("x", 0, 2),
                ("y", 2, 2),
                ("elevation", 4, 1),
                ("var", 6, 2),
                ("value", 8, 2),
                ("script", 12, 4),
            ],
        }
    }
}

fn open(name: &str, label: &str, field_type: FieldType, max: Option<i64>) -> FieldDescriptor {
    let mut field = ro(name, label, field_type);
    field.constraints = FieldConstraints {
        min: max.map(|_| 0),
        max,
        readonly: false,
    };
    field
}

fn link(name: &str, label: &str, target: &str) -> FieldDescriptor {
    let target_schema = target.into();
    let mut field = open(name, label, FieldType::EntityRef { target_schema }, None);
    field.display.link_schema = Some(target.into());
    field
}

fn schema(id: &str, label: &str, fields: Vec<FieldDescriptor>) -> EntitySchema {
    EntitySchema {
        id: id.into(),
        label: label.into(),
        fields,
        operations: vec![SchemaOperation::Read],
        creation_template: None,
        members: None,
    }
}

const ALL_OPERATIONS: [SchemaOperation; 4] = [
    SchemaOperation::Read,
    SchemaOperation::Update,
    SchemaOperation::Create,
    SchemaOperation::Delete,
];

fn template<const N: usize>(
    values: [(&str, FieldValue); N],
) -> Option<BTreeMap<String, FieldValue>> {
    Some(values.map(|(name, value)| (name.into(), value)).into())
}

/// Lets people be added and removed, and their other values be changed.
pub(crate) fn open_people(people: &mut EntitySchema, cfg: &MapEventsConfig) {
    let last_movement = cfg.last_movement_type.unwrap_or(LOOKS_AROUND);
    for (name, max) in [
        ("elevation", Some(LAST_ELEVATION.into())),
        ("movement_type", Some(last_movement.into())),
        ("trainer_type", None),
        ("flag_id", None),
    ] {
        if let Some(field) = people.fields.iter_mut().find(|f| f.name == name) {
            field.constraints = open(name, "", FieldType::U8, max).constraints;
        }
    }
    if let Some(field) = people.fields.iter_mut().find(|f| f.name == "map_id") {
        *field = link("map_id", "Map", "maps");
    }
    let sprite = cfg.sprite_picture.as_ref();
    let links = sprite.map(|set| link("sprite", "Sprite", set));
    let links = links
        .into_iter()
        .chain([link("script", "Script", MAP_SCRIPTS)]);
    people.fields.extend(links.map(|mut field| {
        field.display.technical = true;
        field
    }));
    people.operations = ALL_OPERATIONS.to_vec();
    people.creation_template = template([
        ("elevation", FieldValue::U8(GROUND)),
        ("movement_type", FieldValue::U8(LOOKS_AROUND)),
        ("trainer_type", FieldValue::U16(0)),
        ("trainer_range", FieldValue::U16(0)),
        ("flag_id", FieldValue::U16(0)),
    ]);
}

/// The kinds of record that adding things to maps brings with it.
pub(crate) fn added_schemas(cfg: &MapEventsConfig, last_look: Option<u8>) -> Vec<EntitySchema> {
    use FieldType::{Text, U16, U32, U8};
    let place = || {
        vec![
            link("map_id", "Map", "maps"),
            // How far across and down depends on the map.
            open("x", "Across", U16, None),
            open("y", "Down", U16, None),
            open("elevation", "Elevation", U8, Some(LAST_ELEVATION.into())),
        ]
    };
    let mut doors = place();
    doors.extend([
        link("dest_map", "Goes to", "maps"),
        open("dest_warp", "Arrives at door", U8, Some(255)),
    ]);
    let mut triggers = place();
    triggers.extend([
        open("var", "Variable", U16, None),
        open("value", "Runs at value", U16, Some(65535)),
        link("script", "Script", MAP_SCRIPTS),
    ]);
    let mut offset = ro("script_offset", "Script Offset", U32);
    offset.display.technical = true;
    let scripts = vec![ro("used_by", "Used by", Text { max_len: 255 }), offset];

    let mut schemas = vec![
        schema(EventKind::Door.schema_id(), "Doors", doors),
        schema(EventKind::Trigger.schema_id(), "Triggers", triggers),
        schema(MAP_SCRIPTS, "Scripts", scripts),
    ];
    for changeable in schemas.iter_mut().take(2) {
        changeable.operations = ALL_OPERATIONS.to_vec();
    }
    if let [doors, triggers, ..] = &mut schemas[..] {
        doors.creation_template = template([("elevation", FieldValue::U8(0))]);
        triggers.creation_template = template([
            ("elevation", FieldValue::U8(GROUND)),
            ("value", FieldValue::U16(0)),
        ]);
    }
    if let Some(set) = &cfg.sprite_picture {
        let mut look = open("look", "Look", U8, last_look.map(i64::from));
        look.constraints.readonly = true;
        look.display.picture = Some(set.clone());
        look.display.names = cfg.sprite_names.clone();
        schemas.push(schema(set, "Sprites", vec![look]));
    }
    schemas
}

pub(crate) fn list_events(
    rom: &[u8],
    maps: &MapTableConfig,
    names: &MapNames,
    kind: EventKind,
) -> Result<Vec<EntitySummary>, AdapterError> {
    let list = kind.list();
    let mut out = Vec::new();
    for (bank, index) in maps.places() {
        let (_, entries) = resolve_event_list(rom, maps, bank, index, list)?;
        for (nth, entry) in entries.chunks_exact(list.entry_size).enumerate() {
            let to = match (kind, entry.get(6..8)) {
                (EventKind::Door, Some(&[index, bank])) => goes_to(maps, names, bank, index),
                _ => None,
            };
            let to = to.map_or_else(String::new, |map| format!(" to {map}"));
            let (name, number) = (names.map_name(bank, index), nth.saturating_add(1));
            out.push(EntitySummary {
                id: format!("{bank}:{index}:{nth}").into(),
                label: format!("{} {number}{to}, {name}", list.one),
            });
        }
    }
    Ok(out)
}

fn goes_to(maps: &MapTableConfig, names: &MapNames, bank: u8, index: u8) -> Option<String> {
    let (bank, index) = (usize::from(bank), usize::from(index));
    let known = maps.bank_sizes.get(bank).is_some_and(|&n| index < n);
    known.then(|| names.map_name(bank, index))
}

/// A door or a trigger. People are read by `read_map_event`.
pub(crate) fn read_event(
    rom: &[u8],
    maps: &MapTableConfig,
    kind: EventKind,
    id: &EntityId,
) -> Result<EntityRecord, AdapterError> {
    let unknown = || AdapterError::UnknownEntity {
        schema_id: kind.schema_id().into(),
        id: id.clone(),
    };
    let (bank, index, nth) = parse_map_event_id(id, maps).map_err(|_| unknown())?;
    let (_, entries) = resolve_event_list(rom, maps, bank, index, kind.list())?;
    let mut entries = entries.chunks_exact(kind.list().entry_size);
    let entry = entries.nth(nth).ok_or_else(unknown)?;
    let mut fields = BTreeMap::from([(
        "map_id".to_owned(),
        FieldValue::EntityRef(format!("{bank}:{index}")),
    )]);
    for &(name, at, len) in kind.stored() {
        let value = match (name, len) {
            ("dest_map", _) => {
                let [index, bank] = u16_at(entry, at)?.to_le_bytes();
                FieldValue::EntityRef(format!("{bank}:{index}"))
            }
            ("script", _) => match script_ref(rom, u32_at(entry, at)?) {
                Some(script) => script,
                None => continue,
            },
            (_, 1) => FieldValue::U8(entry.get(at).copied().ok_or_else(unknown)?),
            _ => FieldValue::U16(u16_at(entry, at)?),
        };
        fields.insert(name.into(), value);
    }
    Ok(EntityRecord {
        schema_id: kind.schema_id().into(),
        id: id.clone(),
        fields,
    })
}

/// What `why` keeps from changing on one record: numbers get a limit, links can only be locked.
pub(crate) fn lock_shared(
    record: &EntityRecord,
    why: &str,
    limits: &mut BTreeMap<String, FieldLimit>,
    locked: &mut BTreeMap<String, FieldAvailability>,
) {
    let is_person = record.fields.contains_key("graphics_id");
    for (name, value) in &record.fields {
        let is_place = matches!(name.as_str(), "bank" | "map_index" | "local_id" | "map_id");
        if is_place || (is_person && IN_PLACE.contains(&name.as_str())) {
            continue;
        }
        let only = match *value {
            FieldValue::U8(v) => Some(i64::from(v)),
            FieldValue::U16(v) => Some(i64::from(v)),
            FieldValue::EntityRef(_) if name != "linked_trainer" => None,
            _ => continue,
        };
        let reason = why.to_owned();
        if only.is_some() {
            let (min, max, reason) = (only, only, Some(reason));
            limits.insert(name.clone(), FieldLimit { min, max, reason });
        } else {
            locked.insert(name.clone(), FieldAvailability::NotStored { reason });
        }
    }
}

/// `None` for a pointer to no place in the game, such as nobody's script.
pub(crate) fn script_ref(rom: &[u8], ptr: u32) -> Option<FieldValue> {
    let offset = crate::adapters::gen3_engine::gba_ptr_to_offset(ptr, rom.len()).ok()?;
    Some(FieldValue::EntityRef(script_id(offset)))
}

/// What to call the maps, scripts and sprites a record links to. Open it once per call: it reads every map.
pub(crate) struct LinkNames<'a> {
    maps: &'a MapTableConfig,
    cfg: &'a MapEventsConfig,
    names: MapNames,
    scripts: BTreeMap<EntityId, String>,
    sprites: BTreeMap<EntityId, String>,
}

impl<'a> LinkNames<'a> {
    pub(crate) fn open(
        rom: &[u8],
        maps: &'a MapTableConfig,
        cfg: &'a MapEventsConfig,
        names: MapNames,
        sprites: Vec<EntitySummary>,
    ) -> Result<Self, AdapterError> {
        let by_id = |all: Vec<EntitySummary>| {
            let all = all.into_iter().map(|found| (found.id, found.label));
            all.collect()
        };
        Ok(Self {
            scripts: by_id(list_scripts(rom, maps, &names)?),
            sprites: by_id(sprites),
            maps,
            cfg,
            names,
        })
    }

    pub(crate) fn add_to(&self, record: &EntityRecord, names: &mut BTreeMap<String, String>) {
        for (field, value) in &record.fields {
            let FieldValue::EntityRef(id) = value else {
                continue;
            };
            let name = match field.as_str() {
                "map_id" | "dest_map" => self.map(id),
                "script" => self.scripts.get(&EntityId::from(id.as_str())).cloned(),
                "sprite" => self.sprites.get(&EntityId::from(id.as_str())).cloned(),
                _ => None,
            };
            if let Some(name) = name {
                names.insert(field.clone(), name);
            }
        }
    }

    fn map(&self, id: &str) -> Option<String> {
        let special = |(bank, index): &(u8, u8)| id == format!("{bank}:{index}");
        if self.cfg.special_warp_maps.iter().any(special) {
            return Some("A place the game picks".into());
        }
        let (bank, index) = parse_map_id(&id.into(), self.maps).ok()?;
        Some(self.names.map_name(bank, index))
    }
}

/// Each script once, named after the first who runs it.
pub(crate) fn list_scripts(
    rom: &[u8],
    maps: &MapTableConfig,
    names: &MapNames,
) -> Result<Vec<EntitySummary>, AdapterError> {
    let mut scripts = BTreeMap::new();
    for user in script_uses(rom, maps)? {
        let ((bank, index), number) = (user.place, user.nth.saturating_add(1));
        let map = names.map_name(bank, index);
        let label = || format!("{} {number}'s script, {map}", user.list.one);
        scripts.entry(user.script).or_insert_with(label);
    }
    let summary = |(offset, label)| EntitySummary {
        id: script_id(offset).into(),
        label,
    };
    Ok(scripts.into_iter().map(summary).collect())
}

pub(crate) fn read_script(
    rom: &[u8],
    maps: &MapTableConfig,
    names: &MapNames,
    id: &EntityId,
) -> Result<EntityRecord, AdapterError> {
    let mut used = Vec::new();
    let mut at = None;
    for user in script_uses(rom, maps)? {
        if script_id(user.script) == id.as_str() {
            let ((bank, index), number) = (user.place, user.nth.saturating_add(1));
            let map = names.map_name(bank, index);
            used.push(format!("{} {number} on {map}", user.list.one));
            at = u32::try_from(user.script).ok();
        }
    }
    let at = at.ok_or_else(|| AdapterError::UnknownEntity {
        schema_id: MAP_SCRIPTS.into(),
        id: id.clone(),
    })?;
    Ok(EntityRecord {
        schema_id: MAP_SCRIPTS.into(),
        id: id.clone(),
        fields: BTreeMap::from([
            ("used_by".into(), FieldValue::Text(used.join(", "))),
            ("script_offset".into(), FieldValue::U32(at)),
        ]),
    })
}

/// The sprites someone can be given, up to `last`.
pub(crate) fn list_sprites(last: u8, names: Option<&NameReader<'_>>) -> Vec<EntitySummary> {
    let summary = |sprite: u8| {
        let name = names.and_then(|names| names.shown(sprite.into()));
        EntitySummary {
            id: sprite.to_string().into(),
            label: name.unwrap_or_else(|| format!("Sprite {sprite}")),
        }
    };
    (0..=last).map(summary).collect()
}

/// One spelling per sprite, as for other records.
pub(crate) fn parse_sprite(id: &str, last: u8) -> Option<u8> {
    let sprite = id.parse::<u8>().ok()?;
    (sprite <= last && sprite.to_string() == id).then_some(sprite)
}
