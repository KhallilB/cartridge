use std::collections::BTreeMap;

use super::{
    AdapterError, AuthoringDiagnostic, AuthoringMutation, BitFlagSpec, ByteDiffHunk, BytePatch,
    CapabilityDescriptor, CapabilityKind, DerivedListItem, DerivedValue, DiagnosticSeverity,
    EnableStorageAction, EntityId, EntityRecord, EntitySchema, EntitySummary, FieldAvailability,
    FieldConstraints, FieldDescriptor, FieldDisplay, FieldLimit, FieldType, FieldValue,
    GameAdapter, IntStorage, ListFieldSpec, MemberSchema, NameEntry, Outcome, OutcomePart,
    OutcomePiece, PlatformAdapter, PlatformError, ProfileMatch, RecordRef, RecordView, RomHeader,
    ScaledIntSpec, ScaledIntValue, SchemaOperation, StagedEdit, ValueOrigin,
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
                        display: FieldDisplay::default(),
                    },
                    FieldDescriptor {
                        name: "class".to_string(),
                        label: "Ship Class".to_string(),
                        field_type: FieldType::Enum {
                            variants: vec!["scout".to_string(), "cruiser".to_string()],
                        },
                        constraints: FieldConstraints::default(),
                        display: FieldDisplay::default(),
                    },
                ],
                operations: Vec::new(),
                creation_template: None,
                members: None,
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
        if rom.get(16..20) != Some(b"SHIP") {
            return Err(AdapterError::DowngradedToLayer1("no SHIP tag".into()));
        }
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
                display: FieldDisplay::default(),
            },
            FieldDescriptor {
                name: "raw".to_string(),
                label: "Raw Tag".to_string(),
                field_type: FieldType::Bytes { len: 4 },
                constraints: FieldConstraints::default(),
                display: FieldDisplay::default(),
            },
        ],
        operations: Vec::new(),
        creation_template: None,
        members: None,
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

