//! A game that uses every optional part: names, a tall picture, members and notes.

use std::collections::BTreeMap;

use cartridge_lib::homebrew_fixture::{build_homebrew_rom, compute_header_checksum};
use cartridge_lib::sdk::{
    AdapterError, BytePatch, CapabilityDescriptor, CapabilityKind, EntityId, EntityRecord,
    EntitySchema, EntitySummary, FieldConstraints, FieldDescriptor, FieldDisplay, FieldType,
    FieldValue, GameAdapter, NameEntry, Outcome, OutcomeNote, OutcomePart, OutcomePicture,
    OutcomePiece, Picture, ProfileMatch, RecordView, RomHeader, StagedEdit, UNKNOWN_GAME,
};

const GAME_CODE: &str = "BOAT";
const BOAT_AT: usize = 0xC0;
const BOAT: &str = "Heron";
/// In the order the game stores them, after the sail.
const CARGO: [(&str, &str); 2] = [("tea", "Tea"), ("salt", "Salt")];
const SAILS: [(&str, [u8; 4]); 2] = [
    ("Plain sail", [240, 240, 230, 255]),
    ("Striped sail", [200, 40, 40, 255]),
];
const HEAVY: u8 = 10;

pub struct BoatAdapter([EntitySchema; 1]);

impl BoatAdapter {
    pub fn new() -> Self {
        let byte = |name: &str, label: &str, max, display| FieldDescriptor {
            name: name.into(),
            label: label.into(),
            field_type: FieldType::U8,
            constraints: FieldConstraints {
                min: Some(0),
                max: Some(max),
                readonly: false,
            },
            display,
        };
        let look = FieldDisplay {
            names: Some("sails".into()),
            picture: Some("sails".into()),
            ..FieldDisplay::default()
        };
        let mut fields = vec![byte("sail", "Sail", 1, look)];
        fields.extend((0..).zip(CARGO).map(|(member, (name, label))| {
            let display = FieldDisplay {
                group: Some("Cargo".into()),
                member: Some(member),
                ..FieldDisplay::default()
            };
            byte(name, label, 99, display)
        }));
        Self([EntitySchema {
            id: "boats".into(),
            label: "Boats".into(),
            fields,
            operations: Vec::new(),
            creation_template: None,
            members: None,
        }])
    }

    /// Where a value is stored.
    fn offset(&self, field: &str) -> Option<usize> {
        let nth = self.0[0].fields.iter().position(|f| f.name == field)?;
        Some(BOAT_AT + nth)
    }
}

fn part(text: impl Into<String>, field: Option<&str>) -> OutcomePart {
    OutcomePart {
        text: text.into(),
        field: field.map(Into::into),
        label: None,
    }
}

fn number(record: &EntityRecord, field: &str) -> u8 {
    match record.fields.get(field) {
        Some(FieldValue::U8(n)) => *n,
        _ => 0,
    }
}

