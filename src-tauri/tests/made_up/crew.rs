//! Clean-room crew game: declared repeating members, gear slots, scaled proficiency,
//! certifications bitset, gapless skills list with details, derived readiness, and growable count.

use std::collections::BTreeMap;
use std::ops::Range;

use cartridge_lib::homebrew_fixture::{build_homebrew_rom, compute_header_checksum};
use cartridge_lib::sdk::{
    AdapterError, BitFlagSpec, BytePatch, CapabilityDescriptor, CapabilityKind, DerivedValue,
    EntityId, EntityRecord, EntitySchema, EntitySummary, FieldAvailability, FieldConstraints,
    FieldDescriptor, FieldDisplay, FieldLocation, FieldType, FieldValue, GameAdapter, IntStorage,
    ListFieldSpec, MemberSchema, NameEntry, Outcome, OutcomePart, OutcomePiece, ProfileMatch,
    RecordView, RomHeader, ScaledIntSpec, ScaledIntValue, StagedEdit, ValueOrigin, UNKNOWN_GAME,
};

const GAME_CODE: &str = "CREW";
const VESSEL_NAME: &str = "Kestrel";
const VESSEL_AT: usize = 0xC0;
const CREW_AT: usize = 0xD0;
pub const SLOT0_CERTS_AT: usize = CREW_AT + 4;
const SLOT_STRIDE: usize = 16;
const MAX_CREW: usize = 4;

pub const SPARE_GEAR_REASON: &str = "This hull layout has no second gear locker yet.";
pub const MORALE_REASON: &str = "Always worked out from leader, gear, and skills.";

pub const PROFICIENCY_SPEC: ScaledIntSpec = ScaledIntSpec {
    storage: IntStorage::U16,
    raw_max: 255,
    display_max: 31,
};

const CERT_BITS: [(&str, u8); 4] = [("Helm", 0), ("Rigging", 1), ("Signal", 2), ("Engine", 3)];
const CERT_MASK: u32 = 0b1111;

const LEADERS: [(&str, &str, u32); 3] = [
    ("Captain Vance", "Deck · +6 readiness", 6),
    ("Quartermaster Oren", "Logistics · +12 readiness", 12),
    ("Bosun Keel", "Rigging · +9 readiness", 9),
];

const ROLES: [&str; 4] = ["Helmsman", "Navigator", "Rigger", "Engineer"];

const GEAR: [(&str, &str, u32); 5] = [
    ("None", "Empty slot", 0),
    ("Brass Compass", "Nav · +4 readiness", 4),
    ("Storm Lantern", "Signal · +6 readiness", 6),
    ("Iron Wrench", "Repair · +5 readiness", 5),
    ("Spyglass", "Lookout · +8 readiness", 8),
];

const SKILLS: [(u16, &str, &str); 6] = [
    (1, "Grapple", "Deck · Power 60"),
    (2, "Patch Hull", "Repair · Power 0"),
    (3, "Flare Shot", "Signal · Power 85"),
    (4, "Helm Lock", "Steer · Power 40"),
    (5, "Storm Watch", "Lookout · Power 50"),
    (6, "Full Steam", "Engine · Power 95"),
];

pub struct CrewAdapter([EntitySchema; 1]);

