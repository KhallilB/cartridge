//! People, doors, triggers and signs: which `map.json` list each is in, and what it holds.

use super::source::{MapFile, Source};
use super::values::{field, link, names, read_only, unknown_entity};
use crate::sdk::*;

/// What a value must be before it is written.
#[derive(Debug, Clone, Copy)]
pub(super) enum Check {
    Across,
    Down,
    Number(i64, i64),
    Symbol(&'static [&'static str]),
    /// A name, or a plain number from 0 up.
    SymbolOrNumber(&'static [&'static str], i64),
    Map,
    Door,
    Script,
    /// This person's name in scripts.
    LocalId,
    OneOf(&'static [&'static str]),
}

#[derive(Debug, Clone, Copy)]
pub(super) struct EventField {
    pub name: &'static str,
    pub json: &'static str,
    pub label: &'static str,
    pub check: Check,
    pub default: WhenUnset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WhenUnset {
    Required,
    Text(&'static str),
    Number(i64),
    /// Left out of the file unless it is given.
    Absent,
}

/// One value of `"type"`, and the fields an item of that type has.
#[derive(Debug)]
pub(super) struct Shape {
    pub kind: &'static str,
    pub fields: &'static [EventField],
    pub can_create: bool,
}

#[derive(Debug)]
pub(super) struct EventList {
    pub schema: &'static str,
    pub label: &'static str,
    /// The list's key in `map.json`.
    pub json: &'static str,
    pub shapes: &'static [Shape],
    pub most: usize,
}

const fn of(
    name: &'static str,
    json: &'static str,
    label: &'static str,
    check: Check,
    default: WhenUnset,
) -> EventField {
    EventField {
        name,
        json,
        label,
        check,
        default,
    }
}

const X: EventField = of("x", "x", "Across", Check::Across, WhenUnset::Required);
const Y: EventField = of("y", "y", "Down", Check::Down, WhenUnset::Required);
const HEIGHT: EventField = of(
    "elevation",
    "elevation",
    "Elevation",
    Check::Number(0, 15),
    WhenUnset::Number(3),
);
const LOOK: EventField = of(
    "graphics_id",
    "graphics_id",
    "Look",
    Check::Symbol(&["OBJ_EVENT_GFX_"]),
    WhenUnset::Required,
);
const SCRIPT: EventField = of(
    "script",
    "script",
    "Script",
    Check::Script,
    WhenUnset::Text("0x0"),
);
const NEEDED_SCRIPT: EventField = of(
    "script",
    "script",
    "Script",
    Check::Script,
    WhenUnset::Required,
);
const RANGE: Check = Check::Number(0, 15);

const PEOPLE: EventList = EventList {
    schema: "map_events",
    label: "People on maps",
    json: "object_events",
    most: 64,
    shapes: &[
        Shape {
            kind: "object",
            can_create: true,
            fields: &[
                of(
                    "local_id",
                    "local_id",
                    "Name in scripts",
                    Check::LocalId,
                    WhenUnset::Absent,
                ),
                LOOK,
                X,
                Y,
                HEIGHT,
                of(
                    "movement_type",
                    "movement_type",
                    "Movement",
                    Check::Symbol(&["MOVEMENT_TYPE_"]),
                    WhenUnset::Text("MOVEMENT_TYPE_FACE_DOWN"),
                ),
                of(
                    "movement_range_x",
                    "movement_range_x",
                    "Walks across",
                    RANGE,
                    WhenUnset::Number(0),
                ),
                of(
                    "movement_range_y",
                    "movement_range_y",
                    "Walks down",
                    RANGE,
                    WhenUnset::Number(0),
                ),
                of(
                    "trainer_type",
                    "trainer_type",
                    "Trainer type",
                    Check::Symbol(&["TRAINER_TYPE_"]),
                    WhenUnset::Text("TRAINER_TYPE_NONE"),
                ),
                of(
                    "trainer_range",
                    "trainer_sight_or_berry_tree_id",
                    "Sees",
                    Check::SymbolOrNumber(&["BERRY_TREE_"], 255),
                    WhenUnset::Text("0"),
                ),
                SCRIPT,
                of(
                    "flag_id",
                    "flag",
                    "Hidden by flag",
                    Check::SymbolOrNumber(&["FLAG_"], 0),
                    WhenUnset::Text("0"),
                ),
            ],
        },
        // A copy of someone on a neighbouring map; only its place and look are its own.
        Shape {
            kind: "clone",
            can_create: false,
            fields: &[LOOK, X, Y],
        },
    ],
};

const DOORS: EventList = EventList {
    schema: "map_warps",
    label: "Doors and warps",
    json: "warp_events",
    most: 255,
    shapes: &[Shape {
        kind: "",
        can_create: true,
        fields: &[
            X,
            Y,
            of(
                "elevation",
                "elevation",
                "Elevation",
                Check::Number(0, 15),
                WhenUnset::Number(0),
            ),
            of(
                "dest_map",
                "dest_map",
                "Leads to map",
                Check::Map,
                WhenUnset::Required,
            ),
            of(
                "dest_warp",
                "dest_warp_id",
                "Leads to door",
                Check::Door,
                WhenUnset::Required,
            ),
        ],
    }],
};

const TRIGGERS: EventList = EventList {
    schema: "map_triggers",
    label: "Step triggers",
    json: "coord_events",
    most: 255,
    shapes: &[
        Shape {
            kind: "trigger",
            can_create: true,
            fields: &[
                X,
                Y,
                HEIGHT,
                of(
                    "var",
                    "var",
                    "Runs when this variable",
                    Check::Symbol(&["VAR_"]),
                    WhenUnset::Required,
                ),
                of(
                    "value",
                    "var_value",
                    "holds this number",
                    Check::SymbolOrNumber(&[], 0xFFFF),
                    WhenUnset::Text("0"),
                ),
                NEEDED_SCRIPT,
            ],
        },
        Shape {
            kind: "weather",
            can_create: true,
            fields: &[
                X,
                Y,
                HEIGHT,
                of(
                    "weather",
                    "weather",
                    "Weather",
                    Check::Symbol(&["COORD_EVENT_WEATHER_"]),
                    WhenUnset::Required,
                ),
            ],
        },
    ],
};

const SIGNS: EventList = EventList {
    schema: "map_signs",
    label: "Signs",
    json: "bg_events",
    most: 255,
    shapes: &[
        Shape {
            kind: "sign",
            can_create: true,
            fields: &[
                X,
                Y,
                HEIGHT,
                of(
                    "facing",
                    "player_facing_dir",
                    "Read when facing",
                    Check::OneOf(&[
                        "BG_EVENT_PLAYER_FACING_ANY",
                        "BG_EVENT_PLAYER_FACING_NORTH",
                        "BG_EVENT_PLAYER_FACING_SOUTH",
                        "BG_EVENT_PLAYER_FACING_EAST",
                        "BG_EVENT_PLAYER_FACING_WEST",
                    ]),
                    WhenUnset::Text("BG_EVENT_PLAYER_FACING_ANY"),
                ),
                NEEDED_SCRIPT,
            ],
        },
        // These need more than this list has, so they can be moved but not made.
        Shape {
            kind: "hidden_item",
            can_create: false,
            fields: &[
                X,
                Y,
                HEIGHT,
                of(
                    "item",
                    "item",
                    "Item",
                    Check::Symbol(&["ITEM_"]),
                    WhenUnset::Required,
                ),
            ],
        },
        Shape {
            kind: "secret_base",
            can_create: false,
            fields: &[X, Y, HEIGHT],
        },
    ],
};

pub(super) const LISTS: &[&EventList] = &[&PEOPLE, &DOORS, &TRIGGERS, &SIGNS];

pub(super) fn list_for(schema_id: &str) -> Option<&'static EventList> {
    LISTS.iter().copied().find(|l| l.schema == schema_id)
}

/// The other name a caller may use for a field.
pub(super) fn field_alias(name: &str) -> &str {
    if name == "sprite" {
        "graphics_id"
    } else {
        name
    }
}

impl EventList {
    pub fn has_kinds(&self) -> bool {
        self.shapes.len() > 1
    }