impl GameAdapter for BoatAdapter {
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
            profile_id: "boats".into(),
            title: "Boats".into(),
            capabilities: vec![
                available(CapabilityKind::EntityRead),
                available(CapabilityKind::EntityEdit),
            ],
        }
    }

    fn schemas(&self) -> &[EntitySchema] {
        &self.0
    }

    fn list_entities(&self, _: &[u8], _: &str) -> Result<Vec<EntitySummary>, AdapterError> {
        Ok(vec![EntitySummary {
            id: "0".into(),
            label: BOAT.into(),
        }])
    }

    fn read_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError> {
        if id.as_str() != "0" {
            return Err(AdapterError::UnknownEntity {
                schema_id: schema_id.into(),
                id: id.clone(),
            });
        }
        let len = self.0[0].fields.len();
        let stored = rom.get(BOAT_AT..BOAT_AT + len);
        let stored = stored.ok_or(AdapterError::OutOfBounds {
            offset: BOAT_AT,
            len,
            rom_len: rom.len(),
        })?;
        let fields = self.0[0].fields.iter().zip(stored);
        Ok(EntityRecord {
            schema_id: schema_id.into(),
            id: id.clone(),
            fields: fields
                .map(|(f, byte)| (f.name.clone(), FieldValue::U8(*byte)))
                .collect(),
        })
    }

    fn stage_edit(&self, _: &[u8], edit: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        let patch = |(field, value): (&String, &FieldValue)| {
            let offset = self.offset(field);
            let offset = offset.ok_or_else(|| AdapterError::UnknownField {
                schema_id: edit.schema_id.clone(),
                field: field.clone(),
            })?;
            let FieldValue::U8(byte) = value else {
                return Err(AdapterError::TypeMismatch {
                    field: field.clone(),
                    expected: "u8",
                });
            };
            Ok(BytePatch {
                offset,
                bytes: vec![*byte],
            })
        };
        edit.changes.iter().map(patch).collect()
    }

    fn name_list(&self, _: &[u8], _: &str) -> Result<Vec<NameEntry>, AdapterError> {
        let sails = (0..).zip(SAILS).map(|(value, (name, _))| NameEntry {
            value,
            name: name.into(),
            detail: None,
        });
        Ok(sails.collect())
    }

    fn view_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<RecordView, AdapterError> {
        let record = self.read_entity(rom, schema_id, id)?;
        let sail = number(&record, "sail");
        let name = SAILS.get(usize::from(sail)).map(|(name, _)| *name);
        let cargo = CARGO.map(|(field, label)| OutcomePiece {
            picture: None,
            title: part(label, None),
            details: vec![part(
                format!("{} crates", number(&record, field)),
                Some(field),
            )],
            summary: None,
        });
        Ok(RecordView {
            names: name
                .map(|n| ("sail".into(), n.into()))
                .into_iter()
                .collect(),
            limits: BTreeMap::new(),
            outcome: Some(Outcome {
                main: OutcomePiece {
                    picture: name.map(|label| OutcomePicture {
                        set: "sails".into(),
                        id: sail.into(),
                        label: label.into(),
                        field: Some("sail".into()),
                    }),
                    title: part(BOAT, None),
                    details: Vec::new(),
                    summary: None,
                },
                members: cargo.into(),
                place: None,
                linked: None,
                link_problem: None,
            }),
            record,
            shared: None,
            availability: BTreeMap::new(),
            derived: Vec::new(),
            member_capabilities: None,
        })
    }

    fn notes(&self, _: &[u8], before: &EntityRecord, after: &EntityRecord) -> Vec<OutcomeNote> {
        let is_new = |field: &str| number(before, field) < HEAVY && number(after, field) >= HEAVY;
        let heavy = CARGO.iter().filter(|(field, _)| is_new(field));
        heavy
            .map(|(field, _)| OutcomeNote {
                field: (*field).into(),
                text: format!("The {BOAT} sits low in the water."),
                offer: None,
            })
            .collect()
    }

    /// Sails are taller than they are wide.
    fn picture(&self, _: &[u8], set: &str, id: u32) -> Result<Picture, AdapterError> {
        let sail = usize::try_from(id).ok().and_then(|id| SAILS.get(id));
        let sail = sail.filter(|_| set == "sails");
        let (_, colour) = sail.ok_or_else(|| AdapterError::UnknownPicture {
            set: set.into(),
            id,
        })?;
        Ok(Picture {
            width: 32,
            height: 48,
            rgba: colour.repeat(32 * 48),
        })
    }
}

/// A test game file with one boat: a plain sail, 3 crates of tea and 5 of salt.
pub fn boat_rom() -> Vec<u8> {
    let mut rom = build_homebrew_rom();
    rom[0xAC..0xB0].copy_from_slice(GAME_CODE.as_bytes());
    rom[0xBD] = compute_header_checksum(&rom);
    rom[BOAT_AT..BOAT_AT + 3].copy_from_slice(&[0, 3, 5]);
    rom
}
