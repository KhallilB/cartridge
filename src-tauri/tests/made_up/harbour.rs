//! A game whose guards are called by a class and a name, and whose classes can be renamed too.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use cartridge_lib::homebrew_fixture::{build_homebrew_rom, compute_header_checksum};
use cartridge_lib::sdk::{
    AdapterError, BytePatch, CapabilityDescriptor, CapabilityKind, EntityId, EntityRecord,
    EntitySchema, EntitySummary, FieldConstraints, FieldDescriptor, FieldDisplay, FieldType,
    FieldValue, GameAdapter, ProfileMatch, RecordView, RomHeader, StagedEdit, UNKNOWN_GAME,
};

const GAME_CODE: &str = "HARB";
const GUARDS: &str = "guards";
const CLASSES: &str = "classes";
const GUARDS_AT: usize = 0xC0;
const CLASSES_AT: usize = 0xE0;
/// In no record.
pub const LOOSE_AT: usize = 0xF8;
/// Class, level, coins, awake, then a name.
const GUARD_SIZE: usize = 8;
const GUARD_NAME: usize = 4;
const CLASS_SIZE: usize = 8;
const GUARD_COUNT: usize = 4;
const CLASS_COUNT: usize = 3;

/// How many lists of records are being read, and the most there were at once.
#[derive(Default)]
pub struct Reading {
    now: AtomicUsize,
    pub most: AtomicUsize,
}

pub struct HarbourAdapter {
    schemas: [EntitySchema; 2],
    pub reading: Arc<Reading>,
}

fn field(name: &str, label: &str, field_type: FieldType) -> FieldDescriptor {
    FieldDescriptor {
        name: name.into(),
        label: label.into(),
        field_type,
        constraints: FieldConstraints::default(),
        display: FieldDisplay::default(),
    }
}

fn schema(id: &str, label: &str, fields: Vec<FieldDescriptor>) -> EntitySchema {
    EntitySchema {
        id: id.into(),
        label: label.into(),
        fields,
        operations: Vec::new(),
        creation_template: None,
        members: None,
    }
}

impl HarbourAdapter {
    pub fn new() -> Self {
        let schemas = [
            schema(
                GUARDS,
                "Guards",
                vec![
                    field("level", "Level", FieldType::U8),
                    field("class", "Class", FieldType::U8),
                    field("coins", "Coins", FieldType::I8),
                    field("awake", "Awake", FieldType::Bool),
                    field("name", "Name", FieldType::Text { max_len: 4 }),
                ],
            ),
            schema(
                CLASSES,
                "Classes",
                vec![
                    field("name", "Name", FieldType::Text { max_len: 6 }),
                    field("badge", "Badge", FieldType::Bytes { len: 2 }),
                ],
            ),
        ];
        Self {
            schemas,
            reading: Arc::default(),
        }
    }
}

fn start(schema_id: &str, id: &EntityId) -> Result<usize, AdapterError> {
    let (at, size, count) = match schema_id {
        GUARDS => (GUARDS_AT, GUARD_SIZE, GUARD_COUNT),
        _ => (CLASSES_AT, CLASS_SIZE, CLASS_COUNT),
    };
    let nth = id.as_str().parse().ok().filter(|n| *n < count);
    nth.map(|n: usize| at + n * size)
        .ok_or_else(|| AdapterError::UnknownEntity {
            schema_id: schema_id.into(),
            id: id.clone(),
        })
}

fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn class_name(rom: &[u8], class: u8) -> String {
    let at = CLASSES_AT + usize::from(class) * CLASS_SIZE;
    text(&rom[at..at + 6])
}

impl GameAdapter for HarbourAdapter {
    fn match_rom(&self, header: &RomHeader, _: &[u8]) -> ProfileMatch {
        if header.game_code != GAME_CODE {
            return ProfileMatch::DowngradedToLayer1 {
                reason: UNKNOWN_GAME.into(),
            };
        }
        let available = |kind| CapabilityDescriptor {
            kind,
            available: true,
            reason: None,
        };
        ProfileMatch::Matched {
            profile_id: "harbour".into(),
            title: "Harbour".into(),
            capabilities: vec![
                available(CapabilityKind::EntityRead),
                available(CapabilityKind::EntityEdit),
            ],
        }
    }

    fn schemas(&self) -> &[EntitySchema] {
        &self.schemas
    }

