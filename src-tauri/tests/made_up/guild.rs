//! A game whose people have stats instead of a team: eight of them, some below zero, and a trade
//! that changes several at once. Two trades share a name, and nothing has a picture.

use std::collections::BTreeMap;
use std::ops::Range;

use cartridge_lib::homebrew_fixture::{build_homebrew_rom, compute_header_checksum};
use cartridge_lib::sdk::{
    AdapterError, BytePatch, CapabilityDescriptor, CapabilityKind, EntityId, EntityRecord,
    EntitySchema, EntitySummary, FieldConstraints, FieldDescriptor, FieldDisplay, FieldLimit,
    FieldLocation, FieldType, FieldValue, GameAdapter, NameEntry, Outcome, OutcomePart,
    OutcomePiece, ProfileMatch, RecordView, RomHeader, StagedEdit, UNKNOWN_GAME,
};

const GAME_CODE: &str = "GILD";
const PERSON: &str = "Tamsin Vole";
/// The trade, then a byte for each stat's bonus.
const PERSON_AT: usize = 0xC0;
pub const COINS_AT: usize = 0xCA;
const STATS: [(&str, &str); 8] = [
    ("vigour", "Vigour"),
    ("grip", "Grip"),
    ("wit", "Wit"),
    ("pace", "Pace"),
    ("nerve", "Nerve"),
    ("shell", "Shell"),
    ("calm", "Calm"),
    ("heft", "Heft"),
];
/// What each trade gives, before a person's own bonus.
const TRADES: [(&str, [i8; 8]); 4] = [
    ("Courier", [31, 14, 22, 40, 17, 11, 26, 8]),
    ("Mason", [44, 37, 13, -6, 28, 35, 19, 48]),
    ("Courier", [33, 12, 25, 43, 15, 10, 29, 7]),
    ("Diver", [38, 24, 18, 27, 41, 16, 34, 21]),
];

pub struct GuildAdapter([EntitySchema; 1]);

impl GuildAdapter {
    pub fn new() -> Self {
        let field = |name: &str, label: &str, field_type, (min, max), display| FieldDescriptor {
            name: name.into(),
            label: label.into(),
            field_type,
            constraints: FieldConstraints {
                min: Some(min),
                max: Some(max),
                readonly: false,
            },
            display,
        };
        let trades = FieldDisplay {
            names: Some("trades".into()),
            ..FieldDisplay::default()
        };
        let mut fields = vec![field("trade", "Trade", FieldType::U8, (0, 3), trades)];
        fields.extend((0..).zip(STATS).map(|(member, (name, label))| {
            let display = FieldDisplay {
                short_label: Some("Bonus".into()),
                group: Some("Stats".into()),
                member: Some(member),
                ..FieldDisplay::default()
            };
            let label = format!("{label} bonus");
            field(name, &label, FieldType::I8, (-20, 20), display)
        }));
        let display = FieldDisplay::default();
        fields.push(field(
            "coins",
            "Coins",
            FieldType::I16,
            (-500, 500),
            display,
        ));
        Self([EntitySchema {
            id: "people".into(),
            label: "People".into(),
            fields,
            operations: Vec::new(),
            creation_template: None,
            members: None,
        }])
    }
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

fn number(record: &EntityRecord, field: &str) -> i16 {
    match record.fields.get(field) {
        Some(FieldValue::U8(n)) => (*n).into(),
        Some(FieldValue::I8(n)) => (*n).into(),
        Some(FieldValue::I16(n)) => *n,
        _ => 0,
    }
}

impl GameAdapter for GuildAdapter {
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
            profile_id: "guild".into(),
            title: "Guild".into(),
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
            label: PERSON.into(),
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
        let stored = rom.get(PERSON_AT..COINS_AT + 2);
        let stored = stored.ok_or(AdapterError::OutOfBounds {
            offset: PERSON_AT,
            len: COINS_AT + 2 - PERSON_AT,
            rom_len: rom.len(),
        })?;
        let bonuses = STATS.iter().zip(&stored[1..]);
        let mut fields: BTreeMap<_, _> = bonuses
            .map(|((name, _), byte)| ((*name).into(), FieldValue::I8(byte.cast_signed())))
            .collect();
        fields.insert("trade".into(), FieldValue::U8(stored[0]));
        let coins = i16::from_le_bytes([stored[10], stored[11]]);
        fields.insert("coins".into(), FieldValue::I16(coins));
        Ok(EntityRecord {
            schema_id: schema_id.into(),
            id: id.clone(),
            fields,
        })
    }

