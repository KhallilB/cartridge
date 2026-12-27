//! A game with one map, whose sellers keep their place as a single square number:
//! moving across and moving down write the same byte. Only a seller with goods has a price.

use std::collections::BTreeMap;

use cartridge_lib::homebrew_fixture::{build_homebrew_rom, compute_header_checksum};
use cartridge_lib::sdk::{
    AdapterError, BytePatch, CapabilityDescriptor, CapabilityKind, EntityId, EntityRecord,
    EntitySchema, EntitySummary, FieldConstraints, FieldDescriptor, FieldDisplay, FieldLimit,
    FieldType, FieldValue, GameAdapter, MapLook, MapMark, MarkKind, ProfileMatch, RecordRef,
    RecordView, RomHeader, StagedEdit, UNKNOWN_GAME,
};

const GAME_CODE: &str = "MRKT";
const SQUARE: &str = "square";
const SELLERS_AT: usize = 0xC0;
/// A byte for each seller, 0 when they have nothing to sell.
pub const PRICES_AT: usize = SELLERS_AT + SELLERS.len();
const SELLERS: [&str; 2] = ["Orla", "Fenwick"];
const GROUND: [&str; 3] = ["......", ".##...", "......"];
const WIDTH: u8 = 6;
const HEIGHT: u8 = 3;
const MAX_PRICE: u8 = 99;
/// For the sellers in the top row.
const MAX_TOP_ROW_PRICE: u8 = 9;
/// The game has no sign for this price, so the seller can't be shown.
const NO_SIGN: u8 = 255;
const TOP_ROW: &str = "Top-row sellers ask 9 or less";

pub struct MarketAdapter([EntitySchema; 1]);

impl MarketAdapter {
    pub fn new() -> Self {
        let number = |name: &str, label: &str, min: u8, max: u8| FieldDescriptor {
            name: name.into(),
            label: label.into(),
            field_type: FieldType::U8,
            constraints: FieldConstraints {
                min: Some(min.into()),
                max: Some(max.into()),
                readonly: false,
            },
            display: FieldDisplay::default(),
        };
        Self([EntitySchema {
            id: "sellers".into(),
            label: "Sellers".into(),
            fields: vec![
                number("column", "Column", 0, WIDTH - 1),
                number("row", "Row", 0, HEIGHT - 1),
                number("price", "Price", 1, MAX_PRICE),
            ],
            operations: Vec::new(),
            creation_template: None,
            members: None,
        }])
    }
}

fn offset(schema_id: &str, id: &EntityId) -> Result<usize, AdapterError> {
    let nth = id.as_str().parse().ok().filter(|n| *n < SELLERS.len());
    nth.map(|n: usize| SELLERS_AT + n)
        .ok_or_else(|| AdapterError::UnknownEntity {
            schema_id: schema_id.into(),
            id: id.clone(),
        })
}