    pub fn shape(&self, kind: Option<&str>) -> Option<&'static Shape> {
        let shapes = self.shapes;
        match kind {
            Some(kind) => shapes.iter().find(|s| s.kind == kind || s.kind.is_empty()),
            None => shapes.first(),
        }
    }

    pub fn schema(&self, can_edit: bool) -> EntitySchema {
        let mut fields = vec![read_only(field("map_id", "Map", link("maps")))];
        if self.has_kinds() {
            let variants = self.shapes.iter().map(|s| s.kind.into()).collect();
            fields.push(read_only(field(
                "kind",
                "Kind",
                FieldType::Enum { variants },
            )));
        }
        let mut template = std::collections::BTreeMap::new();
        for shape in self.shapes {
            for event_field in shape.fields {
                if fields.iter().any(|f| f.name == event_field.name) {
                    continue;
                }
                fields.push(event_field.descriptor());
            }
        }
        for event_field in self.shapes.first().map_or(&[][..], |s| s.fields) {
            let default = match event_field.default {
                WhenUnset::Required | WhenUnset::Absent => continue,
                WhenUnset::Text(text) => event_field.value(text.into()),
                WhenUnset::Number(number) => event_field.value(number.to_string()),
            };
            template.extend(default.map(|value| (event_field.name.to_string(), value)));
        }
        let mut operations = vec![SchemaOperation::Read];
        if can_edit {
            operations.extend([
                SchemaOperation::Update,
                SchemaOperation::Create,
                SchemaOperation::Delete,
            ]);
        }
        EntitySchema {
            id: self.schema.into(),
            label: self.label.into(),
            fields,
            operations,
            creation_template: can_edit.then_some(template),
            members: None,
        }
    }

