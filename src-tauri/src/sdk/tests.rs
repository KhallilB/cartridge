use std::collections::BTreeMap;

use super::{
    AdapterError, ByteDiffHunk, BytePatch, CapabilityDescriptor, CapabilityKind, EntityId,
    EntityRecord, EntitySchema, EntitySummary, FieldConstraints, FieldDescriptor, FieldType,
    FieldValue, GameAdapter, PlatformAdapter, PlatformError, ProfileMatch, RomHeader, StagedEdit,
};

struct SyntheticPlatform;

impl PlatformAdapter for SyntheticPlatform {
    fn probe_header(&self, rom: &[u8]) -> Result<RomHeader, PlatformError> {
        if rom.len() < 16 {
            return Err(PlatformError::TruncatedRom {
                expected_min: 16,
                actual: rom.len(),
            });
        }
        Ok(RomHeader {
            platform_id: "synthetic-handheld".to_string(),
            title: "STARRUNNER".to_string(),
            game_code: "STR1".to_string(),
            maker_code: "00".to_string(),
            version: 1,
            header_checksum_valid: true,
            rom_size: rom.len(),
            sha256: "0".repeat(64),
        })
    }

    fn read_region(&self, rom: &[u8], offset: usize, len: usize) -> Result<Vec<u8>, PlatformError> {
        let end = offset.checked_add(len).ok_or(PlatformError::OutOfBounds {
            offset,
            len,
            rom_len: rom.len(),
        })?;
        if end > rom.len() {
            return Err(PlatformError::OutOfBounds {
                offset,
                len,
                rom_len: rom.len(),
            });
        }
        Ok(rom[offset..end].to_vec())
    }

    fn diff(&self, base: &[u8], modified: &[u8]) -> Result<Vec<ByteDiffHunk>, PlatformError> {
        if base.len() != modified.len() {
            return Err(PlatformError::OutOfBounds {
                offset: base.len().min(modified.len()),
                len: base.len().abs_diff(modified.len()),
                rom_len: base.len(),
            });
        }
        let mut hunks = Vec::new();
        for (offset, (&b, &m)) in base.iter().zip(modified.iter()).enumerate() {
            if b != m {
                hunks.push(ByteDiffHunk {
                    offset,
                    base_bytes: vec![b],
                    new_bytes: vec![m],
                });
            }
        }
        Ok(hunks)
    }
}

struct SyntheticShipAdapter {
    schemas: Vec<EntitySchema>,
}

impl SyntheticShipAdapter {
    fn new() -> Self {
        Self {
            schemas: vec![EntitySchema {
                id: "ships".to_string(),
                label: "Starships".to_string(),
                fields: vec![
                    FieldDescriptor {
                        name: "hull".to_string(),
                        label: "Hull Integrity".to_string(),
                        field_type: FieldType::U16,
                        constraints: FieldConstraints {
                            min: Some(1),
                            max: Some(999),
                            readonly: false,
                        },
                    },
                    FieldDescriptor {
                        name: "class".to_string(),
                        label: "Ship Class".to_string(),
                        field_type: FieldType::Enum {
                            variants: vec!["scout".to_string(), "cruiser".to_string()],
                        },
                        constraints: FieldConstraints::default(),
                    },
                ],
            }],
        }
    }
}

impl GameAdapter for SyntheticShipAdapter {
    fn match_rom(&self, header: &RomHeader, rom: &[u8]) -> ProfileMatch {
        if header.game_code == "STR1" && rom.get(16..20) == Some(b"SHIP") {
            ProfileMatch::Matched {
                profile_id: "starrunner-v1".to_string(),
                title: header.title.clone(),
                capabilities: vec![
                    CapabilityDescriptor {
                        kind: CapabilityKind::EntityRead,
                        available: true,
                        reason: None,
                    },
                    CapabilityDescriptor {
                        kind: CapabilityKind::EntityEdit,
                        available: true,
                        reason: None,
                    },
                ],
            }
        } else {
            ProfileMatch::DowngradedToLayer1 {
                reason: "signature mismatch at 0x10".to_string(),
            }
        }
    }

