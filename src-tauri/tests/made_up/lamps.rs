//! The smallest game Cartridge can show: two lamps, each with one byte for how it glows.
//! `docs/adding-a-game.md` uses this as its example.

use std::collections::BTreeMap;

use cartridge_lib::homebrew_fixture::{build_homebrew_rom, compute_header_checksum};
use cartridge_lib::sdk::{
    AdapterError, BytePatch, CapabilityDescriptor, CapabilityKind, EntityId, EntityRecord,
    EntitySchema, EntitySummary, FieldConstraints, FieldDescriptor, FieldDisplay, FieldType,
    FieldValue, GameAdapter, NameEntry, ProfileMatch, RomHeader, StagedEdit, UNKNOWN_GAME,
};

const GAME_CODE: &str = "LAMP";
const LAMPS_AT: usize = 0xC0;
const LAMPS: [&str; 2] = ["Gate lamp", "Tower lamp"];
const GLOWS: [&str; 4] = ["Dark", "Dim", "Warm", "Bright"];

pub struct LampAdapter([EntitySchema; 1]);

impl LampAdapter {
    pub fn new() -> Self {
        Self([EntitySchema {
            id: "lamps".into(),
            label: "Lamps".into(),
            fields: vec![FieldDescriptor {
                name: "glow".into(),
                label: "Glow".into(),
                field_type: FieldType::U8,
                constraints: FieldConstraints {
                    min: Some(0),
                    max: Some(3),
                    readonly: false,
                },
                display: FieldDisplay {
                    names: Some("glows".into()),
                    ..FieldDisplay::default()
                },
            }],
            operations: Vec::new(),
            creation_template: None,
            members: None,
        }])
    }

    fn offset(schema_id: &str, id: &EntityId) -> Result<usize, AdapterError> {
        let lamp = id.as_str().parse().ok().filter(|n| *n < LAMPS.len());
        lamp.map(|n: usize| LAMPS_AT + n)
            .ok_or_else(|| AdapterError::UnknownEntity {
                schema_id: schema_id.into(),
                id: id.clone(),
            })
    }
}

impl GameAdapter for LampAdapter {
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
            profile_id: "lamps".into(),
            title: "Lamps".into(),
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
        let lamps = LAMPS.iter().enumerate().map(|(n, label)| EntitySummary {
            id: EntityId(n.to_string()),
            label: (*label).into(),
        });
        Ok(lamps.collect())
    }

    fn read_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError> {
        let offset = Self::offset(schema_id, id)?;
        let glow = rom.get(offset).ok_or(AdapterError::OutOfBounds {
            offset,
            len: 1,
            rom_len: rom.len(),
        })?;
        Ok(EntityRecord {
            schema_id: schema_id.into(),
            id: id.clone(),
            fields: BTreeMap::from([("glow".into(), FieldValue::U8(*glow))]),
        })
    }

    fn stage_edit(&self, _: &[u8], edit: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        let offset = Self::offset(&edit.schema_id, &edit.id)?;
        match edit.changes.get("glow") {
            Some(FieldValue::U8(glow)) if *glow <= 3 => Ok(vec![BytePatch {
                offset,
                bytes: vec![*glow],
            }]),
            _ => Err(AdapterError::ConstraintViolation {
                field: "glow".into(),
                message: "must be 0 to 3".into(),
            }),
        }
    }

    /// Optional. Without it, Glow is a plain number.
    fn name_list(&self, _: &[u8], list: &str) -> Result<Vec<NameEntry>, AdapterError> {
        if list != "glows" {
            return Err(AdapterError::UnknownNameList(list.into()));
        }
        let names = (0..).zip(GLOWS).map(|(value, name)| NameEntry {
            value,
            name: name.into(),
            detail: None,
        });
        Ok(names.collect())
    }
}

/// A test game file whose first lamp is Dim and second is Warm.
pub fn lamp_rom() -> Vec<u8> {
    let mut rom = build_homebrew_rom();
    rom[0xAC..0xB0].copy_from_slice(GAME_CODE.as_bytes());
    rom[0xBD] = compute_header_checksum(&rom);
    rom[LAMPS_AT..LAMPS_AT + 2].copy_from_slice(&[1, 2]);
    rom
}