impl CrewAdapter {
    pub fn new() -> Self {
        let mut fields = vec![
            FieldDescriptor {
                name: "leader".into(),
                label: "Leader".into(),
                field_type: FieldType::U8,
                constraints: FieldConstraints {
                    min: Some(0),
                    max: Some((LEADERS.len() - 1) as i64),
                    readonly: false,
                },
                display: FieldDisplay {
                    group: Some("Command".into()),
                    names: Some("leaders".into()),
                    ..FieldDisplay::default()
                },
            },
            FieldDescriptor {
                name: "crew_count".into(),
                label: "Crew size".into(),
                field_type: FieldType::U8,
                constraints: FieldConstraints {
                    min: Some(1),
                    max: Some(MAX_CREW as i64),
                    readonly: false,
                },
                display: FieldDisplay {
                    short_label: Some("Size".into()),
                    group: Some("Crew".into()),
                    ..FieldDisplay::default()
                },
            },
        ];

        for slot in 0..MAX_CREW as u8 {
            let num = slot + 1;
            let member_display =
                |short: &str, member_group: &str, names: Option<&str>| FieldDisplay {
                    short_label: Some(short.into()),
                    group: Some("Crew".into()),
                    member: Some(slot),
                    member_group: Some(member_group.into()),
                    names: names.map(Into::into),
                    ..FieldDisplay::default()
                };

            // Declared out of group order to prove MemberSchema.groups controls UI ordering.
            fields.push(FieldDescriptor {
                name: format!("crew_{slot}_gear"),
                label: format!("Member {num} gear"),
                field_type: FieldType::U8,
                constraints: FieldConstraints {
                    min: Some(0),
                    max: Some((GEAR.len() - 1) as i64),
                    readonly: false,
                },
                display: member_display("Gear", "Gear", Some("gear")),
            });
            fields.push(FieldDescriptor {
                name: format!("crew_{slot}_spare_gear"),
                label: format!("Member {num} spare gear"),
                field_type: FieldType::U8,
                constraints: FieldConstraints {
                    min: Some(0),
                    max: Some((GEAR.len() - 1) as i64),
                    readonly: false,
                },
                display: member_display("Spare gear", "Gear", Some("gear")),
            });
            fields.push(FieldDescriptor {
                name: format!("crew_{slot}_role"),
                label: format!("Member {num} role"),
                field_type: FieldType::U8,
                constraints: FieldConstraints {
                    min: Some(0),
                    max: Some((ROLES.len() - 1) as i64),
                    readonly: false,
                },
                display: member_display("Role", "Basics", Some("roles")),
            });
            fields.push(FieldDescriptor {
                name: format!("crew_{slot}_skills"),
                label: format!("Member {num} skills"),
                field_type: FieldType::List(ListFieldSpec {
                    item_type: Box::new(FieldType::U16),
                    item_constraints: FieldConstraints {
                        min: Some(1),
                        max: Some(SKILLS.len() as i64),
                        readonly: false,
                    },
                    min_len: 1,
                    max_len: 4,
                    empty_value: Some(Box::new(FieldValue::U16(0))),
                    gapless: true,
                    unique: true,
                }),
                constraints: FieldConstraints::default(),
                display: member_display("Skills", "Skills", Some("skills")),
            });
            fields.push(FieldDescriptor {
                name: format!("crew_{slot}_proficiency"),
                label: format!("Member {num} proficiency"),
                field_type: FieldType::ScaledInt(PROFICIENCY_SPEC),
                constraints: FieldConstraints::default(),
                display: member_display("Proficiency", "Training", None),
            });
            fields.push(FieldDescriptor {
                name: format!("crew_{slot}_certs"),
                label: format!("Member {num} certifications"),
                field_type: FieldType::Bitset {
                    bits: CERT_BITS
                        .iter()
                        .map(|(label, bit)| BitFlagSpec {
                            bit: *bit,
                            label: (*label).into(),
                            description: None,
                        })
                        .collect(),
                    min_selected: Some(1),
                    max_selected: Some(3),
                },
                constraints: FieldConstraints::default(),
                display: member_display("Certifications", "Training", None),
            });
            fields.push(FieldDescriptor {
                name: format!("crew_{slot}_morale"),
                label: format!("Member {num} morale"),
                field_type: FieldType::U8,
                constraints: FieldConstraints {
                    min: None,
                    max: None,
                    readonly: true,
                },
                display: member_display("Morale", "Training", None),
            });
        }

        Self([EntitySchema {
            id: "vessels".into(),
            label: "Vessels".into(),
            fields,
            operations: Vec::new(),
            creation_template: None,
            members: Some(MemberSchema {
                label: "Crew".into(),
                item_label: "Member".into(),
                min_count: 1,
                max_count: MAX_CREW as u8,
                count_field: Some("crew_count".into()),
                order_field: None,
                new_slot_sentinel: None,
                groups: vec![
                    "Basics".into(),
                    "Skills".into(),
                    "Gear".into(),
                    "Training".into(),
                ],
                can_add: false,
                can_remove: false,
                can_reorder: false,
                resize_reason: None,
            }),
        }])
    }
}