    fn schemas(&self) -> &[EntitySchema] {
        &self.schemas
    }

    fn list_entities(
        &self,
        _rom: &[u8],
        schema_id: &str,
    ) -> Result<Vec<EntitySummary>, AdapterError> {
        if schema_id != "ships" {
            return Err(AdapterError::UnknownSchema(schema_id.to_string()));
        }
        Ok(vec![EntitySummary {
            id: EntityId::from("0"),
            label: "Vanguard".to_string(),
        }])
    }

    fn read_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError> {
        if schema_id != "ships" {
            return Err(AdapterError::UnknownSchema(schema_id.to_string()));
        }
        if id.as_str() != "0" {
            return Err(AdapterError::UnknownEntity {
                schema_id: schema_id.to_string(),
                id: id.clone(),
            });
        }
        let hull = u16::from_le_bytes([rom[20], rom[21]]);
        let mut fields = BTreeMap::new();
        fields.insert("class".to_string(), FieldValue::Enum("scout".to_string()));
        fields.insert("hull".to_string(), FieldValue::U16(hull));
        Ok(EntityRecord {
            schema_id: schema_id.to_string(),
            id: id.clone(),
            fields,
        })
    }

    fn stage_edit(&self, rom: &[u8], edit: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        if edit.schema_id != "ships" {
            return Err(AdapterError::UnknownSchema(edit.schema_id.clone()));
        }
        if edit.id.as_str() != "0" {
            return Err(AdapterError::UnknownEntity {
                schema_id: edit.schema_id.clone(),
                id: edit.id.clone(),
            });
        }
        let Some(value) = edit.changes.get("hull") else {
            return Err(AdapterError::UnknownField {
                schema_id: edit.schema_id.clone(),
                field: "hull".to_string(),
            });
        };
        let FieldValue::U16(hull) = *value else {
            return Err(AdapterError::TypeMismatch {
                field: "hull".to_string(),
                expected: "u16",
            });
        };
        if hull == 0 || hull > 999 {
            return Err(AdapterError::ConstraintViolation {
                field: "hull".to_string(),
                message: "hull must be in 1..=999".to_string(),
            });
        }
        if rom.len() < 22 {
            return Err(AdapterError::OutOfBounds {
                offset: 20,
                len: 2,
                rom_len: rom.len(),
            });
        }
        Ok(vec![BytePatch {
            offset: 20,
            bytes: hull.to_le_bytes().to_vec(),
        }])
    }
}

#[test]
fn platform_and_game_adapters_work_as_trait_objects() {
    let platform: Box<dyn PlatformAdapter> = Box::new(SyntheticPlatform);
    let game: Box<dyn GameAdapter> = Box::new(SyntheticShipAdapter::new());

    let mut rom = vec![0u8; 32];
    rom[16..20].copy_from_slice(b"SHIP");
    rom[20..22].copy_from_slice(&120u16.to_le_bytes());

    let header = platform.probe_header(&rom).expect("probe header");
    assert!(game.match_rom(&header, &rom).is_matched());
    assert_eq!(game.schemas().len(), 1);

    let list = game.list_entities(&rom, "ships").expect("list entities");
    assert_eq!(list.len(), 1);

    let record = game
        .read_entity(&rom, "ships", &EntityId::from("0"))
        .expect("read entity");
    assert_eq!(record.fields.get("hull"), Some(&FieldValue::U16(120)));

    let mut changes = BTreeMap::new();
    changes.insert("hull".to_string(), FieldValue::U16(250));
    let patches = game
        .stage_edit(
            &rom,
            &StagedEdit {
                schema_id: "ships".to_string(),
                id: EntityId::from("0"),
                changes,
            },
        )
        .expect("stage edit");
    assert_eq!(
        patches,
        vec![BytePatch {
            offset: 20,
            bytes: 250u16.to_le_bytes().to_vec(),
        }]
    );

    // Apply patch to a copy to verify PlatformAdapter::diff and read_region.
    let mut modified = rom.clone();
    for patch in &patches {
        modified[patch.offset..patch.offset + patch.bytes.len()].copy_from_slice(&patch.bytes);
    }
    let hunks = platform.diff(&rom, &modified).expect("diff");
    assert_eq!(hunks.len(), 1);
    assert_eq!(
        platform.read_region(&modified, 20, 2).expect("read region"),
        250u16.to_le_bytes()
    );
}