#[test]
fn entity_schema_backwards_compat_and_entity_ref_round_trip() {
    let legacy_json = r#"{
        "id": "ships",
        "label": "Starships",
        "fields": [
            {
                "name": "hull",
                "label": "Hull Integrity",
                "field_type": { "kind": "u16" },
                "constraints": { "min": 1, "max": 999, "readonly": false }
            }
        ]
    }"#;
    let legacy: EntitySchema = serde_json::from_str(legacy_json).expect("deserialize legacy");
    assert!(legacy.operations.is_empty());
    assert!(legacy.creation_template.is_none());

    let mut template = BTreeMap::new();
    template.insert(
        "pilot".to_string(),
        FieldValue::EntityRef("pilots:0".to_string()),
    );
    let schema = EntitySchema {
        id: "ships".to_string(),
        label: "Starships".to_string(),
        fields: vec![FieldDescriptor {
            name: "pilot".to_string(),
            label: "Pilot".to_string(),
            field_type: FieldType::EntityRef {
                target_schema: "pilots".to_string(),
            },
            constraints: FieldConstraints::default(),
            display: FieldDisplay::default(),
        }],
        operations: vec![
            SchemaOperation::Read,
            SchemaOperation::Update,
            SchemaOperation::Create,
            SchemaOperation::Delete,
        ],
        creation_template: Some(template),
        members: None,
    };
    let json = serde_json::to_string(&schema).expect("serialize schema");
    let back: EntitySchema = serde_json::from_str(&json).expect("deserialize schema");
    assert_eq!(schema, back);
    assert!(json.contains(r#""kind":"entity_ref""#));
    assert!(json.contains(r#""target_schema":"pilots""#));
    assert!(json.contains(r#""operations":["read","update","create","delete"]"#));
    assert!(json.contains(r#""creation_template""#));
}

#[test]
fn authoring_capabilities_round_trip_as_snake_case_json() {
    let cases = [
        (CapabilityKind::EntityCreate, r#""entity_create""#),
        (CapabilityKind::EntityDelete, r#""entity_delete""#),
        (CapabilityKind::ScriptEdit, r#""script_edit""#),
        (CapabilityKind::AssetImport, r#""asset_import""#),
        (CapabilityKind::MapAuthor, r#""map_author""#),
        (CapabilityKind::SourceBuild, r#""source_build""#),
    ];
    for (kind, expected_json) in cases {
        let json = serde_json::to_string(&kind).expect("serialize capability");
        assert_eq!(json, expected_json);
        let back: CapabilityKind = serde_json::from_str(&json).expect("deserialize capability");
        assert_eq!(back, kind);
    }
}

#[test]
fn authoring_mutation_and_diagnostic_round_trip_as_json() {
    let mut fields = BTreeMap::new();
    fields.insert(
        "sprite".to_string(),
        FieldValue::EntityRef("sprites:1".to_string()),
    );
    let mut match_key = BTreeMap::new();
    match_key.insert("slot".to_string(), FieldValue::U8(3));

    let mutations = [
        AuthoringMutation::Create {
            schema_id: "npcs".to_string(),
            id: None,
            fields: fields.clone(),
        },
        AuthoringMutation::Update {
            schema_id: "npcs".to_string(),
            id: EntityId::from("npc_1"),
            changes: fields.clone(),
        },
        AuthoringMutation::Upsert {
            schema_id: "npcs".to_string(),
            match_key,
            fields,
        },
        AuthoringMutation::Delete {
            schema_id: "npcs".to_string(),
            id: EntityId::from("npc_1"),
        },
    ];
    for mutation in mutations {
        let json = serde_json::to_string(&mutation).expect("serialize mutation");
        let back: AuthoringMutation = serde_json::from_str(&json).expect("deserialize mutation");
        assert_eq!(back, mutation);
    }

    let mut constraints = BTreeMap::new();
    constraints.insert("max_colors".to_string(), "15".to_string());
    let diagnostic = AuthoringDiagnostic {
        code: "PALETTE_COLOR_LIMIT_EXCEEDED".to_string(),
        severity: DiagnosticSeverity::Error,
        resource_ref: Some("sprite.hero".to_string()),
        field_path: Some("/palette".to_string()),
        message: "palette has 21 colors".to_string(),
        constraints,
        suggested_fix: Some("set quantize: true".to_string()),
    };
    let json = serde_json::to_string(&diagnostic).expect("serialize diagnostic");
    let back: AuthoringDiagnostic = serde_json::from_str(&json).expect("deserialize diagnostic");
    assert_eq!(back, diagnostic);
    assert!(json.contains(r#""severity":"error""#));
}

#[test]
fn default_game_adapter_mutation_methods_fail_closed_with_diagnostic() {
    let adapter = SyntheticShipAdapter::new();
    let rom = vec![0u8; 32];
    let mutations = [
        (
            AuthoringMutation::Create {
                schema_id: "ships".to_string(),
                id: None,
                fields: BTreeMap::new(),
            },
            CapabilityKind::EntityCreate,
        ),
        (
            AuthoringMutation::Update {
                schema_id: "ships".to_string(),
                id: EntityId::from("0"),
                changes: BTreeMap::new(),
            },
            CapabilityKind::EntityEdit,
        ),
        (
            AuthoringMutation::Upsert {
                schema_id: "ships".to_string(),
                match_key: BTreeMap::new(),
                fields: BTreeMap::new(),
            },
            CapabilityKind::EntityCreate,
        ),
        (
            AuthoringMutation::Delete {
                schema_id: "ships".to_string(),
                id: EntityId::from("0"),
            },
            CapabilityKind::EntityDelete,
        ),
    ];

    for (mutation, expected_cap) in mutations {
        let validate_err = adapter
            .validate_mutation(&rom, &mutation, None)
            .expect_err("default validate_mutation must fail closed");
        let stage_err = adapter
            .stage_mutation(&rom, &mutation, None)
            .expect_err("default stage_mutation must fail closed");

        for err in [validate_err, stage_err] {
            match err {
                AdapterError::UnsupportedCapability {
                    capability,
                    diagnostic,
                } => {
                    assert_eq!(capability, expected_cap);
                    assert_eq!(diagnostic.code, "UNSUPPORTED_CAPABILITY");
                    assert_eq!(diagnostic.severity, DiagnosticSeverity::Error);
                    assert_eq!(diagnostic.resource_ref.as_deref(), Some("ships"));
                    assert!(diagnostic.suggested_fix.is_some());
                }
                other => panic!("expected UnsupportedCapability, got {other:?}"),
            }
        }
    }
}

fn ship_rom() -> Vec<u8> {
    let mut rom = vec![0u8; 32];
    rom[16..20].copy_from_slice(b"SHIP");
    rom[20..22].copy_from_slice(&120u16.to_le_bytes());
    rom
}

fn hull_edit(hull: u16) -> StagedEdit {
    StagedEdit {
        schema_id: "ships".to_string(),
        id: "0".into(),
        changes: BTreeMap::from([("hull".to_string(), FieldValue::U16(hull))]),
    }
}

#[test]
fn an_adapter_without_views_still_answers() {
    let adapter = SyntheticShipAdapter::new();
    let rom = ship_rom();
    let view = adapter
        .view_entity(&rom, "ships", &"0".into())
        .expect("view");
    assert_eq!(
        view.record,
        adapter
            .read_entity(&rom, "ships", &"0".into())
            .expect("read")
    );
    assert!(view.names.is_empty() && view.limits.is_empty() && view.outcome.is_none());
    assert_eq!(
        adapter.name_list(&rom, "nope"),
        Err(AdapterError::UnknownNameList("nope".into()))
    );
}

#[test]
fn ids_that_are_not_places_stay_when_another_record_is_deleted() {
    let adapter = SyntheticShipAdapter::new();
    let [gone, other] = ["0", "1"].map(EntityId::from);
    let after = |kind, id| adapter.id_after_delete(("ships", &gone), (kind, id));
    assert_eq!(after("ships", &gone), None);
    assert_eq!(after("ships", &other), Some(other.clone()));
    assert_eq!(after("ports", &gone), Some(gone.clone()));
}

#[test]
fn descriptors_saved_before_display_hints_still_open() {
    let old = r#"{"name":"hp","label":"HP","field_type":{"kind":"u8"},"constraints":{"min":null,"max":null,"readonly":false}}"#;
    let field: FieldDescriptor = serde_json::from_str(old).expect("old descriptor");
    assert_eq!(field.display, FieldDisplay::default());
}

#[test]
fn numbers_below_zero_keep_their_sign_as_json() {
    for (value, json) in [
        (FieldValue::I8(-3), r#"{"kind":"i8","value":-3}"#),
        (FieldValue::I16(-500), r#"{"kind":"i16","value":-500}"#),
    ] {
        assert_eq!(serde_json::to_string(&value).expect("write"), json);
        assert_eq!(
            serde_json::from_str::<FieldValue>(json).expect("read"),
            value
        );
    }
    let limit = r#"{"min":-20,"max":-1,"reason":null}"#;
    let limit: FieldLimit = serde_json::from_str(limit).expect("limit");
    assert_eq!((limit.min, limit.max), (Some(-20), Some(-1)));
    assert!(serde_json::from_str::<FieldValue>(r#"{"kind":"i8","value":200}"#).is_err());
}

#[test]
fn values_and_limits_saved_before_numbers_had_signs_still_open() {
    let old = r#"{"schema_id":"ships","id":"0","changes":{
        "hp":{"kind":"u8","value":255},"hull":{"kind":"u16","value":65535},
        "price":{"kind":"u32","value":4294967295},"at":{"kind":"pointer","value":134217728}}}"#;
    let edit: StagedEdit = serde_json::from_str(old).expect("old suggestion");
    let values: Vec<_> = edit.changes.into_values().collect();
    let was = [
        FieldValue::Pointer(0x0800_0000),
        FieldValue::U8(255),
        FieldValue::U16(65535),
        FieldValue::U32(u32::MAX),
    ];
    assert_eq!(values, was);
    let old = r#"{"min":0,"max":4294967295,"reason":"Full"}"#;
    let limit: FieldLimit = serde_json::from_str(old).expect("old limit");
    assert_eq!(limit.max, Some(i64::from(u32::MAX)));
}

#[test]
fn an_outcome_saved_before_labels_still_opens() {
    let old = r#"{"text":"9","field":"pace"}"#;
    let part: OutcomePart = serde_json::from_str(old).expect("old part");
    assert_eq!(part.label, None);
    let new = OutcomePart {
        label: Some("Pace".into()),
        ..part
    };
    let json = serde_json::to_string(&new).expect("write");
    assert_eq!(json, r#"{"text":"9","field":"pace","label":"Pace"}"#);
}

#[test]
fn staging_each_edit_keeps_the_good_ones() {
    let adapter = SyntheticShipAdapter::new();
    let rom = ship_rom();
    let (good, bad) = (hull_edit(250), hull_edit(0));
    let staged = adapter
        .stage_each_with_base(&rom, &[good, bad], None)
        .expect("rom is fine");
    assert!(staged[0].is_ok() && staged[1].is_err());
}

#[test]
fn staging_each_edit_fails_whole_on_an_unverified_rom() {
    let adapter = SyntheticShipAdapter::new();
    let staged = adapter.stage_each_with_base(&[0u8; 32], &[hull_edit(250)], None);
    assert!(matches!(staged, Err(AdapterError::DowngradedToLayer1(_))));
}

#[test]
fn map_look_is_refused_by_an_adapter_without_maps() {
    let error = SyntheticShipAdapter::new()
        .map_look(&ship_rom(), &EntityId::from("deck"))
        .expect_err("no maps");
    assert!(matches!(
        error,
        AdapterError::UnsupportedCapability {
            capability: CapabilityKind::MapView,
            ..
        }
    ));
    assert_eq!(
        error.to_string(),
        "UNSUPPORTED_CAPABILITY: Cartridge can't show maps for this game"
    );
}

#[test]
fn outcomes_saved_before_map_look_still_open() {
    let piece = r#"{"picture":null,"title":{"text":"Scout","field":null},"details":[]}"#;
    let old = format!(r#"{{"main":{piece},"members":[]}}"#);
    let outcome: Outcome = serde_json::from_str(&old).expect("old outcome");
    assert_eq!(
        (outcome.place, outcome.linked, outcome.link_problem),
        (None, None, None)
    );
    let old = format!(
        r#"{{"record":{{"schema_id":"ships","id":"1","fields":{{}}}},"names":{{}},"limits":{{}},"outcome":{old}}}"#
    );
    let view: RecordView = serde_json::from_str(&old).expect("old view");
    assert_eq!(view.shared, None);
}

#[test]
fn member_schema_and_field_display_serde_round_trip_and_backward_compat_defaults() {
    let legacy_schema_json = r#"{
        "id": "vessels",
        "label": "Vessels",
        "fields": [
            {
                "name": "crew_0_role",
                "label": "Crew 1 role",
                "field_type": { "kind": "u16" },
                "constraints": { "min": 1, "max": 200, "readonly": false },
                "display": { "short_label": "Role", "group": "Crew", "member": 0, "names": "roles", "picture": null, "technical": false }
            }
        ]
    }"#;
    let legacy: EntitySchema =
        serde_json::from_str(legacy_schema_json).expect("deserialize legacy schema");
    assert_eq!(legacy.members, None);
    assert_eq!(legacy.fields[0].display.member_group, None);
    assert_eq!(legacy.fields[0].display.link_schema, None);
    let legacy_out = serde_json::to_string(&legacy).expect("serialize legacy schema");
    assert!(!legacy_out.contains("members"));
    assert!(!legacy_out.contains("member_group"));
    assert!(!legacy_out.contains("link_schema"));

    let minimal_members_json = r#"{
        "label": "Crew",
        "item_label": "Member",
        "min_count": 1,
        "max_count": 4
    }"#;
    let minimal: MemberSchema =
        serde_json::from_str(minimal_members_json).expect("deserialize minimal member schema");
    assert_eq!(
        minimal,
        MemberSchema {
            label: "Crew".into(),
            item_label: "Member".into(),
            min_count: 1,
            max_count: 4,
            count_field: None,
            order_field: None,
            new_slot_sentinel: None,
            groups: Vec::new(),
            can_add: false,
            can_remove: false,
            can_reorder: false,
            resize_reason: None,
        }
    );

    let full = EntitySchema {
        id: "vessels".into(),
        label: "Vessels".into(),
        fields: vec![FieldDescriptor {
            name: "crew_0_role".into(),
            label: "Crew 1 role".into(),
            field_type: FieldType::U16,
            constraints: FieldConstraints {
                min: Some(1),
                max: Some(200),
                readonly: false,
            },
            display: FieldDisplay {
                short_label: Some("Role".into()),
                group: Some("Crew".into()),
                member: Some(0),
                member_group: Some("Basics".into()),
                names: Some("roles".into()),
                picture: None,
                link_schema: Some("roles".into()),
                technical: false,
            },
        }],
        operations: Vec::new(),
        creation_template: None,
        members: Some(MemberSchema {
            label: "Crew".into(),
            item_label: "Crew member".into(),
            min_count: 1,
            max_count: 4,
            count_field: Some("crew_size".into()),
            order_field: Some("crew_order".into()),
            new_slot_sentinel: Some(255),
            groups: vec!["Basics".into(), "Gear".into()],
            can_add: true,
            can_remove: true,
            can_reorder: true,
            resize_reason: Some("Deck is full".into()),
        }),
    };
    let full_json = serde_json::to_string(&full).expect("serialize full schema");
    let full_back: EntitySchema =
        serde_json::from_str(&full_json).expect("deserialize full schema");
    assert_eq!(full_back, full);
    assert!(full_json.contains(r#""member_group":"Basics""#));
    assert!(full_json.contains(r#""link_schema":"roles""#));
    assert!(full_json.contains(r#""count_field":"crew_size""#));
    assert!(full_json.contains(r#""order_field":"crew_order""#));
    assert!(full_json.contains(r#""new_slot_sentinel":255"#));
}

#[test]
fn sdk_new_value_kinds_serde_round_trip_and_scaled_int_rejects_empty_or_unknown_fields() {
    let field_types = [
        (FieldType::I32, r#"{"kind":"i32"}"#),
        (
            FieldType::ScaledInt(ScaledIntSpec {
                storage: IntStorage::U16,
                raw_max: 255,
                display_max: 31,
            }),
            r#"{"kind":"scaled_int","storage":"u16","raw_max":255,"display_max":31}"#,
        ),
        (
            FieldType::Bitset {
                bits: vec![
                    BitFlagSpec {
                        bit: 0,
                        label: "Rigging".into(),
                        description: Some("Handles sails".into()),
                    },
                    BitFlagSpec {
                        bit: 3,
                        label: "Signal".into(),
                        description: None,
                    },
                ],
                min_selected: Some(1),
                max_selected: Some(2),
            },
            r#"{"kind":"bitset","bits":[{"bit":0,"label":"Rigging","description":"Handles sails"},{"bit":3,"label":"Signal"}],"min_selected":1,"max_selected":2}"#,
        ),
        (
            FieldType::List(ListFieldSpec {
                item_type: Box::new(FieldType::U16),
                item_constraints: FieldConstraints {
                    min: Some(1),
                    max: Some(350),
                    readonly: false,
                },
                min_len: 1,
                max_len: 4,
                empty_value: Some(Box::new(FieldValue::U16(0))),
                gapless: true,
                unique: false,
            }),
            r#"{"kind":"list","item_type":{"kind":"u16"},"item_constraints":{"min":1,"max":350,"readonly":false},"min_len":1,"max_len":4,"empty_value":{"kind":"u16","value":0},"gapless":true,"unique":false}"#,
        ),
    ];
    for (ft, expected_json) in field_types {
        let json = serde_json::to_string(&ft).expect("serialize field type");
        assert_eq!(json, expected_json);
        let back: FieldType = serde_json::from_str(&json).expect("deserialize field type");
        assert_eq!(back, ft);
    }

    let values = [
        (
            FieldValue::I32(-120_000),
            r#"{"kind":"i32","value":-120000}"#,
        ),
        (
            FieldValue::ScaledInt(ScaledIntValue {
                display: Some(15),
                raw: None,
            }),
            r#"{"kind":"scaled_int","value":{"display":15}}"#,
        ),
        (
            FieldValue::ScaledInt(ScaledIntValue {
                display: None,
                raw: Some(300),
            }),
            r#"{"kind":"scaled_int","value":{"raw":300}}"#,
        ),
        (
            FieldValue::ScaledInt(ScaledIntValue {
                display: Some(12),
                raw: Some(100),
            }),
            r#"{"kind":"scaled_int","value":{"display":12,"raw":100}}"#,
        ),
        (FieldValue::Bitset(0b1001), r#"{"kind":"bitset","value":9}"#),
        (
            FieldValue::List(vec![FieldValue::U16(12), FieldValue::U16(34)]),
            r#"{"kind":"list","value":[{"kind":"u16","value":12},{"kind":"u16","value":34}]}"#,
        ),
    ];
    for (val, expected_json) in values {
        let json = serde_json::to_string(&val).expect("serialize field value");
        assert_eq!(json, expected_json);
        let back: FieldValue = serde_json::from_str(&json).expect("deserialize field value");
        assert_eq!(back, val);
    }

    // ScaledIntValue rejects {} and unknown keys; FieldValue rejects unknown outer keys too.
    assert!(serde_json::from_str::<ScaledIntValue>("{}").is_err());
    assert!(serde_json::from_str::<FieldValue>(r#"{"kind":"scaled_int","value":{}}"#).is_err());
    assert!(serde_json::from_str::<ScaledIntValue>(r#"{"display":10,"extra":1}"#).is_err());
    assert!(serde_json::from_str::<FieldValue>(
        r#"{"kind":"scaled_int","value":{"display":10,"extra":1}}"#
    )
    .is_err());
    assert!(
        serde_json::from_str::<FieldValue>(r#"{"kind":"u8","value":10,"extra":true}"#).is_err()
    );
    assert!(serde_json::from_str::<FieldValue>(
        r#"{"kind":"scaled_int","value":{"display":10},"raw":99}"#
    )
    .is_err());
    assert!(serde_json::from_str::<FieldValue>(
        r#"{"kind":"list","value":[{"kind":"u8","value":1,"extra":true}]}"#
    )
    .is_err());

    // NameEntry supports optional detail while preserving backward compatibility.
    let old_entry: NameEntry =
        serde_json::from_str(r#"{"value":4,"name":"Anchor"}"#).expect("old NameEntry");
    assert_eq!(old_entry.detail, None);
    let old_out = serde_json::to_string(&old_entry).expect("serialize old NameEntry");
    assert!(!old_out.contains("detail"));

    let detailed = NameEntry {
        value: 4,
        name: "Anchor".into(),
        detail: Some("Heavy · 90".into()),
    };
    let det_json = serde_json::to_string(&detailed).expect("serialize detailed NameEntry");
    assert_eq!(
        det_json,
        r#"{"value":4,"name":"Anchor","detail":"Heavy · 90"}"#
    );
    let det_back: NameEntry = serde_json::from_str(&det_json).expect("deserialize detailed");
    assert_eq!(det_back, detailed);
}

#[test]
fn sdk_view_availability_and_derived_serde_round_trip_and_defaults() {
    let legacy_view_json = r#"{
        "record": { "schema_id": "vessels", "id": "0", "fields": {} },
        "names": {},
        "limits": {},
        "outcome": {
            "main": { "picture": null, "title": { "text": "Scout", "field": null }, "details": [] },
            "members": []
        }
    }"#;
    let legacy: RecordView =
        serde_json::from_str(legacy_view_json).expect("deserialize legacy view");
    assert!(legacy.availability.is_empty());
    assert!(legacy.derived.is_empty());
    assert_eq!(legacy.outcome.as_ref().expect("outcome").main.summary, None);
    let legacy_out = serde_json::to_string(&legacy).expect("serialize legacy view");
    assert!(!legacy_out.contains("availability"));
    assert!(!legacy_out.contains("derived"));
    assert!(!legacy_out.contains("summary"));

    let states = [
        (FieldAvailability::Stored, r#"{"state":"stored"}"#),
        (
            FieldAvailability::CanBeStored {
                reason: "This layout has no gear slot yet.".into(),
                enable_action: None,
            },
            r#"{"state":"can_be_stored","reason":"This layout has no gear slot yet."}"#,
        ),
        (
            FieldAvailability::CanBeStored {
                reason: "Needs expanded layout.".into(),
                enable_action: Some(EnableStorageAction {
                    label: "Turn on gear".into(),
                    impact: "Moves crew list into free space.".into(),
                    field: "crew_has_gear".into(),
                    value: FieldValue::Bool(true),
                }),
            },
            r#"{"state":"can_be_stored","reason":"Needs expanded layout.","enable_action":{"label":"Turn on gear","impact":"Moves crew list into free space.","field":"crew_has_gear","value":{"kind":"bool","value":true}}}"#,
        ),
        (
            FieldAvailability::NotStored {
                reason: "Always 0 on standard crews.".into(),
            },
            r#"{"state":"not_stored","reason":"Always 0 on standard crews."}"#,
        ),
    ];
    for (avail, expected) in states {
        let json = serde_json::to_string(&avail).expect("serialize availability");
        assert_eq!(json, expected);
        let back: FieldAvailability =
            serde_json::from_str(&json).expect("deserialize availability");
        assert_eq!(back, avail);
    }

    let derived = DerivedValue {
        id: "crew_0_balance".into(),
        label: "Balance".into(),
        value: "Steady".into(),
        items: vec![DerivedListItem {
            text: "Gust".into(),
            detail: Some("Fast · 40".into()),
            target: Some(RecordRef {
                schema_id: "skills".into(),
                id: "1".into(),
            }),
        }],
        member: Some(0),
        group: Some("Traits".into()),
        reason: "Worked out from captain name and role.".into(),
        decided_by: vec![
            ValueOrigin::Field {
                field: "captain".into(),
                label: "Captain".into(),
            },
            ValueOrigin::Record {
                record: RecordRef {
                    schema_id: "roles".into(),
                    id: "2".into(),
                },
                label: "Role".into(),
            },
        ],
    };
    let derived_json = serde_json::to_string(&derived).expect("serialize derived");
    assert!(derived_json.contains(r#""kind":"field""#));
    assert!(derived_json.contains(r#""kind":"record""#));
    let derived_back: DerivedValue =
        serde_json::from_str(&derived_json).expect("deserialize derived");
    assert_eq!(derived_back, derived);

    let full = RecordView {
        record: EntityRecord {
            schema_id: "vessels".into(),
            id: "0".into(),
            fields: BTreeMap::new(),
        },
        names: BTreeMap::new(),
        limits: BTreeMap::new(),
        outcome: Some(Outcome {
            main: OutcomePiece {
                picture: None,
                title: OutcomePart {
                    text: "Scout".into(),
                    field: None,
                    label: None,
                },
                details: Vec::new(),
                summary: Some("2 gear".into()),
            },
            members: Vec::new(),
            place: None,
            linked: None,
            link_problem: None,
        }),
        shared: None,
        availability: BTreeMap::from([(
            "crew_0_gear".into(),
            FieldAvailability::CanBeStored {
                reason: "No gear slot yet.".into(),
                enable_action: None,
            },
        )]),
        derived: vec![derived],
        member_capabilities: None,
    };
    let full_json = serde_json::to_string(&full).expect("serialize full view");
    let full_back: RecordView = serde_json::from_str(&full_json).expect("deserialize full view");
    assert_eq!(full_back, full);
}