fn slot_offset(slot: usize) -> usize {
    CREW_AT + slot * SLOT_STRIDE
}

fn parse_slot_field(field: &str) -> Option<(usize, &str)> {
    let rest = field.strip_prefix("crew_")?;
    let (slot, suffix) = rest.split_once('_')?;
    let slot: usize = slot.parse().ok()?;
    (slot < MAX_CREW).then_some((slot, suffix))
}

fn read_skills(bytes: &[u8]) -> Vec<FieldValue> {
    let mut raw: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes)
        .collect();
    // Strip trailing empty markers while preserving any pre-existing interior gaps.
    while raw.last() == Some(&0) {
        raw.pop();
    }
    raw.into_iter().map(FieldValue::U16).collect()
}

fn encode_skills(field: &str, items: &[FieldValue]) -> Result<[u8; 8], AdapterError> {
    let mut ids = Vec::with_capacity(items.len());
    let mut seen_empty = false;
    for item in items {
        let FieldValue::U16(id) = *item else {
            return Err(AdapterError::TypeMismatch {
                field: field.into(),
                expected: "list<u16>",
            });
        };
        if id == 0 {
            seen_empty = true;
            continue;
        }
        if seen_empty {
            return Err(AdapterError::ConstraintViolation {
                field: field.into(),
                message: "can't leave an empty slot before another entry".into(),
            });
        }
        if usize::from(id) > SKILLS.len() {
            return Err(AdapterError::ConstraintViolation {
                field: field.into(),
                message: format!("entries must be 1 to {}", SKILLS.len()),
            });
        }
        if ids.contains(&id) {
            return Err(AdapterError::ConstraintViolation {
                field: field.into(),
                message: "can't repeat entries".into(),
            });
        }
        ids.push(id);
    }
    if ids.is_empty() {
        return Err(AdapterError::ConstraintViolation {
            field: field.into(),
            message: "must have at least 1".into(),
        });
    }
    if items.len() > 4 {
        return Err(AdapterError::ConstraintViolation {
            field: field.into(),
            message: "can have at most 4".into(),
        });
    }
    let mut out = [0u8; 8];
    for (idx, id) in ids.into_iter().enumerate() {
        out[idx * 2..idx * 2 + 2].copy_from_slice(&id.to_le_bytes());
    }
    Ok(out)
}

fn resolve_proficiency(
    field: &str,
    cur_raw: u32,
    req: ScaledIntValue,
) -> Result<u16, AdapterError> {
    let cur = ScaledIntValue {
        display: PROFICIENCY_SPEC.raw_to_display(cur_raw),
        raw: Some(cur_raw),
    };
    if PROFICIENCY_SPEC.values_equivalent(cur, req) {
        return Ok(cur_raw as u16);
    }
    let next = match (req.display, req.raw) {
        (Some(d), Some(r))
            if r <= PROFICIENCY_SPEC.raw_max && PROFICIENCY_SPEC.raw_to_display(r) == Some(d) =>
        {
            r
        }
        (Some(d), None) => {
            PROFICIENCY_SPEC
                .display_to_raw(d)
                .ok_or_else(|| AdapterError::ConstraintViolation {
                    field: field.into(),
                    message: format!("must be 0 to {}", PROFICIENCY_SPEC.display_max),
                })?
        }
        (None, Some(r)) if r <= PROFICIENCY_SPEC.raw_max => r,
        _ => {
            return Err(AdapterError::ConstraintViolation {
                field: field.into(),
                message: format!("must be 0 to {}", PROFICIENCY_SPEC.display_max),
            });
        }
    };
    Ok(next as u16)
}