#[test]
fn profile_match_fails_closed_and_errors_format_cleanly() {
    let platform = SyntheticPlatform;
    let game = SyntheticShipAdapter::new();
    let bad_rom = vec![0u8; 32];
    let header = platform.probe_header(&bad_rom).expect("probe header");

    let matched = game.match_rom(&header, &bad_rom);
    assert!(!matched.is_matched());
    assert_eq!(
        matched,
        ProfileMatch::DowngradedToLayer1 {
            reason: "signature mismatch at 0x10".to_string(),
        }
    );

    let trunc = platform.probe_header(&[0u8; 4]).unwrap_err();
    assert!(trunc.to_string().contains("16"));

    let bad_schema = game.list_entities(&bad_rom, "unknown").unwrap_err();
    assert!(bad_schema.to_string().contains("unknown"));
}

#[test]
fn wire_contracts_round_trip_deterministically_as_json() {
    let schema = EntitySchema {
        id: "ships".to_string(),
        label: "Starships".to_string(),
        fields: vec![
            FieldDescriptor {
                name: "name".to_string(),
                label: "Name".to_string(),
                field_type: FieldType::Text { max_len: 12 },
                constraints: FieldConstraints {
                    min: None,
                    max: None,
                    readonly: true,
                },
            },
            FieldDescriptor {
                name: "raw".to_string(),
                label: "Raw Tag".to_string(),
                field_type: FieldType::Bytes { len: 4 },
                constraints: FieldConstraints::default(),
            },
        ],
    };
    let schema_json = serde_json::to_string(&schema).expect("serialize schema");
    let schema_back: EntitySchema = serde_json::from_str(&schema_json).expect("deserialize schema");
    assert_eq!(schema, schema_back);
    assert!(schema_json.contains(r#""kind":"text""#));
    assert!(schema_json.contains(r#""kind":"bytes""#));

    let cap = CapabilityDescriptor {
        kind: CapabilityKind::HexInspect,
        available: true,
        reason: None,
    };
    let cap_json = serde_json::to_string(&cap).expect("serialize capability");
    let cap_back: CapabilityDescriptor =
        serde_json::from_str(&cap_json).expect("deserialize capability");
    assert_eq!(cap, cap_back);
    assert!(cap_json.contains(r#""kind":"hex_inspect""#));

    let profile_match = ProfileMatch::DowngradedToLayer1 {
        reason: "repointed table".to_string(),
    };
    let match_json = serde_json::to_string(&profile_match).expect("serialize match");
    let match_back: ProfileMatch = serde_json::from_str(&match_json).expect("deserialize match");
    assert_eq!(profile_match, match_back);
    assert!(match_json.contains(r#""status":"downgraded_to_layer1""#));

    let header = RomHeader {
        platform_id: "gba".to_string(),
        title: "HOMEBREW".to_string(),
        game_code: "HB01".to_string(),
        maker_code: "00".to_string(),
        version: 0,
        header_checksum_valid: true,
        rom_size: 256,
        sha256: "a".repeat(64),
    };
    let header_json = serde_json::to_string(&header).expect("serialize header");
    let header_back: RomHeader = serde_json::from_str(&header_json).expect("deserialize header");
    assert_eq!(header, header_back);
}
