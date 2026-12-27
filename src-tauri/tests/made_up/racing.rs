//! Clean-room racing game (no RPG level, team, or stats screen): driver + car entry,
//! ordered parts list with details, negative i8/i16/i32 handling numbers, 16-bit bitfield bool,
//! and worked-out lap balance.

use std::collections::BTreeMap;
use std::ops::Range;

use cartridge_lib::homebrew_fixture::{build_homebrew_rom, compute_header_checksum};
use cartridge_lib::sdk::{
    AdapterError, BytePatch, CapabilityDescriptor, CapabilityKind, DerivedValue, EntityId,
    EntityRecord, EntitySchema, EntitySummary, FieldAvailability, FieldConstraints,
    FieldDescriptor, FieldDisplay, FieldLocation, FieldType, FieldValue, GameAdapter,
    ListFieldSpec, NameEntry, Outcome, OutcomePart, OutcomePiece, ProfileMatch, RecordView,
    RomHeader, StagedEdit, ValueOrigin, UNKNOWN_GAME,
};

const GAME_CODE: &str = "RACE";
const DRIVER_AT: usize = 0xC0;
const DRIVER_LEN: usize = 16;
const CAR_AT: usize = 0xD0;
const PARTS_AT: usize = 0xD2;
const PARTS_LEN: usize = 8;
const CAMBER_AT: usize = 0xDA;
const AERO_AT: usize = 0xDC;
const SUSPENSION_AT: usize = 0xE0;
pub const FLAGS_AT: usize = 0xE4;

pub const PIT_LIMITER_BIT: u16 = 1 << 10;
pub const WET_MAP_BIT: u16 = 1 << 2;
pub const INITIAL_FLAGS: u16 = 0x0101;
pub const TRACK_GRIP_REASON: &str = "Set by each circuit's weather table, not on the car entry.";

const CARS: [(&str, &str, i32); 4] = [
    ("Falcon GT", "Rear-drive · Base +4", 4),
    ("Vortex R", "Mid-engine · Base -6", -6),
    ("Kestrel EV", "All-wheel · Base +10", 10),
    ("Monza S", "Front-drive · Base +8", 8),
];

const PARTS: [(u16, &str, &str, i32); 6] = [
    (1, "Soft Slicks", "Grip +12 · Weight +2", 10),
    (2, "Carbon Wing", "Grip +15 · Weight +4", 11),
    (3, "Light Flywheel", "Grip +4 · Weight -6", 10),
    (4, "Ceramic Brakes", "Grip +9 · Weight -3", 12),
    (5, "Roll Cage", "Grip +3 · Weight +8", -5),
    (6, "Titanium Exhaust", "Grip +5 · Weight -5", 10),
];

pub struct RacingAdapter([EntitySchema; 1]);