    fn list_entities(
        &self,
        rom: &[u8],
        schema_id: &str,
    ) -> Result<Vec<EntitySummary>, AdapterError> {
        let now = self.reading.now.fetch_add(1, Ordering::SeqCst) + 1;
        self.reading.most.fetch_max(now, Ordering::SeqCst);
        // Long enough for another reader to overlap.
        thread::sleep(Duration::from_micros(200));
        self.reading.now.fetch_sub(1, Ordering::SeqCst);
        let summary = |n: usize, label: String| EntitySummary {
            id: EntityId(n.to_string()),
            label,
        };
        if schema_id == CLASSES {
            let classes = (0..3u8).map(|n| summary(n.into(), class_name(rom, n)));
            return Ok(classes.collect());
        }
        let guards = (0..GUARD_COUNT).map(|n| {
            let guard = &rom[GUARDS_AT + n * GUARD_SIZE..][..GUARD_SIZE];
            let class = class_name(rom, guard[0]);
            summary(n, format!("{class} {}", text(&guard[GUARD_NAME..])))
        });
        Ok(guards.collect())
    }

    fn read_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError> {
        let at = start(schema_id, id)?;
        let stored = &rom[at..at + GUARD_SIZE];
        let fields = if schema_id == CLASSES {
            vec![
                ("name", FieldValue::Text(text(&stored[..6]))),
                ("badge", FieldValue::Bytes(stored[6..].to_vec())),
            ]
        } else {
            vec![
                ("class", FieldValue::U8(stored[0])),
                ("level", FieldValue::U8(stored[1])),
                ("coins", FieldValue::I8(stored[2].cast_signed())),
                ("awake", FieldValue::Bool(stored[3] != 0)),
                ("name", FieldValue::Text(text(&stored[GUARD_NAME..]))),
            ]
        };
        Ok(EntityRecord {
            schema_id: schema_id.into(),
            id: id.clone(),
            fields: fields.into_iter().map(|(n, v)| (n.into(), v)).collect(),
        })
    }

    fn view_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<RecordView, AdapterError> {
        let record = self.read_entity(rom, schema_id, id)?;
        let class = match record.fields.get("class") {
            Some(FieldValue::U8(class)) => Some(("class".into(), class_name(rom, *class))),
            _ => None,
        };
        Ok(RecordView {
            record,
            names: class.into_iter().collect(),
            limits: BTreeMap::new(),
            outcome: None,
            shared: None,
            availability: BTreeMap::new(),
            derived: Vec::new(),
            member_capabilities: None,
        })
    }

    fn stage_edit(&self, _: &[u8], edit: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        let at = start(&edit.schema_id, &edit.id)?;
        let padded = |text: &str, len: usize| {
            let mut bytes = text.as_bytes().to_vec();
            bytes.resize(len, 0);
            bytes
        };
        let patch = |(field, value): (&String, &FieldValue)| {
            let is_class = edit.schema_id == CLASSES;
            let (offset, bytes) = match (field.as_str(), value) {
                ("class", FieldValue::U8(n)) => (0, vec![*n]),
                ("level", FieldValue::U8(n)) => (1, vec![*n]),
                ("coins", FieldValue::I8(n)) => (2, vec![n.cast_unsigned()]),
                ("awake", FieldValue::Bool(on)) => (3, vec![u8::from(*on)]),
                ("name", FieldValue::Text(name)) if is_class => (0, padded(name, 6)),
                ("name", FieldValue::Text(name)) => (GUARD_NAME, padded(name, 4)),
                ("badge", FieldValue::Bytes(badge)) => (6, badge.clone()),
                _ => {
                    return Err(AdapterError::UnknownField {
                        schema_id: edit.schema_id.clone(),
                        field: field.clone(),
                    })
                }
            };
            let offset = at + offset;
            Ok(BytePatch { offset, bytes })
        };
        edit.changes.iter().map(patch).collect()
    }
}

/// A test game file with four guards of three classes. The last guard and its class have no name.
pub fn harbour_rom() -> Vec<u8> {
    let mut rom = build_homebrew_rom();
    rom[0xAC..0xB0].copy_from_slice(GAME_CODE.as_bytes());
    rom[0xBD] = compute_header_checksum(&rom);
    let guards: [&[u8]; GUARD_COUNT] = [
        b"\x00\x0C\x05\x01Ada\0",
        b"\x01\x09\xFD\x00Bram",
        b"\x00\x11\x07\x01Cleo",
        b"\x02\x06\x01\x00\0\0\0\0",
    ];
    rom[GUARDS_AT..CLASSES_AT].copy_from_slice(&guards.concat());
    let classes = b"Pier\0\0\x01\x02Tower\0\x03\x04\0\0\0\0\0\0\x05\x06";
    rom[CLASSES_AT..LOOSE_AT].copy_from_slice(classes);
    rom
}