    pub fn list(&self, source: &Source<'_>) -> WorkspaceResult<Vec<EntitySummary>> {
        let mut all = Vec::new();
        for map in source.maps()? {
            let json = map.json();
            let items = json.array(json.root()?.raw(self.json).unwrap_or("[]"))?;
            for (n, raw) in items.into_iter().enumerate() {
                let item = json.object(raw)?;
                let what = [
                    "local_id",
                    "graphics_id",
                    "dest_map",
                    "script",
                    "weather",
                    "item",
                    "type",
                ];
                let what = what
                    .iter()
                    .find_map(|key| item.text(key))
                    .unwrap_or_default();
                all.push(EntitySummary {
                    id: EntityId(format!("{}:{n}", map.id)),
                    label: format!("{} {n}: {what}", map.folder),
                });
            }
        }
        Ok(all)
    }

    pub fn read(&self, source: &Source<'_>, id: &EntityId) -> WorkspaceResult<EntityRecord> {
        let unknown = || unknown_entity(self.schema, id.as_str());
        let (map, index) = self.locate(source, id)?.ok_or_else(unknown)?;
        let json = map.json();
        let items = json.array(json.root()?.raw(self.json).unwrap_or("[]"))?;
        let item = json.object(items.get(index).ok_or_else(unknown)?)?;
        let kind = item.text("type");
        let mut fields = std::collections::BTreeMap::new();
        fields.insert("map_id".to_string(), FieldValue::EntityRef(map.id.clone()));
        if let Some(shape) = self.shape(kind.as_deref()) {
            if self.has_kinds() {
                fields.insert("kind".into(), FieldValue::Enum(shape.kind.into()));
            }
            for field in shape.fields {
                let value = item.text(field.json).and_then(|text| field.value(text));
                fields.extend(value.map(|value| (field.name.to_string(), value)));
            }
        }
        Ok(EntityRecord {
            schema_id: self.schema.into(),
            id: id.clone(),
            fields,
        })
    }

    /// The map and place in its list. An id has one spelling, so ids can be compared as text.
    pub fn locate<'s>(
        &self,
        source: &'s Source<'_>,
        id: &EntityId,
    ) -> WorkspaceResult<Option<(&'s MapFile, usize)>> {
        let Some((map_id, index)) = id.as_str().rsplit_once(':') else {
            return Ok(None);
        };
        let place = index
            .parse::<usize>()
            .ok()
            .filter(|n| n.to_string() == index);
        Ok(source.map(map_id)?.zip(place))
    }
}

impl EventField {
    fn descriptor(&self) -> FieldDescriptor {
        let (field_type, limits) = match self.check {
            Check::Across | Check::Down => (FieldType::U16, Some((0, None))),
            Check::Number(min, max) => (FieldType::U8, Some((min, Some(max)))),
            Check::Map => (link("maps"), None),
            Check::Script => (link("map_scripts"), None),
            Check::Symbol(&["OBJ_EVENT_GFX_"]) => (link("overworld_sprites"), None),
            _ => (names(), None),
        };
        let mut descriptor = field(self.name, self.label, field_type);
        if let Some((min, max)) = limits {
            descriptor.constraints.min = Some(min);
            descriptor.constraints.max = max;
        }
        // It holds a door's number, and a `$ref` to a door gives one.
        if matches!(self.check, Check::Door) {
            descriptor.display.link_schema = Some("map_warps".into());
        }
        descriptor
    }

    /// The value in the type the schema gives it, or `None` when it doesn't fit.
    fn value(&self, text: String) -> Option<FieldValue> {
        Some(match self.descriptor().field_type {
            FieldType::U16 => FieldValue::U16(text.parse().ok()?),
            FieldType::U8 => FieldValue::U8(text.parse().ok()?),
            FieldType::EntityRef { .. } => FieldValue::EntityRef(text),
            _ => FieldValue::Text(text),
        })
    }
}