impl RacingAdapter {
    pub fn new() -> Self {
        let grouped = |group: &str, names: Option<&str>| FieldDisplay {
            group: Some(group.into()),
            names: names.map(Into::into),
            ..FieldDisplay::default()
        };
        let fields = vec![
            FieldDescriptor {
                name: "driver".into(),
                label: "Driver".into(),
                field_type: FieldType::Text {
                    max_len: DRIVER_LEN,
                },
                constraints: FieldConstraints::default(),
                display: grouped("Entry", None),
            },
            FieldDescriptor {
                name: "car".into(),
                label: "Car".into(),
                field_type: FieldType::U8,
                constraints: FieldConstraints {
                    min: Some(0),
                    max: Some((CARS.len() - 1) as i64),
                    readonly: false,
                },
                display: grouped("Entry", Some("cars")),
            },
            FieldDescriptor {
                name: "parts".into(),
                label: "Installed parts".into(),
                field_type: FieldType::List(ListFieldSpec {
                    item_type: Box::new(FieldType::U16),
                    item_constraints: FieldConstraints {
                        min: Some(1),
                        max: Some(PARTS.len() as i64),
                        readonly: false,
                    },
                    min_len: 1,
                    max_len: 4,
                    empty_value: Some(Box::new(FieldValue::U16(0))),
                    gapless: true,
                    unique: true,
                }),
                constraints: FieldConstraints::default(),
                display: grouped("Setup", Some("parts")),
            },
            FieldDescriptor {
                name: "camber".into(),
                label: "Camber".into(),
                field_type: FieldType::I8,
                constraints: FieldConstraints {
                    min: Some(-15),
                    max: Some(15),
                    readonly: false,
                },
                display: grouped("Handling", None),
            },
            FieldDescriptor {
                name: "aero_bias".into(),
                label: "Aero bias".into(),
                field_type: FieldType::I16,
                constraints: FieldConstraints {
                    min: Some(-400),
                    max: Some(400),
                    readonly: false,
                },
                display: grouped("Handling", None),
            },
            FieldDescriptor {
                name: "suspension_offset".into(),
                label: "Suspension offset".into(),
                field_type: FieldType::I32,
                constraints: FieldConstraints {
                    min: Some(-100_000),
                    max: Some(100_000),
                    readonly: false,
                },
                display: grouped("Handling", None),
            },
            FieldDescriptor {
                name: "pit_limiter".into(),
                label: "Pit limiter".into(),
                field_type: FieldType::Bool,
                constraints: FieldConstraints::default(),
                display: grouped("Electronics", None),
            },
            FieldDescriptor {
                name: "wet_map".into(),
                label: "Wet throttle map".into(),
                field_type: FieldType::Bool,
                constraints: FieldConstraints::default(),
                display: grouped("Electronics", None),
            },
            FieldDescriptor {
                name: "track_grip".into(),
                label: "Track grip".into(),
                field_type: FieldType::U8,
                constraints: FieldConstraints {
                    min: None,
                    max: None,
                    readonly: true,
                },
                display: grouped("Handling", None),
            },
        ];

        Self([EntitySchema {
            id: "entries".into(),
            label: "Race Entries".into(),
            fields,
            operations: Vec::new(),
            creation_template: None,
            members: None,
        }])
    }
}

fn read_driver(rom: &[u8]) -> String {
    let raw = &rom[DRIVER_AT..DRIVER_AT + DRIVER_LEN];
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[..end]).into_owned()
}

fn read_parts(rom: &[u8]) -> Vec<FieldValue> {
    let mut raw: Vec<u16> = rom[PARTS_AT..PARTS_AT + PARTS_LEN]
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes)
        .collect();
    while raw.last() == Some(&0) {
        raw.pop();
    }
    raw.into_iter().map(FieldValue::U16).collect()
}

fn encode_parts(items: &[FieldValue]) -> Result<[u8; PARTS_LEN], AdapterError> {
    let mut ids = Vec::with_capacity(items.len());
    let mut seen_empty = false;
    for item in items {
        let FieldValue::U16(id) = *item else {
            return Err(AdapterError::TypeMismatch {
                field: "parts".into(),
                expected: "list<u16>",
            });
        };
        if id == 0 {
            seen_empty = true;
            continue;
        }
        if seen_empty {
            return Err(AdapterError::ConstraintViolation {
                field: "parts".into(),
                message: "can't leave an empty slot before another entry".into(),
            });
        }
        if usize::from(id) > PARTS.len() {
            return Err(AdapterError::ConstraintViolation {
                field: "parts".into(),
                message: format!("entries must be 1 to {}", PARTS.len()),
            });
        }
        if ids.contains(&id) {
            return Err(AdapterError::ConstraintViolation {
                field: "parts".into(),
                message: "can't repeat entries".into(),
            });
        }
        ids.push(id);
    }
    if ids.is_empty() {
        return Err(AdapterError::ConstraintViolation {
            field: "parts".into(),
            message: "must have at least 1".into(),
        });
    }
    if items.len() > 4 {
        return Err(AdapterError::ConstraintViolation {
            field: "parts".into(),
            message: "can have at most 4".into(),
        });
    }
    let mut out = [0u8; PARTS_LEN];
    for (idx, id) in ids.into_iter().enumerate() {
        out[idx * 2..idx * 2 + 2].copy_from_slice(&id.to_le_bytes());
    }
    Ok(out)
}