fn part(text: impl Into<String>, field: Option<&str>) -> OutcomePart {
    OutcomePart {
        text: text.into(),
        field: field.map(Into::into),
        label: None,
    }
}

fn labelled(label: &str, text: impl Into<String>, field: &str) -> OutcomePart {
    OutcomePart {
        label: Some(label.into()),
        ..part(text, Some(field))
    }
}

fn skill_name(id: u16) -> Option<&'static str> {
    SKILLS
        .iter()
        .find(|(code, _, _)| *code == id)
        .map(|(_, name, _)| *name)
}

impl GameAdapter for CrewAdapter {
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
            profile_id: "crew".into(),
            title: "Tidewatch Crew".into(),
            capabilities: vec![
                available(CapabilityKind::EntityRead),
                available(CapabilityKind::EntityEdit),
            ],
        }
    }

    fn schemas(&self) -> &[EntitySchema] {
        &self.0
    }

    fn list_entities(&self, _: &[u8], schema_id: &str) -> Result<Vec<EntitySummary>, AdapterError> {
        if schema_id != "vessels" {
            return Err(AdapterError::UnknownSchema(schema_id.into()));
        }
        Ok(vec![EntitySummary {
            id: "0".into(),
            label: VESSEL_NAME.into(),
        }])
    }

    fn read_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError> {
        if schema_id != "vessels" {
            return Err(AdapterError::UnknownSchema(schema_id.into()));
        }
        if id.as_str() != "0" {
            return Err(AdapterError::UnknownEntity {
                schema_id: schema_id.into(),
                id: id.clone(),
            });
        }
        let needed = slot_offset(MAX_CREW);
        if rom.len() < needed {
            return Err(AdapterError::OutOfBounds {
                offset: VESSEL_AT,
                len: needed - VESSEL_AT,
                rom_len: rom.len(),
            });
        }
        let leader = rom[VESSEL_AT];
        let count = rom[VESSEL_AT + 1];
        if !(1..=MAX_CREW as u8).contains(&count) {
            return Err(AdapterError::CodecError(format!(
                "invalid crew count {count}"
            )));
        }
        let mut fields = BTreeMap::new();
        fields.insert("leader".into(), FieldValue::U8(leader));
        fields.insert("crew_count".into(), FieldValue::U8(count));
        for slot in 0..usize::from(count) {
            let at = slot_offset(slot);
            let role = rom[at];
            let gear = rom[at + 1];
            let raw_prof = u32::from(u16::from_le_bytes([rom[at + 2], rom[at + 3]]));
            let certs = u32::from(rom[at + 4]) & CERT_MASK;
            let skills = read_skills(&rom[at + 5..at + 13]);
            fields.insert(format!("crew_{slot}_role"), FieldValue::U8(role));
            fields.insert(format!("crew_{slot}_gear"), FieldValue::U8(gear));
            fields.insert(
                format!("crew_{slot}_proficiency"),
                FieldValue::ScaledInt(ScaledIntValue {
                    display: PROFICIENCY_SPEC.raw_to_display(raw_prof),
                    raw: Some(raw_prof),
                }),
            );
            fields.insert(format!("crew_{slot}_certs"), FieldValue::Bitset(certs));
            fields.insert(format!("crew_{slot}_skills"), FieldValue::List(skills));
        }
        Ok(EntityRecord {
            schema_id: schema_id.into(),
            id: id.clone(),
            fields,
        })
    }

    fn locate_fields(
        &self,
        rom: &[u8],
        ranges: &[Range<usize>],
    ) -> Result<Vec<FieldLocation>, AdapterError> {
        let count = usize::from(*rom.get(VESSEL_AT + 1).unwrap_or(&0)).min(MAX_CREW);
        let mut spans: Vec<(String, Range<usize>)> = vec![
            ("leader".into(), VESSEL_AT..VESSEL_AT + 1),
            ("crew_count".into(), VESSEL_AT + 1..VESSEL_AT + 2),
        ];
        for slot in 0..count {
            let at = slot_offset(slot);
            spans.push((format!("crew_{slot}_role"), at..at + 1));
            spans.push((format!("crew_{slot}_gear"), at + 1..at + 2));
            spans.push((format!("crew_{slot}_proficiency"), at + 2..at + 4));
            spans.push((format!("crew_{slot}_certs"), at + 4..at + 5));
            spans.push((format!("crew_{slot}_skills"), at + 5..at + 13));
        }
        let overlaps = |bytes: &Range<usize>| {
            ranges
                .iter()
                .any(|r| r.start < bytes.end && bytes.start < r.end)
        };
        Ok(spans
            .into_iter()
            .filter(|(_, bytes)| overlaps(bytes))
            .map(|(field, bytes)| FieldLocation {
                schema_id: "vessels".into(),
                id: "0".into(),
                entity_label: VESSEL_NAME.into(),
                field,
                bytes,
                stored: true,
            })
            .collect())
    }

    fn stage_edit(&self, rom: &[u8], edit: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        if edit.schema_id != "vessels" {
            return Err(AdapterError::UnknownSchema(edit.schema_id.clone()));
        }
        if edit.id.as_str() != "0" {
            return Err(AdapterError::UnknownEntity {
                schema_id: edit.schema_id.clone(),
                id: edit.id.clone(),
            });
        }
        let orig_count = usize::from(rom[VESSEL_AT + 1]);
        let next_count = match edit.changes.get("crew_count") {
            Some(FieldValue::U8(n)) if (1..=MAX_CREW as u8).contains(n) => usize::from(*n),
            Some(FieldValue::U8(_)) => {
                return Err(AdapterError::ConstraintViolation {
                    field: "crew_count".into(),
                    message: format!("must be 1 to {MAX_CREW}"),
                });
            }
            Some(_) => {
                return Err(AdapterError::TypeMismatch {
                    field: "crew_count".into(),
                    expected: "u8",
                });
            }
            None => orig_count,
        };

        // Accumulate patches by offset so growing a slot and overriding its fields never overlaps.
        let mut by_offset: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
        for slot in orig_count..next_count {
            let at = slot_offset(slot);
            by_offset.insert(at, vec![1]);
            by_offset.insert(at + 1, vec![1]);
            by_offset.insert(at + 2, 99u16.to_le_bytes().to_vec());
            by_offset.insert(at + 4, vec![0b0001]);
            let mut skills = [0u8; 8];
            skills[0..2].copy_from_slice(&1u16.to_le_bytes());
            by_offset.insert(at + 5, skills.to_vec());
        }

        for (field, value) in &edit.changes {
            if field == "leader" {
                let FieldValue::U8(leader) = *value else {
                    return Err(AdapterError::TypeMismatch {
                        field: field.clone(),
                        expected: "u8",
                    });
                };
                if usize::from(leader) >= LEADERS.len() {
                    return Err(AdapterError::ConstraintViolation {
                        field: field.clone(),
                        message: format!("must be 0 to {}", LEADERS.len() - 1),
                    });
                }
                by_offset.insert(VESSEL_AT, vec![leader]);
                continue;
            }
            if field == "crew_count" {
                by_offset.insert(VESSEL_AT + 1, vec![next_count as u8]);
                continue;
            }
            let Some((slot, suffix)) = parse_slot_field(field) else {
                return Err(AdapterError::UnknownField {
                    schema_id: edit.schema_id.clone(),
                    field: field.clone(),
                });
            };
            if suffix == "spare_gear" {
                return Err(AdapterError::ConstraintViolation {
                    field: field.clone(),
                    message: SPARE_GEAR_REASON.into(),
                });
            }
            if suffix == "morale" {
                return Err(AdapterError::ConstraintViolation {
                    field: field.clone(),
                    message: MORALE_REASON.into(),
                });
            }
            if slot >= next_count {
                return Err(AdapterError::ConstraintViolation {
                    field: field.clone(),
                    message: format!(
                        "Crew size must be at least {} to edit this member",
                        slot + 1
                    ),
                });
            }
            let at = slot_offset(slot);
            match suffix {
                "role" => {
                    let FieldValue::U8(role) = value else {
                        return Err(AdapterError::TypeMismatch {
                            field: field.clone(),
                            expected: "u8",
                        });
                    };
                    if usize::from(*role) >= ROLES.len() {
                        return Err(AdapterError::ConstraintViolation {
                            field: field.clone(),
                            message: format!("must be 0 to {}", ROLES.len() - 1),
                        });
                    }
                    by_offset.insert(at, vec![*role]);
                }
                "gear" => {
                    let FieldValue::U8(gear) = value else {
                        return Err(AdapterError::TypeMismatch {
                            field: field.clone(),
                            expected: "u8",
                        });
                    };
                    if usize::from(*gear) >= GEAR.len() {
                        return Err(AdapterError::ConstraintViolation {
                            field: field.clone(),
                            message: format!("must be 0 to {}", GEAR.len() - 1),
                        });
                    }
                    by_offset.insert(at + 1, vec![*gear]);
                }
                "proficiency" => {
                    let FieldValue::ScaledInt(req) = value else {
                        return Err(AdapterError::TypeMismatch {
                            field: field.clone(),
                            expected: "scaled_int",
                        });
                    };
                    let cur_raw = if slot < orig_count {
                        u32::from(u16::from_le_bytes([rom[at + 2], rom[at + 3]]))
                    } else {
                        99
                    };
                    let next_raw = resolve_proficiency(field, cur_raw, *req)?;
                    by_offset.insert(at + 2, next_raw.to_le_bytes().to_vec());
                }
                "certs" => {
                    let FieldValue::Bitset(mask) = value else {
                        return Err(AdapterError::TypeMismatch {
                            field: field.clone(),
                            expected: "bitset",
                        });
                    };
                    if mask & !CERT_MASK != 0 {
                        return Err(AdapterError::ConstraintViolation {
                            field: field.clone(),
                            message: "contains unknown flags".into(),
                        });
                    }
                    let selected = mask.count_ones();
                    if !(1..=3).contains(&selected) {
                        return Err(AdapterError::ConstraintViolation {
                            field: field.clone(),
                            message: if selected < 1 {
                                "select at least 1".into()
                            } else {
                                "select at most 3".into()
                            },
                        });
                    }
                    let base = if slot < orig_count { rom[at + 4] } else { 0 };
                    let merged = (base & !(CERT_MASK as u8)) | ((*mask & CERT_MASK) as u8);
                    by_offset.insert(at + 4, vec![merged]);
                }
                "skills" => {
                    let FieldValue::List(items) = value else {
                        return Err(AdapterError::TypeMismatch {
                            field: field.clone(),
                            expected: "list<u16>",
                        });
                    };
                    let encoded = encode_skills(field, items)?;
                    by_offset.insert(at + 5, encoded.to_vec());
                }
                _ => {
                    return Err(AdapterError::UnknownField {
                        schema_id: edit.schema_id.clone(),
                        field: field.clone(),
                    });
                }
            }
        }

        Ok(by_offset
            .into_iter()
            .map(|(offset, bytes)| BytePatch { offset, bytes })
            .collect())
    }

    fn name_list(&self, _: &[u8], list: &str) -> Result<Vec<NameEntry>, AdapterError> {
        match list {
            "leaders" => Ok(LEADERS
                .iter()
                .enumerate()
                .map(|(value, (name, detail, _))| NameEntry {
                    value: value as u32,
                    name: (*name).into(),
                    detail: Some((*detail).into()),
                })
                .collect()),
            "roles" => Ok(ROLES
                .iter()
                .enumerate()
                .map(|(value, name)| NameEntry {
                    value: value as u32,
                    name: (*name).into(),
                    detail: None,
                })
                .collect()),
            "gear" => Ok(GEAR
                .iter()
                .enumerate()
                .map(|(value, (name, detail, _))| NameEntry {
                    value: value as u32,
                    name: (*name).into(),
                    detail: Some((*detail).into()),
                })
                .collect()),
            "skills" => Ok(SKILLS
                .iter()
                .map(|(value, name, detail)| NameEntry {
                    value: u32::from(*value),
                    name: (*name).into(),
                    detail: Some((*detail).into()),
                })
                .collect()),
            _ => Err(AdapterError::UnknownNameList(list.into())),
        }
    }

    fn view_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<RecordView, AdapterError> {
        let record = self.read_entity(rom, schema_id, id)?;
        let leader_idx = match record.fields.get("leader") {
            Some(FieldValue::U8(n)) => usize::from(*n),
            _ => 0,
        };
        let (leader_name, _, leader_bonus) = LEADERS
            .get(leader_idx)
            .copied()
            .unwrap_or(("Unknown", "", 0));
        let count = match record.fields.get("crew_count") {
            Some(FieldValue::U8(n)) => usize::from(*n),
            _ => 0,
        };

        let mut names = BTreeMap::new();
        names.insert("leader".into(), leader_name.into());
        let mut availability = BTreeMap::new();
        let mut derived = Vec::new();
        let mut members = Vec::new();

        for slot in 0..count {
            let role_key = format!("crew_{slot}_role");
            let gear_key = format!("crew_{slot}_gear");
            let spare_key = format!("crew_{slot}_spare_gear");
            let prof_key = format!("crew_{slot}_proficiency");
            let certs_key = format!("crew_{slot}_certs");
            let skills_key = format!("crew_{slot}_skills");
            let morale_key = format!("crew_{slot}_morale");

            let role_idx = match record.fields.get(&role_key) {
                Some(FieldValue::U8(n)) => usize::from(*n),
                _ => 0,
            };
            let role_name = ROLES.get(role_idx).copied().unwrap_or("Unknown");
            names.insert(role_key.clone(), role_name.into());

            let gear_idx = match record.fields.get(&gear_key) {
                Some(FieldValue::U8(n)) => usize::from(*n),
                _ => 0,
            };
            let (gear_name, _, gear_bonus) =
                GEAR.get(gear_idx).copied().unwrap_or(("Unknown", "", 0));
            names.insert(gear_key.clone(), gear_name.into());

            let prof_display = match record.fields.get(&prof_key) {
                Some(FieldValue::ScaledInt(v)) => v.display.unwrap_or(0),
                _ => 0,
            };
            let cert_count = match record.fields.get(&certs_key) {
                Some(FieldValue::Bitset(mask)) => (mask & CERT_MASK).count_ones(),
                _ => 0,
            };
            let skill_ids: Vec<u16> = match record.fields.get(&skills_key) {
                Some(FieldValue::List(items)) => items
                    .iter()
                    .filter_map(|v| match v {
                        FieldValue::U16(id) if *id > 0 => Some(*id),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            };
            let skill_names: Vec<&str> =
                skill_ids.iter().filter_map(|id| skill_name(*id)).collect();
            if !skill_names.is_empty() {
                names.insert(skills_key.clone(), skill_names.join(", "));
            }

            availability.insert(
                spare_key,
                FieldAvailability::CanBeStored {
                    reason: SPARE_GEAR_REASON.into(),
                    enable_action: None,
                },
            );
            availability.insert(
                morale_key,
                FieldAvailability::NotStored {
                    reason: MORALE_REASON.into(),
                },
            );

            let readiness = leader_bonus
                + gear_bonus
                + prof_display
                + (skill_ids.len() as u32) * 4
                + cert_count * 3;
            derived.push(DerivedValue {
                id: format!("crew_{slot}_readiness"),
                label: "Readiness".into(),
                value: readiness.to_string(),
                items: Vec::new(),
                member: Some(slot as u8),
                group: Some("Training".into()),
                reason: "Worked out from leader, gear, proficiency, certifications, and skills."
                    .into(),
                decided_by: vec![
                    ValueOrigin::Field {
                        field: "leader".into(),
                        label: "Leader".into(),
                    },
                    ValueOrigin::Field {
                        field: gear_key.clone(),
                        label: "Gear".into(),
                    },
                    ValueOrigin::Field {
                        field: prof_key.clone(),
                        label: "Proficiency".into(),
                    },
                    ValueOrigin::Field {
                        field: certs_key.clone(),
                        label: "Certifications".into(),
                    },
                    ValueOrigin::Field {
                        field: skills_key.clone(),
                        label: "Skills".into(),
                    },
                ],
            });

            members.push(OutcomePiece {
                picture: None,
                title: part(role_name, Some(&role_key)),
                details: vec![part(format!("Prof {prof_display}/31"), Some(&prof_key))],
                summary: Some(format!("{gear_name} · {} skills", skill_ids.len())),
            });
        }

        Ok(RecordView {
            record,
            names,
            limits: BTreeMap::new(),
            outcome: Some(Outcome {
                main: OutcomePiece {
                    picture: None,
                    title: part(VESSEL_NAME, None),
                    details: vec![
                        labelled("Leader", leader_name, "leader"),
                        labelled("Crew", format!("{count} aboard"), "crew_count"),
                    ],
                    summary: None,
                },
                members,
                place: None,
                linked: None,
                link_problem: None,
            }),
            shared: None,
            availability,
            derived,
            member_capabilities: None,
        })
    }
}

/// Clean-room ROM with one vessel (Kestrel), Captain Vance, and two crew members aboard.
pub fn crew_rom() -> Vec<u8> {
    let mut rom = build_homebrew_rom();
    if rom.len() < slot_offset(MAX_CREW) {
        rom.resize(slot_offset(MAX_CREW), 0);
    }
    rom[0xAC..0xB0].copy_from_slice(GAME_CODE.as_bytes());
    rom[0xBD] = compute_header_checksum(&rom);
    rom[VESSEL_AT..slot_offset(MAX_CREW)].fill(0);
    rom[VESSEL_AT] = 0; // Captain Vance
    rom[VESSEL_AT + 1] = 2; // 2 active members (growable to 4)

    // Slot 0: Helmsman, Brass Compass, raw proficiency 100 (display 12), Helm+Rigging (+ reserved upper bits 0xA0), Grapple+Patch Hull.
    let s0 = slot_offset(0);
    rom[s0] = 0;
    rom[s0 + 1] = 1;
    rom[s0 + 2..s0 + 4].copy_from_slice(&100u16.to_le_bytes());
    rom[s0 + 4] = 0b1010_0011;
    rom[s0 + 5..s0 + 7].copy_from_slice(&1u16.to_le_bytes());
    rom[s0 + 7..s0 + 9].copy_from_slice(&2u16.to_le_bytes());

    // Slot 1: Navigator, Storm Lantern, raw proficiency 165 (display 20), Signal, Flare Shot+Storm Watch.
    let s1 = slot_offset(1);
    rom[s1] = 1;
    rom[s1 + 1] = 2;
    rom[s1 + 2..s1 + 4].copy_from_slice(&165u16.to_le_bytes());
    rom[s1 + 4] = 0b0100;
    rom[s1 + 5..s1 + 7].copy_from_slice(&3u16.to_le_bytes());
    rom[s1 + 7..s1 + 9].copy_from_slice(&5u16.to_le_bytes());

    rom
}