impl GameAdapter for MarketAdapter {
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
            profile_id: "market".into(),
            title: "Market".into(),
            capabilities: vec![
                available(CapabilityKind::EntityRead),
                available(CapabilityKind::EntityEdit),
                available(CapabilityKind::MapView),
            ],
        }
    }

    fn schemas(&self) -> &[EntitySchema] {
        &self.0
    }

    fn list_entities(&self, _: &[u8], _: &str) -> Result<Vec<EntitySummary>, AdapterError> {
        let sellers = SELLERS.iter().enumerate().map(|(n, name)| EntitySummary {
            id: EntityId(n.to_string()),
            label: (*name).into(),
        });
        Ok(sellers.collect())
    }

    fn read_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError> {
        let at = offset(schema_id, id)?;
        let (square, price) = (rom[at], rom[at + SELLERS.len()]);
        let mut fields = BTreeMap::from([
            ("column".into(), FieldValue::U8(square % WIDTH)),
            ("row".into(), FieldValue::U8(square / WIDTH)),
        ]);
        if price > 0 {
            fields.insert("price".into(), FieldValue::U8(price));
        }
        Ok(EntityRecord {
            schema_id: schema_id.into(),
            id: id.clone(),
            fields,
        })
    }

    fn view_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<RecordView, AdapterError> {
        let record = self.read_entity(rom, schema_id, id)?;
        if record.fields.get("price") == Some(&FieldValue::U8(NO_SIGN)) {
            return Err(AdapterError::CodecError("no sign has this price".into()));
        }
        let limit = FieldLimit {
            min: Some(1),
            max: Some(MAX_TOP_ROW_PRICE.into()),
            reason: Some(TOP_ROW.into()),
        };
        let in_top_row = record.fields["row"] == FieldValue::U8(0);
        let limits = in_top_row.then(|| ("price".into(), limit));
        Ok(RecordView {
            record,
            names: BTreeMap::new(),
            limits: limits.into_iter().collect(),
            outcome: None,
            shared: None,
            availability: BTreeMap::new(),
            derived: Vec::new(),
            member_capabilities: None,
        })
    }

    fn stage_edit(&self, rom: &[u8], edit: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        let offset = offset(&edit.schema_id, &edit.id)?;
        let (mut column, mut row) = (rom[offset] % WIDTH, rom[offset] / WIDTH);
        let max_price = if row == 0 {
            MAX_TOP_ROW_PRICE
        } else {
            MAX_PRICE
        };
        let mut price = None;
        for (field, value) in &edit.changes {
            match (field.as_str(), value) {
                ("column", FieldValue::U8(to)) if *to < WIDTH => column = *to,
                ("row", FieldValue::U8(to)) if *to < HEIGHT => row = *to,
                ("price", FieldValue::U8(to)) if (1..=max_price).contains(to) => price = Some(*to),
                _ => {
                    return Err(AdapterError::ConstraintViolation {
                        field: field.clone(),
                        message: "this seller can't have it".into(),
                    })
                }
            }
        }
        let square = BytePatch {
            offset,
            bytes: vec![row * WIDTH + column],
        };
        let price = price.map(|price| BytePatch {
            offset: offset + SELLERS.len(),
            bytes: vec![price],
        });
        Ok([square].into_iter().chain(price).collect())
    }

    fn map_look(&self, rom: &[u8], map: &EntityId) -> Result<MapLook, AdapterError> {
        if map.as_str() != SQUARE {
            return Err(AdapterError::UnknownEntity {
                schema_id: "places".into(),
                id: map.clone(),
            });
        }
        let refer = |schema_id: &str, id: &str| RecordRef {
            schema_id: schema_id.into(),
            id: id.into(),
        };
        let mark = |(nth, name): (usize, &&str)| {
            let square = rom[SELLERS_AT + nth];
            MapMark {
                kind: MarkKind::Person,
                name: (*name).into(),
                x: (square % WIDTH).into(),
                y: (square / WIDTH).into(),
                record: Some(refer("sellers", &nth.to_string())),
                linked: None,
                picture: None,
                reach: None,
                leads_to: None,
                note: None,
            }
        };
        Ok(MapLook {
            map: refer("places", SQUARE),
            name: "Market square".into(),
            width: WIDTH.into(),
            height: HEIGHT.into(),
            rows: GROUND.map(String::from).to_vec(),
            marks: SELLERS.iter().enumerate().map(mark).collect(),
        })
    }
}

/// A test game file with Orla at 1 across and 0 down, and Fenwick at 4 and 2. Neither has goods.
pub fn market_rom() -> Vec<u8> {
    let mut rom = build_homebrew_rom();
    rom[0xAC..0xB0].copy_from_slice(GAME_CODE.as_bytes());
    rom[0xBD] = compute_header_checksum(&rom);
    rom[SELLERS_AT..SELLERS_AT + 4].copy_from_slice(&[1, 16, 0, 0]);
    rom
}