fn entry_title(rom: &[u8]) -> String {
    let driver = read_driver(rom);
    let car_idx = usize::from(*rom.get(CAR_AT).unwrap_or(&0));
    let car = CARS
        .get(car_idx)
        .map_or("Unknown car", |(name, _, _)| *name);
    format!("{driver} — {car}")
}

fn part_info(id: u16) -> Option<(&'static str, i32)> {
    PARTS
        .iter()
        .find(|(code, _, _, _)| *code == id)
        .map(|(_, name, _, delta)| (*name, *delta))
}

fn format_balance(score: i32) -> String {
    let signed = if score >= 0 {
        format!("+{score}")
    } else {
        score.to_string()
    };
    let feel = if score < -10 {
        "Oversteer"
    } else if score > 10 {
        "Understeer"
    } else {
        "Balanced"
    };
    format!("{signed} ({feel})")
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

impl GameAdapter for RacingAdapter {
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
            profile_id: "racing".into(),
            title: "Apex Circuit".into(),
            capabilities: vec![
                available(CapabilityKind::EntityRead),
                available(CapabilityKind::EntityEdit),
            ],
        }
    }

    fn schemas(&self) -> &[EntitySchema] {
        &self.0
    }

    fn list_entities(
        &self,
        rom: &[u8],
        schema_id: &str,
    ) -> Result<Vec<EntitySummary>, AdapterError> {
        if schema_id != "entries" {
            return Err(AdapterError::UnknownSchema(schema_id.into()));
        }
        Ok(vec![EntitySummary {
            id: "0".into(),
            label: entry_title(rom),
        }])
    }

    fn read_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError> {
        if schema_id != "entries" {
            return Err(AdapterError::UnknownSchema(schema_id.into()));
        }
        if id.as_str() != "0" {
            return Err(AdapterError::UnknownEntity {
                schema_id: schema_id.into(),
                id: id.clone(),
            });
        }
        let needed = FLAGS_AT + 2;
        if rom.len() < needed {
            return Err(AdapterError::OutOfBounds {
                offset: DRIVER_AT,
                len: needed - DRIVER_AT,
                rom_len: rom.len(),
            });
        }
        let flags = u16::from_le_bytes([rom[FLAGS_AT], rom[FLAGS_AT + 1]]);
        let mut fields = BTreeMap::new();
        fields.insert("driver".into(), FieldValue::Text(read_driver(rom)));
        fields.insert("car".into(), FieldValue::U8(rom[CAR_AT]));
        fields.insert("parts".into(), FieldValue::List(read_parts(rom)));
        fields.insert(
            "camber".into(),
            FieldValue::I8(rom[CAMBER_AT].cast_signed()),
        );
        fields.insert(
            "aero_bias".into(),
            FieldValue::I16(i16::from_le_bytes([rom[AERO_AT], rom[AERO_AT + 1]])),
        );
        fields.insert(
            "suspension_offset".into(),
            FieldValue::I32(i32::from_le_bytes([
                rom[SUSPENSION_AT],
                rom[SUSPENSION_AT + 1],
                rom[SUSPENSION_AT + 2],
                rom[SUSPENSION_AT + 3],
            ])),
        );
        fields.insert(
            "pit_limiter".into(),
            FieldValue::Bool(flags & PIT_LIMITER_BIT != 0),
        );
        fields.insert("wet_map".into(), FieldValue::Bool(flags & WET_MAP_BIT != 0));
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
        let label = entry_title(rom);
        let spans: [(&str, Range<usize>); 8] = [
            ("driver", DRIVER_AT..DRIVER_AT + DRIVER_LEN),
            ("car", CAR_AT..CAR_AT + 1),
            ("parts", PARTS_AT..PARTS_AT + PARTS_LEN),
            ("camber", CAMBER_AT..CAMBER_AT + 1),
            ("aero_bias", AERO_AT..AERO_AT + 2),
            ("suspension_offset", SUSPENSION_AT..SUSPENSION_AT + 4),
            ("pit_limiter", FLAGS_AT..FLAGS_AT + 2),
            ("wet_map", FLAGS_AT..FLAGS_AT + 2),
        ];
        let overlaps = |bytes: &Range<usize>| {
            ranges
                .iter()
                .any(|r| r.start < bytes.end && bytes.start < r.end)
        };
        Ok(spans
            .into_iter()
            .filter(|(_, bytes)| overlaps(bytes))
            .map(|(field, bytes)| FieldLocation {
                schema_id: "entries".into(),
                id: "0".into(),
                entity_label: label.clone(),
                field: field.into(),
                bytes,
                stored: true,
            })
            .collect())
    }

    fn stage_edit(&self, rom: &[u8], edit: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        if edit.schema_id != "entries" {
            return Err(AdapterError::UnknownSchema(edit.schema_id.clone()));
        }
        if edit.id.as_str() != "0" {
            return Err(AdapterError::UnknownEntity {
                schema_id: edit.schema_id.clone(),
                id: edit.id.clone(),
            });
        }
        let mut by_offset: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
        let mut flags_word = u16::from_le_bytes([rom[FLAGS_AT], rom[FLAGS_AT + 1]]);
        let mut flags_touched = false;

        for (field, value) in &edit.changes {
            match field.as_str() {
                "driver" => {
                    let FieldValue::Text(name) = value else {
                        return Err(AdapterError::TypeMismatch {
                            field: field.clone(),
                            expected: "text",
                        });
                    };
                    if !name.is_ascii() || name.len() > DRIVER_LEN {
                        return Err(AdapterError::ConstraintViolation {
                            field: field.clone(),
                            message: format!("must be at most {DRIVER_LEN} ASCII characters"),
                        });
                    }
                    let mut buf = [0u8; DRIVER_LEN];
                    buf[..name.len()].copy_from_slice(name.as_bytes());
                    by_offset.insert(DRIVER_AT, buf.to_vec());
                }
                "car" => {
                    let FieldValue::U8(car) = value else {
                        return Err(AdapterError::TypeMismatch {
                            field: field.clone(),
                            expected: "u8",
                        });
                    };
                    if usize::from(*car) >= CARS.len() {
                        return Err(AdapterError::ConstraintViolation {
                            field: field.clone(),
                            message: format!("must be 0 to {}", CARS.len() - 1),
                        });
                    }
                    by_offset.insert(CAR_AT, vec![*car]);
                }
                "parts" => {
                    let FieldValue::List(items) = value else {
                        return Err(AdapterError::TypeMismatch {
                            field: field.clone(),
                            expected: "list<u16>",
                        });
                    };
                    by_offset.insert(PARTS_AT, encode_parts(items)?.to_vec());
                }
                "camber" => {
                    let FieldValue::I8(v) = value else {
                        return Err(AdapterError::TypeMismatch {
                            field: field.clone(),
                            expected: "i8",
                        });
                    };
                    if !(-15..=15).contains(v) {
                        return Err(AdapterError::ConstraintViolation {
                            field: field.clone(),
                            message: "must be -15 to 15".into(),
                        });
                    }
                    by_offset.insert(CAMBER_AT, v.to_le_bytes().to_vec());
                }
                "aero_bias" => {
                    let FieldValue::I16(v) = value else {
                        return Err(AdapterError::TypeMismatch {
                            field: field.clone(),
                            expected: "i16",
                        });
                    };
                    if !(-400..=400).contains(v) {
                        return Err(AdapterError::ConstraintViolation {
                            field: field.clone(),
                            message: "must be -400 to 400".into(),
                        });
                    }
                    by_offset.insert(AERO_AT, v.to_le_bytes().to_vec());
                }
                "suspension_offset" => {
                    let FieldValue::I32(v) = value else {
                        return Err(AdapterError::TypeMismatch {
                            field: field.clone(),
                            expected: "i32",
                        });
                    };
                    if !(-100_000..=100_000).contains(v) {
                        return Err(AdapterError::ConstraintViolation {
                            field: field.clone(),
                            message: "must be -100000 to 100000".into(),
                        });
                    }
                    by_offset.insert(SUSPENSION_AT, v.to_le_bytes().to_vec());
                }
                "pit_limiter" => {
                    let FieldValue::Bool(on) = value else {
                        return Err(AdapterError::TypeMismatch {
                            field: field.clone(),
                            expected: "bool",
                        });
                    };
                    if *on {
                        flags_word |= PIT_LIMITER_BIT;
                    } else {
                        flags_word &= !PIT_LIMITER_BIT;
                    }
                    flags_touched = true;
                }
                "wet_map" => {
                    let FieldValue::Bool(on) = value else {
                        return Err(AdapterError::TypeMismatch {
                            field: field.clone(),
                            expected: "bool",
                        });
                    };
                    if *on {
                        flags_word |= WET_MAP_BIT;
                    } else {
                        flags_word &= !WET_MAP_BIT;
                    }
                    flags_touched = true;
                }
                "track_grip" => {
                    return Err(AdapterError::ConstraintViolation {
                        field: field.clone(),
                        message: TRACK_GRIP_REASON.into(),
                    });
                }
                _ => {
                    return Err(AdapterError::UnknownField {
                        schema_id: edit.schema_id.clone(),
                        field: field.clone(),
                    });
                }
            }
        }

        // Shared 16-bit flags word merges both 1-bit flags into one patch preserving all other bits.
        if flags_touched {
            by_offset.insert(FLAGS_AT, flags_word.to_le_bytes().to_vec());
        }

        Ok(by_offset
            .into_iter()
            .map(|(offset, bytes)| BytePatch { offset, bytes })
            .collect())
    }

    fn name_list(&self, _: &[u8], list: &str) -> Result<Vec<NameEntry>, AdapterError> {
        match list {
            "cars" => Ok(CARS
                .iter()
                .enumerate()
                .map(|(value, (name, detail, _))| NameEntry {
                    value: value as u32,
                    name: (*name).into(),
                    detail: Some((*detail).into()),
                })
                .collect()),
            "parts" => Ok(PARTS
                .iter()
                .map(|(value, name, detail, _)| NameEntry {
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
        let car_idx = match record.fields.get("car") {
            Some(FieldValue::U8(n)) => usize::from(*n),
            _ => 0,
        };
        let (car_name, _, car_base) = CARS.get(car_idx).copied().unwrap_or(("Unknown", "", 0));
        let camber = match record.fields.get("camber") {
            Some(FieldValue::I8(v)) => i32::from(*v),
            _ => 0,
        };
        let aero_bias = match record.fields.get("aero_bias") {
            Some(FieldValue::I16(v)) => i32::from(*v),
            _ => 0,
        };
        let suspension = match record.fields.get("suspension_offset") {
            Some(FieldValue::I32(v)) => *v,
            _ => 0,
        };
        let pit_limiter = matches!(
            record.fields.get("pit_limiter"),
            Some(FieldValue::Bool(true))
        );
        let part_ids: Vec<u16> = match record.fields.get("parts") {
            Some(FieldValue::List(items)) => items
                .iter()
                .filter_map(|v| match v {
                    FieldValue::U16(id) if *id > 0 => Some(*id),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        let mut part_names = Vec::new();
        let mut parts_delta = 0i32;
        for pid in &part_ids {
            if let Some((name, delta)) = part_info(*pid) {
                part_names.push(name);
                parts_delta += delta;
            }
        }

        let score = car_base
            + parts_delta
            + camber
            + aero_bias / 10
            + suspension / 1000
            + if pit_limiter { -15 } else { 0 };

        let mut names = BTreeMap::new();
        names.insert("car".into(), car_name.into());
        if !part_names.is_empty() {
            names.insert("parts".into(), part_names.join(", "));
        }

        let availability = BTreeMap::from([(
            "track_grip".into(),
            FieldAvailability::NotStored {
                reason: TRACK_GRIP_REASON.into(),
            },
        )]);

        let derived = vec![DerivedValue {
            id: "lap_balance".into(),
            label: "Lap balance".into(),
            value: format_balance(score),
            items: Vec::new(),
            member: None,
            group: Some("Handling".into()),
            reason: "Worked out from car, installed parts, handling numbers, and pit limiter."
                .into(),
            decided_by: vec![
                ValueOrigin::Field {
                    field: "car".into(),
                    label: "Car".into(),
                },
                ValueOrigin::Field {
                    field: "parts".into(),
                    label: "Installed parts".into(),
                },
                ValueOrigin::Field {
                    field: "camber".into(),
                    label: "Camber".into(),
                },
                ValueOrigin::Field {
                    field: "aero_bias".into(),
                    label: "Aero bias".into(),
                },
                ValueOrigin::Field {
                    field: "suspension_offset".into(),
                    label: "Suspension offset".into(),
                },
                ValueOrigin::Field {
                    field: "pit_limiter".into(),
                    label: "Pit limiter".into(),
                },
            ],
        }];

        Ok(RecordView {
            record,
            names,
            limits: BTreeMap::new(),
            outcome: Some(Outcome {
                main: OutcomePiece {
                    picture: None,
                    title: part(entry_title(rom), None),
                    details: vec![
                        labelled("Car", car_name, "car"),
                        labelled("Parts", format!("{} fitted", part_ids.len()), "parts"),
                        labelled(
                            "Pit limiter",
                            if pit_limiter { "On" } else { "Off" },
                            "pit_limiter",
                        ),
                    ],
                    summary: None,
                },
                members: Vec::new(),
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

/// Clean-room ROM with one race entry: Sora Lind in a Falcon GT with negative handling numbers.
pub fn racing_rom() -> Vec<u8> {
    let mut rom = build_homebrew_rom();
    if rom.len() < FLAGS_AT + 2 {
        rom.resize(FLAGS_AT + 2, 0);
    }
    rom[0xAC..0xB0].copy_from_slice(GAME_CODE.as_bytes());
    rom[0xBD] = compute_header_checksum(&rom);
    rom[DRIVER_AT..FLAGS_AT + 2].fill(0);

    let driver = b"Sora Lind";
    rom[DRIVER_AT..DRIVER_AT + driver.len()].copy_from_slice(driver);
    rom[CAR_AT] = 0; // Falcon GT
    rom[PARTS_AT..PARTS_AT + 2].copy_from_slice(&1u16.to_le_bytes()); // Soft Slicks
    rom[PARTS_AT + 2..PARTS_AT + 4].copy_from_slice(&5u16.to_le_bytes()); // Roll Cage
    rom[CAMBER_AT] = (-4i8).cast_unsigned();
    rom[AERO_AT..AERO_AT + 2].copy_from_slice(&(-120i16).to_le_bytes());
    rom[SUSPENSION_AT..SUSPENSION_AT + 4].copy_from_slice(&(-42_000i32).to_le_bytes());
    rom[FLAGS_AT..FLAGS_AT + 2].copy_from_slice(&INITIAL_FLAGS.to_le_bytes());

    rom
}