    fn locate_fields(
        &self,
        _: &[u8],
        ranges: &[Range<usize>],
    ) -> Result<Vec<FieldLocation>, AdapterError> {
        let stats = (PERSON_AT + 1..).zip(STATS);
        let stats = stats.map(|(at, (name, _))| (name, at..at + 1));
        let stored = [
            ("trade", PERSON_AT..PERSON_AT + 1),
            ("coins", COINS_AT..COINS_AT + 2),
        ];
        let changed = stored.into_iter().chain(stats).filter(|(_, bytes)| {
            let overlaps = |r: &Range<usize>| r.start < bytes.end && bytes.start < r.end;
            ranges.iter().any(overlaps)
        });
        let locations = changed.map(|(field, bytes)| FieldLocation {
            schema_id: "people".into(),
            id: "0".into(),
            entity_label: PERSON.into(),
            field: field.into(),
            bytes,
            stored: true,
        });
        Ok(locations.collect())
    }

    /// Leaves the declared limits to Cartridge, which checks them first.
    fn stage_edit(&self, _: &[u8], edit: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        let patch = |(field, value): (&String, &FieldValue)| {
            let stat = STATS.iter().position(|(name, _)| name == field);
            let (offset, bytes) = match (field.as_str(), stat, value) {
                ("trade", _, FieldValue::U8(trade)) => (PERSON_AT, vec![*trade]),
                ("coins", _, FieldValue::I16(coins)) => (COINS_AT, coins.to_le_bytes().to_vec()),
                (_, Some(nth), FieldValue::I8(bonus)) => {
                    (PERSON_AT + 1 + nth, bonus.to_le_bytes().to_vec())
                }
                _ => {
                    return Err(AdapterError::UnknownField {
                        schema_id: edit.schema_id.clone(),
                        field: field.clone(),
                    })
                }
            };
            Ok(BytePatch { offset, bytes })
        };
        edit.changes.iter().map(patch).collect()
    }

    fn name_list(&self, _: &[u8], _: &str) -> Result<Vec<NameEntry>, AdapterError> {
        let trades = (0..).zip(TRADES).map(|(value, (name, _))| NameEntry {
            value,
            name: name.into(),
            detail: None,
        });
        Ok(trades.collect())
    }

    fn view_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<RecordView, AdapterError> {
        let record = self.read_entity(rom, schema_id, id)?;
        let trade = usize::try_from(number(&record, "trade")).ok();
        let trade = trade.and_then(|trade| TRADES.get(trade));
        let given = trade.map_or([0; 8], |(_, given)| *given);
        let stats = STATS.iter().zip(given).map(|((name, label), given)| {
            let total = i16::from(given) + number(&record, name);
            OutcomePiece {
                picture: None,
                title: part(*label, None),
                details: vec![part(total.to_string(), Some(name))],
                summary: None,
            }
        });
        let trade = trade.map(|(name, _)| *name);
        let light = FieldLimit {
            min: Some(-20),
            max: Some(4),
            reason: Some("Couriers travel light".into()),
        };
        let is_courier = trade == Some("Courier");
        let limits = is_courier.then(|| ("heft".into(), light)).into_iter();
        let limits = limits.collect();
        let coins = number(&record, "coins").to_string();
        Ok(RecordView {
            names: trade
                .map(|name| ("trade".into(), name.into()))
                .into_iter()
                .collect(),
            limits,
            outcome: Some(Outcome {
                main: OutcomePiece {
                    picture: None,
                    title: part(PERSON, None),
                    details: vec![
                        labelled("Trade", trade.unwrap_or("No trade").to_owned(), "trade"),
                        labelled("Coins", coins, "coins"),
                    ],
                    summary: None,
                },
                members: stats.collect(),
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
}

/// A test game file with one person: a Courier with a Pace bonus of -5, who owes 85 coins.
pub fn guild_rom() -> Vec<u8> {
    let mut rom = build_homebrew_rom();
    rom[0xAC..0xB0].copy_from_slice(GAME_CODE.as_bytes());
    rom[0xBD] = compute_header_checksum(&rom);
    let person = [0u8, 4, 0, 0xFE, 0xFB, 0, 0, 3, 0];
    rom[PERSON_AT..PERSON_AT + person.len()].copy_from_slice(&person);
    rom[COINS_AT..COINS_AT + 2].copy_from_slice(&(-85i16).to_le_bytes());
    rom
}
