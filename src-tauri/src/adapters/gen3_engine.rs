use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};
use std::ops::Range;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::adapters::gen3::events::{
    list_map_events, read_map_event, validate_map_configs, verify_map_groups, MapEventsConfig,
};
use crate::adapters::gen3::locate::{locate_map_fields, locate_record_fields};
use crate::adapters::gen3::map::{list_maps, map_schema, read_map, MapTableConfig};
use crate::adapters::gen3::map_look::{map_look, People};
use crate::adapters::gen3::map_names::MapNames;
use crate::adapters::gen3::map_people::{
    map_events_schema, person_limits, stage_person, Fighters, MapPeople,
};
use crate::adapters::gen3::names::{list_names, validate_name_lists, NameListConfig};
use crate::adapters::gen3::outcome::{
    notes, outcome, party_limits, records_in_use, validate_outcome, FieldNames, FieldPictures,
    NoteConfig, OutcomeConfig,
};
use crate::adapters::gen3::pictures::{validate_picture_sets, PictureReader, PictureSetConfig};
use crate::sdk::{
    AdapterError, BaseProvenance, BytePatch, CapabilityDescriptor, CapabilityKind, EntityId,
    EntityRecord, EntitySchema, EntitySummary, FieldConstraints, FieldDescriptor, FieldDisplay,
    FieldLocation, FieldType, FieldValue, GameAdapter, MapLook, NameEntry, OutcomeNote, Picture,
    ProfileMatch, RecordView, RomHeader, StagedEdit, UNKNOWN_GAME,
};

pub const GBA_ROM_BASE_ADDR: u32 = 0x0800_0000;
pub const GBA_ROM_MAX_SIZE: u32 = 0x0200_0000;
pub const EMERALD_EN_1_0_TOML: &str = include_str!("../../profiles/pokemon-emerald-en-1.0.toml");

pub(crate) const GBA_HEADER_LEN: usize = 0xC0;
const PUNCT: &[(char, u8)] = &[
    (' ', 0x00),
    ('!', 0xAB),
    ('?', 0xAC),
    ('.', 0xAD),
    ('-', 0xAE),
    ('&', 0x2D),
    ('’', 0xB4),
];

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gen3Profile {
    pub id: String,
    pub title: String,
    pub game_code: String,
    pub base_sha256: String,
    pub signatures: Signatures,
    pub tables: ProfileTables,
    #[serde(default)]
    pub name_lists: BTreeMap<String, NameListConfig>,
    #[serde(default)]
    pub picture_sets: BTreeMap<String, PictureSetConfig>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProfileTables {
    pub maps: Option<MapTableConfig>,
    pub map_events: Option<MapEventsConfig>,
    #[serde(flatten)]
    pub records: BTreeMap<String, TableDescriptor>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signatures {
    pub rom_size: usize,
    pub checks: Vec<SignatureCheck>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignatureCheck {
    pub name: String,
    pub offset: usize,
    pub expected_hex: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableDescriptor {
    pub label: String,
    pub offset: usize,
    pub record_size: usize,
    pub count: usize,
    pub label_field: Option<String>,
    pub fields: Vec<ProfileField>,
    pub party: Option<PartyLayout>,
    pub outcome: Option<OutcomeConfig>,
    #[serde(default)]
    pub notes: Vec<NoteConfig>,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProfileFieldKind {
    U8,
    U16,
    Gen3Text,
    GbaPtr,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileField {
    pub name: String,
    pub label: String,
    pub kind: ProfileFieldKind,
    pub offset: usize,
    pub length: usize,
    /// First bit and width, for a value stored in part of a `u8`.
    pub bits: Option<(u8, u8)>,
    pub min: Option<i64>,
    pub max: Option<i64>,
    #[serde(default)]
    pub readonly: bool,
    pub short_label: Option<String>,
    pub group: Option<String>,
    /// Name list id.
    pub names: Option<String>,
    /// Picture set id.
    pub picture: Option<String>,
    #[serde(default)]
    pub technical: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartyLayout {
    pub ptr_field: String,
    pub size_field: String,
    pub flags_field: String,
    pub max_party_size: u8,
    pub default_moves_stride: usize,
    pub custom_moves_stride: usize,
    pub custom_moves_flag: u8,
    pub valid_flags_mask: u8,
    pub lvl_offset: usize,
    pub species_offset: usize,
    pub max_species: u16,
    pub group: Option<String>,
    /// Name list id.
    pub species_names: Option<String>,
    /// Picture set id.
    pub species_picture: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileLoadError(pub String);

impl fmt::Display for ProfileLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid Gen 3 profile: {}", self.0)
    }
}

impl std::error::Error for ProfileLoadError {}

struct DecodedCheck {
    offset: usize,
    expected: Vec<u8>,
}

const DAMAGED: &str = "This game file is damaged";
const MOVED: &str = "A change moved something Cartridge needs to read this game's records. Go back to an earlier version to see them again";

/// Layer 2 data-driven Gen 3 adapter backed by a validated declarative TOML profile.
pub struct Gen3Adapter {
    profile: Gen3Profile,
    checks: Vec<DecodedCheck>,
    schemas: Vec<EntitySchema>,
}

impl Gen3Adapter {
    pub fn builtin_emerald() -> Result<Self, ProfileLoadError> {
        Self::from_toml(EMERALD_EN_1_0_TOML)
    }

    pub fn from_toml(toml_str: &str) -> Result<Self, ProfileLoadError> {
        let profile: Gen3Profile =
            toml::from_str(toml_str).map_err(|e| ProfileLoadError(e.to_string()))?;
        Self::from_profile(profile)
    }

    pub fn from_profile(profile: Gen3Profile) -> Result<Self, ProfileLoadError> {
        let checks = validate_profile(&profile)?;
        let schemas = build_schemas(&profile);
        Ok(Self {
            profile,
            checks,
            schemas,
        })
    }

    fn maps_cfg(&self) -> Result<&MapTableConfig, AdapterError> {
        self.profile
            .tables
            .maps
            .as_ref()
            .ok_or_else(|| AdapterError::UnknownSchema("maps".into()))
    }

    fn map_events_ctx(&self) -> Result<(&MapTableConfig, &MapEventsConfig, usize), AdapterError> {
        let ev = self
            .profile
            .tables
            .map_events
            .as_ref()
            .ok_or_else(|| AdapterError::UnknownSchema("map_events".into()))?;
        let n = self
            .profile
            .tables
            .records
            .get(&ev.linked_trainer_schema)
            .map_or(0, |t| t.count);
        Ok((self.maps_cfg()?, ev, n))
    }

    fn map_names(&self, rom: &[u8], maps: &MapTableConfig) -> MapNames {
        let tables = &self.profile.tables;
        let people = tables.map_events.as_ref();
        let trainers = people.and_then(|p| tables.records.get(&p.linked_trainer_schema));
        MapNames::open(rom, maps, &self.profile.name_lists, trainers)
    }

    fn map_people<'a>(&'a self, rom: &'a [u8]) -> Option<MapPeople<'a>> {
        let ctx = self.map_events_ctx().ok()?;
        let names = self.map_names(rom, ctx.0);
        Some(MapPeople::open(rom, &self.profile, ctx, names))
    }

    fn fighters(&self, rom: &[u8], schema_id: &str) -> Option<Fighters> {
        let (maps, cfg, trainers) = self.map_events_ctx().ok()?;
        (cfg.linked_trainer_schema == schema_id).then(|| Fighters::open(rom, maps, cfg, trainers))
    }

    pub fn profile(&self) -> &Gen3Profile {
        &self.profile
    }

    pub fn apply_stage(
        &self,
        rom: &[u8],
        edit: &StagedEdit,
    ) -> Result<Vec<BytePatch>, AdapterError> {
        self.stage_edit(rom, edit)
    }

    pub fn apply_stage_with_base(
        &self,
        rom: &[u8],
        edit: &StagedEdit,
        base: Option<BaseProvenance<'_>>,
    ) -> Result<Vec<BytePatch>, AdapterError> {
        self.stage_edit_with_base(rom, edit, base)
    }

    fn other_version(&self) -> String {
        let title = &self.profile.title;
        format!("Cartridge knows a different version of {title}. Start a project from that version to see its records")
    }

    fn unreadable(&self) -> String {
        let title = &self.profile.title;
        format!("Cartridge can't read the records in this copy of {title}")
    }

    /// Whether this is an edited copy of the version Cartridge knows, so going back would help.
    fn was_edited(&self, rom: &[u8], base: Option<BaseProvenance<'_>>) -> bool {
        base.is_some_and(|base| {
            base.sha256.eq_ignore_ascii_case(&self.profile.base_sha256) && base.rom != rom
        })
    }

    fn verify_rom_bytes(&self, rom: &[u8], base: Option<BaseProvenance<'_>>) -> Result<(), String> {
        #[cfg(test)]
        tests::ROM_VERIFICATIONS.with(|n| n.set(n.get() + 1));
        if rom.len() != self.profile.signatures.rom_size || rom.len() < GBA_HEADER_LEN {
            return Err(self.other_version());
        }
        let header_region = rom.get(0xA0..=0xBC).ok_or_else(|| self.other_version())?;
        let sum = header_region
            .iter()
            .fold(0u8, |acc, &b| acc.wrapping_add(b));
        let expected_chk = 0u8.wrapping_sub(sum.wrapping_add(0x19));
        if rom.get(0xBD).copied() != Some(expected_chk) {
            return Err(DAMAGED.into());
        }
        let code_bytes = self.profile.game_code.as_bytes();
        if rom.get(0xAC..0xB0) != Some(code_bytes) {
            return Err(UNKNOWN_GAME.into());
        }
        let base_rom = match base {
            Some(prov) => {
                if !prov.sha256.eq_ignore_ascii_case(&self.profile.base_sha256)
                    || prov.rom.len() != self.profile.signatures.rom_size
                    || !sha256_hex(prov.rom).eq_ignore_ascii_case(&self.profile.base_sha256)
                {
                    return Err(self.other_version());
                }
                Some(prov.rom)
            }
            None => {
                if !sha256_hex(rom).eq_ignore_ascii_case(&self.profile.base_sha256) {
                    return Err(self.other_version());
                }
                None
            }
        };
        for check in &self.checks {
            let slice = check
                .offset
                .checked_add(check.expected.len())
                .and_then(|end| rom.get(check.offset..end));
            if slice != Some(check.expected.as_slice()) {
                return Err(self.unreadable());
            }
        }
        for (table_id, table) in &self.profile.tables.records {
            verify_table_integrity(rom, base_rom, table_id, table)
                .map_err(|_| self.unreadable())?;
        }
        if let Some(ref maps) = self.profile.tables.maps {
            verify_map_groups(rom, base_rom, maps).map_err(|_| self.unreadable())?;
        }
        Ok(())
    }

    fn verify_rom(
        &self,
        header: &RomHeader,
        rom: &[u8],
        base: Option<BaseProvenance<'_>>,
    ) -> ProfileMatch {
        let found = if !header.header_checksum_valid {
            Err(DAMAGED.into())
        } else if header.game_code != self.profile.game_code {
            Err(UNKNOWN_GAME.into())
        } else {
            self.verify_rom_bytes(rom, base)
        };
        if let Err(reason) = found {
            let edited = self.was_edited(rom, base);
            let reason = if edited { MOVED.into() } else { reason };
            return ProfileMatch::DowngradedToLayer1 { reason };
        }
        let cap = |kind| CapabilityDescriptor {
            kind,
            available: true,
            reason: None,
        };
        let mut capabilities = vec![
            cap(CapabilityKind::EntityRead),
            cap(CapabilityKind::EntityEdit),
        ];
        if self.profile.tables.maps.is_some() {
            capabilities.push(cap(CapabilityKind::MapView));
        }
        ProfileMatch::Matched {
            profile_id: self.profile.id.clone(),
            title: self.profile.title.clone(),
            capabilities,
        }
    }
}

pub fn encode_gen3_text(text: &str, field_len: usize) -> Result<Vec<u8>, AdapterError> {
    let max_chars = field_len.saturating_sub(1);
    let actual = text.chars().count();
    if field_len == 0 || actual > max_chars {
        return Err(AdapterError::ConstraintViolation {
            field: "text".into(),
            message: format!("can have at most {max_chars} characters"),
        });
    }
    let mut out = vec![0x00u8; field_len];
    for (i, ch) in text.chars().enumerate() {
        let encoded = match ch {
            '0'..='9' => 0xA1 + (ch as u8 - b'0'),
            'A'..='Z' => 0xBB + (ch as u8 - b'A'),
            'a'..='z' => 0xD5 + (ch as u8 - b'a'),
            c => PUNCT
                .iter()
                .find_map(|&(pc, b)| (pc == c).then_some(b))
                .ok_or_else(|| AdapterError::ConstraintViolation {
                    field: "text".into(),
                    message: format!("can't use the character '{c}'"),
                })?,
        };
        if let Some(slot) = out.get_mut(i) {
            *slot = encoded;
        }
    }
    if let Some(term) = out.get_mut(actual) {
        *term = 0xFF;
    }
    Ok(out)
}

pub fn decode_gen3_text(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take_while(|&&b| b != 0xFF)
        .filter_map(|&b| match b {
            0xA1..=0xAA => Some((b'0' + (b - 0xA1)) as char),
            0xBB..=0xD4 => Some((b'A' + (b - 0xBB)) as char),
            0xD5..=0xEE => Some((b'a' + (b - 0xD5)) as char),
            _ => PUNCT.iter().find_map(|&(c, pb)| (pb == b).then_some(c)),
        })
        .collect()
}

impl GameAdapter for Gen3Adapter {
    fn match_rom(&self, header: &RomHeader, rom: &[u8]) -> ProfileMatch {
        self.verify_rom(header, rom, None)
    }

    fn match_rom_with_base(
        &self,
        header: &RomHeader,
        rom: &[u8],
        base: Option<BaseProvenance<'_>>,
    ) -> ProfileMatch {
        self.verify_rom(header, rom, base)
    }

    fn schemas(&self) -> &[EntitySchema] {
        &self.schemas
    }

    fn name_list(&self, rom: &[u8], list: &str) -> Result<Vec<NameEntry>, AdapterError> {
        let cfg = self
            .profile
            .name_lists
            .get(list)
            .ok_or_else(|| AdapterError::UnknownNameList(list.to_owned()))?;
        list_names(rom, cfg)
    }

    fn picture(&self, rom: &[u8], set: &str, id: u32) -> Result<Picture, AdapterError> {
        let (set, config) = self
            .profile
            .picture_sets
            .get_key_value(set)
            .ok_or_else(|| AdapterError::UnknownPicture {
                set: set.to_owned(),
                id,
            })?;
        PictureReader::open(rom, set, config)?.draw(id)
    }

    fn view_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<RecordView, AdapterError> {
        self.view_with(rom, &self.field_links(rom, schema_id), schema_id, id)
    }

    fn view_entities<'a>(
        &'a self,
        rom: &'a [u8],
        schema_id: &'a str,
        ids: &'a [EntityId],
    ) -> Box<dyn Iterator<Item = Result<RecordView, AdapterError>> + 'a> {
        let links = self.field_links(rom, schema_id);
        Box::new(
            ids.iter()
                .map(move |id| self.view_with(rom, &links, schema_id, id)),
        )
    }

    fn notes(&self, rom: &[u8], before: &EntityRecord, after: &EntityRecord) -> Vec<OutcomeNote> {
        let mut only = self.notes_for_each(rom, &[(before, after)]);
        only.pop().unwrap_or_default()
    }

    /// Reads each table and everyone on maps at most once: that is nearly all a note costs.
    fn notes_for_each(
        &self,
        rom: &[u8],
        changes: &[(&EntityRecord, &EntityRecord)],
    ) -> Vec<Vec<OutcomeNote>> {
        let mut in_use: BTreeMap<&str, OnceCell<Vec<EntityRecord>>> = BTreeMap::new();
        let mut people = None;
        let for_change = |&(before, after): &(&EntityRecord, &EntityRecord)| {
            let schema_id = &after.schema_id;
            if schema_id == "map_events" {
                let people = people.get_or_insert_with(|| self.map_people(rom));
                return Some(people.as_mut()?.notes((before, after), changes));
            }
            let (schema_id, table) = self.profile.tables.records.get_key_value(schema_id)?;
            let records = &*in_use.entry(schema_id).or_default();
            let read = |id: &EntityId| self.read_entity(rom, schema_id, id).ok();
            let records = || &records.get_or_init(|| records_in_use(table, read))[..];
            let lists = &self.profile.name_lists;
            Some(notes(rom, table, lists, before, after, records))
        };
        let notes = changes.iter().map(for_change);
        notes.map(Option::unwrap_or_default).collect()
    }

    fn map_look(&self, rom: &[u8], map: &EntityId) -> Result<MapLook, AdapterError> {
        let Some(maps) = &self.profile.tables.maps else {
            return Err(AdapterError::maps_unsupported(map));
        };
        let people = self.map_events_ctx().ok();
        let people = people.map(|(_, cfg, n)| People::open(rom, &self.profile, cfg, n));
        map_look(rom, maps, people.as_ref(), &self.map_names(rom, maps), map)
    }

    fn list_entities(
        &self,
        rom: &[u8],
        schema_id: &str,
    ) -> Result<Vec<EntitySummary>, AdapterError> {
        if schema_id == "maps" {
            let maps = self.maps_cfg()?;
            return list_maps(rom, maps, &self.map_names(rom, maps));
        }
        if schema_id == "map_events" {
            let (maps, events, count) = self.map_events_ctx()?;
            let names = self.map_names(rom, maps);
            return list_map_events(rom, maps, events, count, &names);
        }
        let table = self
            .profile
            .tables
            .records
            .get(schema_id)
            .ok_or_else(|| AdapterError::UnknownSchema(schema_id.to_owned()))?;
        let mut out = Vec::with_capacity(table.count);
        for idx in 0..table.count {
            let (start, end) = record_span(rom.len(), table, schema_id, idx)?;
            let rec = rom.get(start..end).ok_or(AdapterError::OutOfBounds {
                offset: start,
                len: table.record_size,
                rom_len: rom.len(),
            })?;
            out.push(EntitySummary {
                id: EntityId::from(idx.to_string()),
                label: record_label(rec, table, idx, rom.len(), start)?,
            });
        }
        Ok(out)
    }

    fn read_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError> {
        if schema_id == "maps" {
            return read_map(rom, self.maps_cfg()?, id);
        }
        if schema_id == "map_events" {
            let (maps, events, count) = self.map_events_ctx()?;
            return read_map_event(rom, maps, events, count, id);
        }
        let table = self
            .profile
            .tables
            .records
            .get(schema_id)
            .ok_or_else(|| AdapterError::UnknownSchema(schema_id.to_owned()))?;
        let idx = parse_entity_index(schema_id, id, table.count)?;
        let (start, end) = record_span(rom.len(), table, schema_id, idx)?;
        let rec = rom.get(start..end).ok_or(AdapterError::OutOfBounds {
            offset: start,
            len: table.record_size,
            rom_len: rom.len(),
        })?;

        let mut fields = BTreeMap::new();
        for f in &table.fields {
            let val = read_profile_field(rec, f, rom.len(), start)?;
            fields.insert(f.name.clone(), val);
        }

        if let Some(party) = &table.party {
            let info = resolve_party(rom, rec, table, party, start)?;
            for slot in 0..usize::from(info.size) {
                let entry_off = info
                    .offset
                    .checked_add(slot.saturating_mul(info.stride))
                    .ok_or(AdapterError::OutOfBounds {
                        offset: info.offset,
                        len: info.stride,
                        rom_len: rom.len(),
                    })?;
                let lvl_off =
                    entry_off
                        .checked_add(party.lvl_offset)
                        .ok_or(AdapterError::OutOfBounds {
                            offset: entry_off,
                            len: 1,
                            rom_len: rom.len(),
                        })?;
                let lvl = *rom.get(lvl_off).ok_or(AdapterError::OutOfBounds {
                    offset: lvl_off,
                    len: 1,
                    rom_len: rom.len(),
                })?;
                let sp_off = entry_off.checked_add(party.species_offset).ok_or(
                    AdapterError::OutOfBounds {
                        offset: entry_off,
                        len: 2,
                        rom_len: rom.len(),
                    },
                )?;
                let sp_bytes = sp_off
                    .checked_add(2)
                    .and_then(|e| rom.get(sp_off..e))
                    .ok_or(AdapterError::OutOfBounds {
                        offset: sp_off,
                        len: 2,
                        rom_len: rom.len(),
                    })?;
                let sp_arr: [u8; 2] = sp_bytes
                    .try_into()
                    .map_err(|_| AdapterError::CodecError("species slice length".into()))?;
                fields.insert(format!("party_{slot}_lvl"), FieldValue::U8(lvl));
                fields.insert(
                    format!("party_{slot}_species"),
                    FieldValue::U16(u16::from_le_bytes(sp_arr)),
                );
            }
        }

        Ok(EntityRecord {
            schema_id: schema_id.to_owned(),
            id: id.clone(),
            fields,
        })
    }

    fn locate_fields(
        &self,
        rom: &[u8],
        ranges: &[Range<usize>],
    ) -> Result<Vec<FieldLocation>, AdapterError> {
        let mut out = Vec::new();
        for (schema_id, table) in &self.profile.tables.records {
            locate_record_fields(rom, schema_id, table, ranges, &mut out)?;
        }
        if let Some(maps) = &self.profile.tables.maps {
            let events = self.map_events_ctx().ok().map(|(_, cfg, n)| (cfg, n));
            let names = self.map_names(rom, maps);
            locate_map_fields(rom, maps, events, &names, ranges, &mut out)?;
        }
        Ok(out)
    }

    fn stage_edit(&self, rom: &[u8], edit: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        self.stage_edit_with_base(rom, edit, None)
    }

    fn stage_edit_with_base(
        &self,
        rom: &[u8],
        edit: &StagedEdit,
        base: Option<BaseProvenance<'_>>,
    ) -> Result<Vec<BytePatch>, AdapterError> {
        self.verify_rom_bytes(rom, base)
            .map_err(AdapterError::DowngradedToLayer1)?;
        self.stage_on_verified_rom(rom, edit)
    }

    fn stage_each_with_base(
        &self,
        rom: &[u8],
        edits: &[StagedEdit],
        base: Option<BaseProvenance<'_>>,
    ) -> Result<Vec<Result<Vec<BytePatch>, AdapterError>>, AdapterError> {
        self.verify_rom_bytes(rom, base)
            .map_err(AdapterError::DowngradedToLayer1)?;
        let stage = |edit| self.stage_on_verified_rom(rom, edit);
        Ok(edits.iter().map(stage).collect())
    }
}

/// What the views of one schema's records share.
struct Links<'a> {
    names: FieldNames<'a>,
    pictures: FieldPictures<'a>,
    /// Only for people on maps.
    people: Option<MapPeople<'a>>,
    /// Only for the records that those people link to.
    fighters: Option<Fighters>,
}

impl Gen3Adapter {
    fn field_links<'a>(&'a self, rom: &'a [u8], schema_id: &str) -> Links<'a> {
        let schema = self.schemas.iter().find(|s| s.id == schema_id);
        let fields = schema.map_or(&[][..], |s| &s.fields);
        let is_people = schema_id == "map_events";
        Links {
            names: FieldNames::open(rom, &self.profile.name_lists, fields),
            pictures: FieldPictures::open(rom, &self.profile.picture_sets, fields),
            people: is_people.then(|| self.map_people(rom)).flatten(),
            fighters: self.fighters(rom, schema_id),
        }
    }

    fn view_with(
        &self,
        rom: &[u8],
        links: &Links<'_>,
        schema_id: &str,
        id: &EntityId,
    ) -> Result<RecordView, AdapterError> {
        let record = self.read_entity(rom, schema_id, id)?;
        let table = self.profile.tables.records.get(schema_id);
        let party = table.and_then(|t| t.party.as_ref());
        let limits = if schema_id == "map_events" {
            let (maps, events, _) = self.map_events_ctx()?;
            person_limits(rom, maps, events, &record)
        } else {
            party.map_or_else(BTreeMap::new, |p| party_limits(p, &record))
        };
        let (outcome, shared) = match &links.people {
            Some(people) => (people.outcome(&record), people.shared(&record)),
            None => (
                table.and_then(|t| outcome(t, &links.names, &links.pictures, &record)),
                links.fighters.as_ref().and_then(|f| f.shared(&record)),
            ),
        };
        Ok(RecordView {
            names: links.names.of(&record),
            limits,
            outcome,
            record,
            shared,
        })
    }

    fn stage_person(&self, rom: &[u8], edit: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        let (maps, events, trainers) = self.map_events_ctx()?;
        let schema = self.schemas.iter().find(|s| s.id == edit.schema_id);
        let schema = schema.ok_or_else(|| AdapterError::UnknownSchema(edit.schema_id.clone()))?;
        let checked = |(field, patch): (&str, BytePatch)| {
            reject_signature_overlap(&self.checks, field, patch.offset, &patch.bytes)?;
            Ok(patch)
        };
        let patches = stage_person(rom, maps, events, schema, trainers, edit)?;
        patches.into_iter().map(checked).collect()
    }

    /// Callers must have passed `verify_rom_bytes` for this ROM first.
    fn stage_on_verified_rom(
        &self,
        rom: &[u8],
        edit: &StagedEdit,
    ) -> Result<Vec<BytePatch>, AdapterError> {
        if edit.schema_id == "map_events" {
            return self.stage_person(rom, edit);
        }
        if edit.schema_id == "maps" && self.profile.tables.maps.is_some() {
            return Err(AdapterError::ConstraintViolation {
                field: "*".into(),
                message: "These records can't be changed".into(),
            });
        }
        let table = self
            .profile
            .tables
            .records
            .get(&edit.schema_id)
            .ok_or_else(|| AdapterError::UnknownSchema(edit.schema_id.clone()))?;
        require_changes(edit)?;
        let idx = parse_entity_index(&edit.schema_id, &edit.id, table.count)?;
        let (start, end) = record_span(rom.len(), table, &edit.schema_id, idx)?;
        let rec = rom.get(start..end).ok_or(AdapterError::OutOfBounds {
            offset: start,
            len: table.record_size,
            rom_len: rom.len(),
        })?;

        let party_info = match &table.party {
            Some(party) => Some((party, resolve_party(rom, rec, table, party, start)?)),
            None => None,
        };
        let mut effective_party_size = party_info.as_ref().map_or(0, |(_, info)| info.size);
        if let Some((party, info)) = &party_info {
            if let Some(val) = edit.changes.get(&party.size_field) {
                let FieldValue::U8(new_size) = *val else {
                    return Err(AdapterError::TypeMismatch {
                        field: party.size_field.clone(),
                        expected: "u8",
                    });
                };
                let refused = |message: String| AdapterError::ConstraintViolation {
                    field: party.size_field.clone(),
                    message,
                };
                if info.size == 0 {
                    return Err(refused("there is no party to change".into()));
                }
                if new_size == 0 {
                    return Err(refused("must be at least 1".into()));
                }
                // Growing means moving the party, which edits can't do.
                if new_size > info.size {
                    return Err(refused(format!("can't grow past {} yet", info.size)));
                }
                let needed = usize::from(new_size)
                    .checked_mul(info.stride)
                    .and_then(|n| info.offset.checked_add(n))
                    .ok_or(AdapterError::OutOfBounds {
                        offset: info.offset,
                        len: info.stride,
                        rom_len: rom.len(),
                    })?;
                if needed > rom.len() {
                    return Err(AdapterError::OutOfBounds {
                        offset: info.offset,
                        len: usize::from(new_size).saturating_mul(info.stride),
                        rom_len: rom.len(),
                    });
                }
                effective_party_size = new_size;
            }
        }

        let mut patches = Vec::with_capacity(edit.changes.len());
        // One byte per offset that holds parts, with the field to blame for it.
        let mut packed: BTreeMap<usize, (&str, u8)> = BTreeMap::new();
        for (field_name, value) in &edit.changes {
            if let Some(f) = table.fields.iter().find(|f| f.name == *field_name) {
                if f.bits.is_some() {
                    let offset = start
                        .checked_add(f.offset)
                        .ok_or(AdapterError::OutOfBounds {
                            offset: start,
                            len: f.length,
                            rom_len: rom.len(),
                        })?;
                    let current = match packed.get(&offset) {
                        Some((_, byte)) => *byte,
                        None => *rom.get(offset).ok_or(AdapterError::OutOfBounds {
                            offset,
                            len: 1,
                            rom_len: rom.len(),
                        })?,
                    };
                    let byte = encode_part(f, value, current)?;
                    packed.insert(offset, (field_name, byte));
                    continue;
                }
                let bytes = encode_profile_field(f, value)?;
                let offset = start
                    .checked_add(f.offset)
                    .ok_or(AdapterError::OutOfBounds {
                        offset: start,
                        len: f.length,
                        rom_len: rom.len(),
                    })?;
                let patch_end =
                    offset
                        .checked_add(bytes.len())
                        .ok_or(AdapterError::OutOfBounds {
                            offset,
                            len: bytes.len(),
                            rom_len: rom.len(),
                        })?;
                if patch_end > rom.len() {
                    return Err(AdapterError::OutOfBounds {
                        offset,
                        len: bytes.len(),
                        rom_len: rom.len(),
                    });
                }
                reject_signature_overlap(&self.checks, field_name, offset, &bytes)?;
                patches.push(BytePatch { offset, bytes });
                continue;
            }
            if let Some((party, info)) = &party_info {
                if let Some((slot, kind)) = parse_party_field_name(field_name, party.max_party_size)
                {
                    if slot >= effective_party_size {
                        return Err(AdapterError::ConstraintViolation {
                            field: field_name.clone(),
                            message: match effective_party_size {
                                0 => "there is no party to change".into(),
                                size => format!("the party has only {size}"),
                            },
                        });
                    }
                    let entry_off = info
                        .offset
                        .checked_add(usize::from(slot).saturating_mul(info.stride))
                        .ok_or(AdapterError::OutOfBounds {
                            offset: info.offset,
                            len: info.stride,
                            rom_len: rom.len(),
                        })?;
                    let (rel_off, bytes) = match kind {
                        PartyFieldKind::Lvl => {
                            let FieldValue::U8(lvl) = *value else {
                                return Err(AdapterError::TypeMismatch {
                                    field: field_name.clone(),
                                    expected: "u8",
                                });
                            };
                            if !(1..=100).contains(&lvl) {
                                return Err(AdapterError::ConstraintViolation {
                                    field: field_name.clone(),
                                    message: "must be 1 to 100".into(),
                                });
                            }
                            (party.lvl_offset, vec![lvl])
                        }
                        PartyFieldKind::Species => {
                            let FieldValue::U16(sp) = *value else {
                                return Err(AdapterError::TypeMismatch {
                                    field: field_name.clone(),
                                    expected: "u16",
                                });
                            };
                            if sp == 0 || sp > party.max_species {
                                return Err(AdapterError::ConstraintViolation {
                                    field: field_name.clone(),
                                    message: format!("must be 1 to {}", party.max_species),
                                });
                            }
                            (party.species_offset, sp.to_le_bytes().to_vec())
                        }
                    };
                    let offset =
                        entry_off
                            .checked_add(rel_off)
                            .ok_or(AdapterError::OutOfBounds {
                                offset: entry_off,
                                len: bytes.len(),
                                rom_len: rom.len(),
                            })?;
                    let patch_end =
                        offset
                            .checked_add(bytes.len())
                            .ok_or(AdapterError::OutOfBounds {
                                offset,
                                len: bytes.len(),
                                rom_len: rom.len(),
                            })?;
                    if patch_end > rom.len() {
                        return Err(AdapterError::OutOfBounds {
                            offset,
                            len: bytes.len(),
                            rom_len: rom.len(),
                        });
                    }
                    reject_signature_overlap(&self.checks, field_name, offset, &bytes)?;
                    patches.push(BytePatch { offset, bytes });
                    continue;
                }
            }
            return Err(AdapterError::UnknownField {
                schema_id: edit.schema_id.clone(),
                field: field_name.clone(),
            });
        }

        for (offset, (field_name, byte)) in packed {
            let bytes = vec![byte];
            reject_signature_overlap(&self.checks, field_name, offset, &bytes)?;
            patches.push(BytePatch { offset, bytes });
        }

        patches.sort_by_key(|p| p.offset);
        Ok(patches)
    }
}

pub(crate) fn require_changes(edit: &StagedEdit) -> Result<(), AdapterError> {
    if edit.changes.is_empty() {
        return Err(AdapterError::ConstraintViolation {
            field: "*".into(),
            message: "There is nothing to change".into(),
        });
    }
    Ok(())
}

pub(crate) struct ResolvedParty {
    ptr: u32,
    flags: u8,
    pub(crate) offset: usize,
    pub(crate) size: u8,
    pub(crate) stride: usize,
}

fn reject_signature_overlap(
    checks: &[DecodedCheck],
    field: &str,
    offset: usize,
    bytes: &[u8],
) -> Result<(), AdapterError> {
    let patch_end = offset.saturating_add(bytes.len());
    for check in checks {
        let check_end = check.offset.saturating_add(check.expected.len());
        let overlap_start = offset.max(check.offset);
        let overlap_end = patch_end.min(check_end);
        if overlap_start < overlap_end {
            let patch_slice = bytes.get(overlap_start - offset..overlap_end - offset);
            let check_slice = check
                .expected
                .get(overlap_start - check.offset..overlap_end - check.offset);
            if patch_slice != check_slice {
                return Err(AdapterError::ConstraintViolation {
                    field: field.to_owned(),
                    message: "would overwrite a part Cartridge uses to recognise the game".into(),
                });
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum PartyFieldKind {
    Lvl,
    Species,
}

fn parse_party_field_name(name: &str, max_party_size: u8) -> Option<(u8, PartyFieldKind)> {
    let rest = name.strip_prefix("party_")?;
    let (slot_str, suffix) = rest.split_once('_')?;
    let slot: u8 = slot_str.parse().ok()?;
    // One spelling per slot, so one edit cannot name the same byte twice.
    if slot >= max_party_size || slot.to_string() != slot_str {
        return None;
    }
    match suffix {
        "lvl" => Some((slot, PartyFieldKind::Lvl)),
        "species" => Some((slot, PartyFieldKind::Species)),
        _ => None,
    }
}

fn validate_profile(profile: &Gen3Profile) -> Result<Vec<DecodedCheck>, ProfileLoadError> {
    if profile.id.trim().is_empty() || profile.title.trim().is_empty() {
        return Err(ProfileLoadError("id and title must be non-empty".into()));
    }
    if profile.game_code.len() != 4 || !profile.game_code.is_ascii() {
        return Err(ProfileLoadError(
            "game_code must be 4 ASCII characters".into(),
        ));
    }
    if profile.base_sha256.len() != 64
        || !profile.base_sha256.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(ProfileLoadError(
            "base_sha256 must be 64 hex characters".into(),
        ));
    }
    let rom_size = profile.signatures.rom_size;
    if !(GBA_HEADER_LEN..=(GBA_ROM_MAX_SIZE as usize)).contains(&rom_size) {
        return Err(ProfileLoadError(format!(
            "rom_size {rom_size} outside 0xC0..=32MiB"
        )));
    }
    let mut checks = Vec::with_capacity(profile.signatures.checks.len());
    for c in &profile.signatures.checks {
        let expected = decode_hex(&c.expected_hex)?;
        if expected.is_empty() {
            return Err(ProfileLoadError(format!(
                "signature '{}' has empty hex",
                c.name
            )));
        }
        let end = c
            .offset
            .checked_add(expected.len())
            .ok_or_else(|| ProfileLoadError(format!("signature '{}' offset overflow", c.name)))?;
        if end > rom_size {
            return Err(ProfileLoadError(format!(
                "signature '{}' exceeds rom_size",
                c.name
            )));
        }
        checks.push(DecodedCheck {
            offset: c.offset,
            expected,
        });
    }
    validate_name_lists(&profile.name_lists, rom_size)?;
    validate_picture_sets(&profile.picture_sets, rom_size)?;
    for (tid, t) in &profile.tables.records {
        if t.record_size == 0 || t.offset < GBA_HEADER_LEN {
            return Err(ProfileLoadError(format!(
                "table '{tid}' has invalid offset or record_size"
            )));
        }
        let table_end = t
            .record_size
            .checked_mul(t.count)
            .and_then(|n| t.offset.checked_add(n))
            .ok_or_else(|| ProfileLoadError(format!("table '{tid}' bounds overflow")))?;
        if table_end > rom_size {
            return Err(ProfileLoadError(format!(
                "table '{tid}' exceeds rom_size {rom_size}"
            )));
        }
        let mut seen = BTreeSet::new();
        let mut ranges: Vec<(usize, usize)> = Vec::with_capacity(t.fields.len());
        for f in &t.fields {
            if f.name.trim().is_empty() || !seen.insert(f.name.as_str()) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' invalid or duplicate field '{}'",
                    f.name
                )));
            }
            let expected_len_ok = match f.kind {
                ProfileFieldKind::U8 => f.length == 1,
                ProfileFieldKind::U16 => f.length == 2,
                ProfileFieldKind::GbaPtr => f.length == 4,
                ProfileFieldKind::Gen3Text => f.length >= 2,
            };
            let end = f.offset.checked_add(f.length);
            if !expected_len_ok || end.is_none_or(|e| e > t.record_size) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' field '{}' has invalid length or bounds",
                    f.name
                )));
            }
            if let Some((first, width)) = f.bits {
                if f.kind != ProfileFieldKind::U8
                    || width == 0
                    || first.checked_add(width).is_none_or(|e| e > 8)
                {
                    return Err(ProfileLoadError(format!(
                        "table '{tid}' field '{}' has invalid bits",
                        f.name
                    )));
                }
            }
            // Read-only fields never make patches, so they may cover editable ones.
            if !f.readonly {
                ranges.push(bit_range(f));
            }
        }
        ranges.sort_unstable();
        for pair in ranges.windows(2) {
            if let [a, b] = pair {
                if a.1 > b.0 {
                    return Err(ProfileLoadError(format!(
                        "table '{tid}' has overlapping fields"
                    )));
                }
            }
        }
        let species_names = t.party.as_ref().and_then(|p| p.species_names.as_ref());
        for list in t
            .fields
            .iter()
            .filter_map(|f| f.names.as_ref())
            .chain(species_names)
        {
            if !profile.name_lists.contains_key(list) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' uses unknown name list '{list}'"
                )));
            }
        }
        let species_picture = t.party.as_ref().and_then(|p| p.species_picture.as_ref());
        for set in t
            .fields
            .iter()
            .filter_map(|f| f.picture.as_ref())
            .chain(species_picture)
        {
            if !profile.picture_sets.contains_key(set) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' uses unknown picture set '{set}'"
                )));
            }
        }
        if let Some(ref lf) = t.label_field {
            if !seen.contains(lf.as_str()) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' label_field '{lf}' not found"
                )));
            }
        }
        validate_outcome(tid, t)?;
        if let Some(party) = &t.party {
            let has_kind = |name: &str, kind: ProfileFieldKind| {
                t.fields.iter().any(|f| f.name == name && f.kind == kind)
            };
            if !has_kind(&party.ptr_field, ProfileFieldKind::GbaPtr)
                || !has_kind(&party.size_field, ProfileFieldKind::U8)
                || !has_kind(&party.flags_field, ProfileFieldKind::U8)
            {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' party layout references missing/mismatched fields"
                )));
            }
            if !(1..=6).contains(&party.max_party_size) || party.max_species == 0 {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' invalid party bounds"
                )));
            }
            let min_stride = party.default_moves_stride.min(party.custom_moves_stride);
            if min_stride == 0
                || party
                    .lvl_offset
                    .checked_add(1)
                    .is_none_or(|e| e > min_stride)
                || party
                    .species_offset
                    .checked_add(2)
                    .is_none_or(|e| e > min_stride)
            {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' party field offsets exceed stride"
                )));
            }
            for slot in 0..party.max_party_size {
                let lvl = format!("party_{slot}_lvl");
                let sp = format!("party_{slot}_species");
                if seen.contains(lvl.as_str()) || seen.contains(sp.as_str()) {
                    return Err(ProfileLoadError(format!(
                        "table '{tid}' base field collides with generated party field"
                    )));
                }
            }
        }
    }
    let area_names = profile
        .tables
        .maps
        .as_ref()
        .and_then(|m| m.area_names.as_ref());
    if let Some(list) = area_names.filter(|list| !profile.name_lists.contains_key(*list)) {
        return Err(ProfileLoadError(format!(
            "table 'maps' uses unknown name list '{list}'"
        )));
    }
    let people = profile.tables.map_events.as_ref();
    let sprite_names = people.and_then(|p| p.sprite_names.as_ref());
    if let Some(list) = sprite_names.filter(|list| !profile.name_lists.contains_key(*list)) {
        return Err(ProfileLoadError(format!(
            "table 'map_events' uses unknown name list '{list}'"
        )));
    }
    let sprites = people.and_then(|p| p.sprite_picture.as_ref());
    if let Some(set) = sprites.filter(|set| !profile.picture_sets.contains_key(*set)) {
        return Err(ProfileLoadError(format!(
            "table 'map_events' uses unknown picture set '{set}'"
        )));
    }
    let table_names: BTreeSet<&str> = profile.tables.records.keys().map(String::as_str).collect();
    validate_map_configs(
        profile.tables.maps.as_ref(),
        profile.tables.map_events.as_ref(),
        rom_size,
        &table_names,
    )?;
    Ok(checks)
}

fn build_schemas(profile: &Gen3Profile) -> Vec<EntitySchema> {
    let mut schemas: Vec<EntitySchema> = profile
        .tables
        .records
        .iter()
        .map(|(id, table)| {
            let mut fields: Vec<FieldDescriptor> = table
                .fields
                .iter()
                .map(|f| FieldDescriptor {
                    name: f.name.clone(),
                    label: f.label.clone(),
                    field_type: match f.kind {
                        ProfileFieldKind::U8 => FieldType::U8,
                        ProfileFieldKind::U16 => FieldType::U16,
                        ProfileFieldKind::Gen3Text => FieldType::Text {
                            max_len: f.length.saturating_sub(1),
                        },
                        ProfileFieldKind::GbaPtr => FieldType::Pointer,
                    },
                    constraints: FieldConstraints {
                        min: f.min,
                        max: field_max(f),
                        readonly: f.readonly,
                    },
                    display: FieldDisplay {
                        short_label: f.short_label.clone(),
                        group: f.group.clone(),
                        member: None,
                        names: f.names.clone(),
                        picture: f.picture.clone(),
                        technical: f.technical,
                    },
                })
                .collect();
            if let Some(party) = &table.party {
                for slot in 0..party.max_party_size {
                    fields.push(FieldDescriptor {
                        name: format!("party_{slot}_species"),
                        label: format!("Party {} species", slot + 1),
                        field_type: FieldType::U16,
                        constraints: FieldConstraints {
                            min: Some(1),
                            max: Some(i64::from(party.max_species)),
                            readonly: false,
                        },
                        display: FieldDisplay {
                            short_label: Some("Species".into()),
                            member: Some(slot),
                            group: party.group.clone(),
                            names: party.species_names.clone(),
                            picture: party.species_picture.clone(),
                            ..FieldDisplay::default()
                        },
                    });
                    fields.push(FieldDescriptor {
                        name: format!("party_{slot}_lvl"),
                        label: format!("Party {} level", slot + 1),
                        field_type: FieldType::U8,
                        constraints: FieldConstraints {
                            min: Some(1),
                            max: Some(100),
                            readonly: false,
                        },
                        display: FieldDisplay {
                            short_label: Some("Level".into()),
                            member: Some(slot),
                            group: party.group.clone(),
                            ..FieldDisplay::default()
                        },
                    });
                }
            }
            EntitySchema {
                id: id.clone(),
                label: table.label.clone(),
                fields,
                operations: Vec::new(),
                creation_template: None,
            }
        })
        .collect();
    if let Some(ref maps) = profile.tables.maps {
        schemas.push(map_schema(maps));
    }
    if let Some(ref events) = profile.tables.map_events {
        schemas.push(map_events_schema(events, &profile.picture_sets));
    }
    schemas
}

fn verify_table_integrity(
    rom: &[u8],
    base_rom: Option<&[u8]>,
    table_id: &str,
    table: &TableDescriptor,
) -> Result<(), String> {
    let table_end = table
        .record_size
        .checked_mul(table.count)
        .and_then(|n| table.offset.checked_add(n))
        .ok_or_else(|| format!("table '{table_id}' bounds overflow"))?;
    if table_end > rom.len() {
        return Err(format!("table '{table_id}' exceeds ROM size"));
    }
    let Some(party) = table.party.as_ref() else {
        return Ok(());
    };
    for idx in 0..table.count {
        let start = idx
            .checked_mul(table.record_size)
            .and_then(|n| table.offset.checked_add(n))
            .ok_or_else(|| format!("table '{table_id}' record {idx} offset overflow"))?;
        let end = start
            .checked_add(table.record_size)
            .ok_or_else(|| format!("table '{table_id}' record {idx} end overflow"))?;
        let rec = rom
            .get(start..end)
            .ok_or_else(|| format!("table '{table_id}' record {idx} out of bounds"))?;
        let current = resolve_party(rom, rec, table, party, start)
            .map_err(|err| format!("table '{table_id}' record {idx}: {err}"))?;
        if let Some(base) = base_rom {
            let base_rec = base
                .get(start..end)
                .ok_or_else(|| format!("table '{table_id}' base record {idx} out of bounds"))?;
            let orig = resolve_party(base, base_rec, table, party, start)
                .map_err(|err| format!("table '{table_id}' base record {idx}: {err}"))?;
            if current.ptr != orig.ptr || current.flags != orig.flags || current.size > orig.size {
                return Err(format!(
                    "table '{table_id}' record {idx}: structural party layout diverged from base ROM"
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn resolve_party(
    rom: &[u8],
    rec: &[u8],
    table: &TableDescriptor,
    party: &PartyLayout,
    rec_start: usize,
) -> Result<ResolvedParty, AdapterError> {
    let ptr_f = find_field(table, &party.ptr_field)?;
    let size_f = find_field(table, &party.size_field)?;
    let flags_f = find_field(table, &party.flags_field)?;

    let FieldValue::Pointer(ptr) = read_profile_field(rec, ptr_f, rom.len(), rec_start)? else {
        return Err(AdapterError::CodecError("party_ptr type mismatch".into()));
    };
    let FieldValue::U8(size) = read_profile_field(rec, size_f, rom.len(), rec_start)? else {
        return Err(AdapterError::CodecError("party_size type mismatch".into()));
    };
    let FieldValue::U8(flags) = read_profile_field(rec, flags_f, rom.len(), rec_start)? else {
        return Err(AdapterError::CodecError("party_flags type mismatch".into()));
    };

    if flags & !party.valid_flags_mask != 0 {
        return Err(AdapterError::CodecError(format!(
            "unexpected party_flags 0x{flags:02X}"
        )));
    }
    let stride = if flags & party.custom_moves_flag != 0 {
        party.custom_moves_stride
    } else {
        party.default_moves_stride
    };
    if size == 0 && ptr == 0 {
        return Ok(ResolvedParty {
            ptr,
            flags,
            offset: 0,
            size: 0,
            stride,
        });
    }
    if size > party.max_party_size {
        return Err(AdapterError::ConstraintViolation {
            field: party.size_field.clone(),
            message: format!("party_size {size} exceeds max {}", party.max_party_size),
        });
    }
    let offset = gba_ptr_to_offset(ptr, rom.len())?;
    let total_bytes = usize::from(size)
        .checked_mul(stride)
        .ok_or(AdapterError::OutOfBounds {
            offset,
            len: stride,
            rom_len: rom.len(),
        })?;
    let end = offset
        .checked_add(total_bytes)
        .ok_or(AdapterError::OutOfBounds {
            offset,
            len: total_bytes,
            rom_len: rom.len(),
        })?;
    if end > rom.len() {
        return Err(AdapterError::OutOfBounds {
            offset,
            len: total_bytes,
            rom_len: rom.len(),
        });
    }
    Ok(ResolvedParty {
        ptr,
        flags,
        offset,
        size,
        stride,
    })
}

pub(crate) fn gba_ptr_to_offset(ptr: u32, rom_len: usize) -> Result<usize, AdapterError> {
    let max_addr = GBA_ROM_BASE_ADDR.saturating_add(GBA_ROM_MAX_SIZE);
    if !(GBA_ROM_BASE_ADDR..max_addr).contains(&ptr) {
        return Err(AdapterError::CodecError(format!(
            "invalid GBA ROM pointer 0x{ptr:08X}"
        )));
    }
    let offset = (ptr - GBA_ROM_BASE_ADDR) as usize;
    if offset < GBA_HEADER_LEN || offset >= rom_len {
        return Err(AdapterError::OutOfBounds {
            offset,
            len: 1,
            rom_len,
        });
    }
    Ok(offset)
}

pub(crate) fn find_field<'a>(
    table: &'a TableDescriptor,
    name: &str,
) -> Result<&'a ProfileField, AdapterError> {
    table
        .fields
        .iter()
        .find(|f| f.name == name)
        .ok_or_else(|| AdapterError::CodecError(format!("missing profile field '{name}'")))
}

fn parse_entity_index(schema_id: &str, id: &EntityId, count: usize) -> Result<usize, AdapterError> {
    // "01" and "+1" also parse as 1; one spelling per record lets callers compare ids as text.
    id.as_str()
        .parse()
        .ok()
        .filter(|idx: &usize| *idx < count && idx.to_string() == id.as_str())
        .ok_or_else(|| AdapterError::UnknownEntity {
            schema_id: schema_id.to_owned(),
            id: id.clone(),
        })
}

pub(crate) fn record_label(
    rec: &[u8],
    table: &TableDescriptor,
    idx: usize,
    rom_len: usize,
    rec_start: usize,
) -> Result<String, AdapterError> {
    let name = record_name(rec, table, rom_len, rec_start)?;
    Ok(name.unwrap_or_else(|| format!("#{idx}")))
}

/// `None` when the table has no names or this one is blank.
pub(crate) fn record_name(
    rec: &[u8],
    table: &TableDescriptor,
    rom_len: usize,
    rec_start: usize,
) -> Result<Option<String>, AdapterError> {
    let Some(name) = &table.label_field else {
        return Ok(None);
    };
    let field = find_field(table, name)?;
    match read_profile_field(rec, field, rom_len, rec_start)? {
        FieldValue::Text(text) if !text.trim().is_empty() => Ok(Some(text)),
        _ => Ok(None),
    }
}

pub(crate) fn record_span(
    rom_len: usize,
    table: &TableDescriptor,
    schema_id: &str,
    idx: usize,
) -> Result<(usize, usize), AdapterError> {
    if idx >= table.count {
        return Err(AdapterError::UnknownEntity {
            schema_id: schema_id.to_owned(),
            id: EntityId::from(idx.to_string()),
        });
    }
    let start = idx
        .checked_mul(table.record_size)
        .and_then(|n| table.offset.checked_add(n))
        .ok_or(AdapterError::OutOfBounds {
            offset: table.offset,
            len: table.record_size,
            rom_len,
        })?;
    let end = start
        .checked_add(table.record_size)
        .ok_or(AdapterError::OutOfBounds {
            offset: start,
            len: table.record_size,
            rom_len,
        })?;
    if end > rom_len {
        return Err(AdapterError::OutOfBounds {
            offset: start,
            len: table.record_size,
            rom_len,
        });
    }
    Ok((start, end))
}

fn read_profile_field(
    rec: &[u8],
    f: &ProfileField,
    rom_len: usize,
    rec_start: usize,
) -> Result<FieldValue, AdapterError> {
    let slice = f
        .offset
        .checked_add(f.length)
        .and_then(|end| rec.get(f.offset..end))
        .ok_or(AdapterError::OutOfBounds {
            offset: rec_start.saturating_add(f.offset),
            len: f.length,
            rom_len,
        })?;
    match f.kind {
        ProfileFieldKind::U8 => {
            let byte = *slice.first().ok_or(AdapterError::OutOfBounds {
                offset: rec_start.saturating_add(f.offset),
                len: 1,
                rom_len,
            })?;
            Ok(FieldValue::U8(match f.bits {
                Some((first, width)) => (byte >> first) & low_mask(width),
                None => byte,
            }))
        }
        ProfileFieldKind::U16 => {
            let arr: [u8; 2] = slice
                .try_into()
                .map_err(|_| AdapterError::CodecError(format!("invalid u16 field '{}'", f.name)))?;
            Ok(FieldValue::U16(u16::from_le_bytes(arr)))
        }
        ProfileFieldKind::Gen3Text => Ok(FieldValue::Text(decode_gen3_text(slice))),
        ProfileFieldKind::GbaPtr => {
            let arr: [u8; 4] = slice
                .try_into()
                .map_err(|_| AdapterError::CodecError(format!("invalid ptr field '{}'", f.name)))?;
            Ok(FieldValue::Pointer(u32::from_le_bytes(arr)))
        }
    }
}

/// The lowest `width` bits set. Profile loading keeps `width` in 1..=8.
fn low_mask(width: u8) -> u8 {
    u8::MAX >> 8u8.saturating_sub(width)
}

/// First and one-past-last bit of a field within its record.
fn bit_range(f: &ProfileField) -> (usize, usize) {
    let start = f.offset.saturating_mul(8);
    let (first, width) = match f.bits {
        Some((first, width)) => (usize::from(first), usize::from(width)),
        None => (0, f.length.saturating_mul(8)),
    };
    let first = start.saturating_add(first);
    (first, first.saturating_add(width))
}

/// The declared `max`, or for a part the most its bits hold if that is less.
fn field_max(f: &ProfileField) -> Option<i64> {
    match f.bits {
        Some((_, width)) => {
            let limit = i64::from(low_mask(width));
            Some(f.max.map_or(limit, |max| max.min(limit)))
        }
        None => f.max,
    }
}

fn require_writable(f: &ProfileField) -> Result<(), AdapterError> {
    if f.readonly {
        return Err(AdapterError::ConstraintViolation {
            field: f.name.clone(),
            message: "can't be changed".into(),
        });
    }
    Ok(())
}

/// `current` with this part's bits replaced and every other bit kept.
fn encode_part(f: &ProfileField, val: &FieldValue, current: u8) -> Result<u8, AdapterError> {
    require_writable(f)?;
    let (Some((first, width)), FieldValue::U8(v)) = (f.bits, val) else {
        return Err(AdapterError::TypeMismatch {
            field: f.name.clone(),
            expected: "u8",
        });
    };
    check_int_bounds(&f.name, i64::from(*v), f.min, field_max(f))?;
    Ok((current & !(low_mask(width) << first)) | (*v << first))
}

fn encode_profile_field(f: &ProfileField, val: &FieldValue) -> Result<Vec<u8>, AdapterError> {
    require_writable(f)?;
    match (f.kind, val) {
        (ProfileFieldKind::U8, FieldValue::U8(v)) => {
            check_int_bounds(&f.name, i64::from(*v), f.min, f.max)?;
            Ok(vec![*v])
        }
        (ProfileFieldKind::U16, FieldValue::U16(v)) => {
            check_int_bounds(&f.name, i64::from(*v), f.min, f.max)?;
            Ok(v.to_le_bytes().to_vec())
        }
        (ProfileFieldKind::Gen3Text, FieldValue::Text(s)) => {
            encode_gen3_text(s, f.length).map_err(|e| match e {
                AdapterError::ConstraintViolation { message, .. } => {
                    AdapterError::ConstraintViolation {
                        field: f.name.clone(),
                        message,
                    }
                }
                other => other,
            })
        }
        (ProfileFieldKind::GbaPtr, FieldValue::Pointer(ptr)) => Ok(ptr.to_le_bytes().to_vec()),
        (kind, _) => Err(AdapterError::TypeMismatch {
            field: f.name.clone(),
            expected: match kind {
                ProfileFieldKind::U8 => "u8",
                ProfileFieldKind::U16 => "u16",
                ProfileFieldKind::Gen3Text => "text",
                ProfileFieldKind::GbaPtr => "pointer",
            },
        }),
    }
}

pub(crate) fn check_int_bounds(
    field: &str,
    val: i64,
    min: Option<i64>,
    max: Option<i64>,
) -> Result<(), AdapterError> {
    let message = match (min, max) {
        (_, Some(hi)) if val > hi || min.is_some_and(|lo| val < lo) => {
            format!("must be {} to {hi}", min.unwrap_or(0))
        }
        (Some(lo), None) if val < lo => format!("must be at least {lo}"),
        _ => return Ok(()),
    };
    Err(AdapterError::ConstraintViolation {
        field: field.to_owned(),
        message,
    })
}

fn decode_hex(hex: &str) -> Result<Vec<u8>, ProfileLoadError> {
    if !hex.len().is_multiple_of(2) {
        return Err(ProfileLoadError(format!("odd-length hex: {hex}")));
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| {
            hex.get(i..i + 2)
                .ok_or_else(|| ProfileLoadError(format!("invalid hex slice: {hex}")))
                .and_then(|pair| {
                    u8::from_str_radix(pair, 16)
                        .map_err(|_| ProfileLoadError(format!("invalid hex: {hex}")))
                })
        })
        .collect()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::adapters::gba_platform::GbaPlatformAdapter;
    pub(crate) use crate::practice_fixture::{
        build_practice_game as synthetic_emerald_fixture, place_name_tables, place_picture_tables,
        CLASS_NAMES_AT, PICTURE_TABLES_AT, SPECIES_NAMES_AT,
    };
    use crate::sdk::PlatformAdapter;

    thread_local! {
        /// Full ROM checks on this thread; each one hashes the whole image.
        pub(crate) static ROM_VERIFICATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    #[test]
    fn loads_builtin_emerald_profile_and_schemas() {
        let adapter = Gen3Adapter::builtin_emerald().expect("load builtin emerald");
        assert_eq!(adapter.profile().id, "pokemon-emerald-en-1.0");
        assert_eq!(adapter.profile().game_code, "BPEE");
        assert_eq!(adapter.profile().tables.records["trainers"].count, 855);

        let schemas = adapter.schemas();
        assert_eq!(schemas.len(), 3);
        let trainers = schemas
            .iter()
            .find(|s| s.id == "trainers")
            .expect("trainers schema");
        assert!(trainers.fields.iter().any(|f| f.name == "trainer_name"));
        assert!(trainers.fields.iter().any(|f| f.name == "party_0_lvl"));
        assert!(trainers.fields.iter().any(|f| f.name == "party_5_species"));
        let class = trainers.fields.iter().find(|f| f.name == "trainer_class");
        assert_eq!(
            class.expect("class field").display.names.as_deref(),
            Some("trainer_classes")
        );
        let pictures = adapter.profile().name_lists["trainer_pictures"]
            .labels
            .as_ref()
            .expect("picture labels");
        assert_eq!(pictures.len(), 93);
        assert_eq!(pictures.iter().collect::<BTreeSet<_>>().len(), 93);
        assert!(schemas.iter().any(|s| s.id == "maps"));
        assert!(schemas.iter().any(|s| s.id == "map_events"));

        let enc = encode_gen3_text("Brendan 1!", 12).expect("encode text");
        assert_eq!(decode_gen3_text(&enc), "Brendan 1!");
        let pair = encode_gen3_text("Tim & Sue", 12).expect("encode a pair");
        assert_eq!(decode_gen3_text(&pair), "Tim & Sue");
        let possessive = encode_gen3_text("COOK’S", 12).expect("encode an apostrophe");
        assert_eq!(decode_gen3_text(&possessive), "COOK’S");
        assert!(encode_gen3_text("ABCDEFGHIJKL", 12).is_err());
        assert!(encode_gen3_text("Bad@Name", 12).is_err());
    }

    #[test]
    fn every_map_sprite_has_a_label_of_its_own() {
        let adapter = Gen3Adapter::builtin_emerald().expect("load builtin emerald");
        let profile = adapter.profile();
        let people = profile.tables.map_events.as_ref().expect("map events");
        let set = people.sprite_picture.as_ref().expect("sprite set");
        let PictureSetConfig::ObjectSprites(set) = &profile.picture_sets[set] else {
            panic!("expected sprites");
        };
        let list = people.sprite_names.as_ref().expect("sprite names");
        let labels = profile.name_lists[list].labels.as_ref().expect("labels");
        assert_eq!(labels.len(), set.count);
        assert!(labels.iter().all(|label| !label.trim().is_empty()));
        let mut seen = BTreeSet::new();
        for label in labels {
            assert!(
                seen.insert(label.to_lowercase()),
                "'{label}' is there twice"
            );
        }
    }

    /// The real game, for ignored tests. Nothing read from it may be written to disk.
    pub(crate) fn retail_emerald() -> (Vec<u8>, Gen3Adapter) {
        let path = std::env::var("CARTRIDGE_EMERALD_ROM").expect("CARTRIDGE_EMERALD_ROM");
        let rom = std::fs::read(path).expect("read ROM");
        let adapter = Gen3Adapter::builtin_emerald().expect("load builtin emerald");
        (rom, adapter)
    }

    fn stored_number(trainer: &EntityRecord, field: &str) -> usize {
        match trainer.fields[field] {
            FieldValue::U8(v) => v.into(),
            FieldValue::Pointer(v) => v as usize,
            ref other => panic!("{field} is {other:?}"),
        }
    }

    /// Such a trainer's party members are stored twice as far apart.
    pub(crate) fn has_own_moves(trainer: &EntityRecord) -> bool {
        stored_number(trainer, "party_flags") & 1 != 0
    }

    /// The bits of the real game that hold a trainer's field, as (offset, mask).
    /// Written from the struct layout, so tests can check the adapter against it.
    pub(crate) fn stored_in(trainer: &EntityRecord, field: &str) -> Vec<(usize, u8)> {
        let id: usize = trainer.id.as_str().parse().expect("id");
        let at = 0x31_0030 + id * 40;
        let whole = |start: usize, len: usize| (start..start + len).map(|b| (b, 0xFF)).collect();
        match field {
            "trainer_class" => whole(at + 1, 1),
            "encounter_music" => vec![(at + 2, 0x7F)],
            "gender" => vec![(at + 2, 0x80)],
            "trainer_pic" => whole(at + 3, 1),
            "trainer_name" => whole(at + 4, 12),
            "party_size" => whole(at + 32, 1),
            member => {
                let slot = usize::from(member.as_bytes()[6] - b'0');
                let stride = if has_own_moves(trainer) { 16 } else { 8 };
                let party = stored_number(trainer, "party_ptr") - 0x0800_0000;
                let entry = party + slot * stride;
                if member.ends_with("_lvl") {
                    whole(entry + 2, 1)
                } else {
                    whole(entry + 4, 2)
                }
            }
        }
    }

    /// Trainer 0 is a blank entry whose first four bytes tell Cartridge this is the right game.
    pub(crate) fn is_protected(trainer: &EntityRecord, field: &str) -> bool {
        let in_first_four = ["trainer_class", "encounter_music", "gender", "trainer_pic"];
        trainer.id.as_str() == "0" && in_first_four.contains(&field)
    }

    // Synthetic fixtures replace base_sha256, so only a real ROM can prove the shipped hash.
    #[test]
    #[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
    fn builtin_emerald_profile_matches_retail_rom() {
        let (rom, adapter) = retail_emerald();
        let header = GbaPlatformAdapter::new()
            .probe_header(&rom)
            .expect("probe ROM");

        let matched = adapter.match_rom(&header, &rom);
        assert!(matched.is_matched(), "{matched:?}");

        let calvin = adapter
            .read_entity(&rom, "trainers", &EntityId::from("318"))
            .expect("read trainer 318");
        assert_eq!(
            calvin.fields.get("trainer_name"),
            Some(&FieldValue::Text("CALVIN".into()))
        );
        assert_eq!(calvin.fields.get("party_0_lvl"), Some(&FieldValue::U8(5)));

        let name_of = |list: &str, value: u32| {
            let names = adapter.name_list(&rom, list).expect("read name list");
            names.into_iter().find(|n| n.value == value).map(|n| n.name)
        };
        for (list, count) in [("trainer_classes", 66), ("species", 412)] {
            assert_eq!(adapter.name_list(&rom, list).expect(list).len(), count);
        }
        assert_eq!(name_of("trainer_classes", 2).as_deref(), Some("Hiker"));
        assert_eq!(
            name_of("trainer_classes", 12).as_deref(),
            Some("Black Belt")
        );
        assert_eq!(name_of("species", 74).as_deref(), Some("Geodude"));

        let sawyer = adapter
            .view_entity(&rom, "trainers", &EntityId::from("1"))
            .expect("view trainer 1");
        let outcome = sawyer.outcome.expect("outcome");
        assert_eq!(outcome.main.title.text, "HIKER SAWYER");
        let members: Vec<_> = outcome
            .members
            .iter()
            .map(|m| (m.title.text.as_str(), m.details[0].text.as_str()))
            .collect();
        assert_eq!(members, [("Geodude", "Lv 21")]);

        let mut fighter = sawyer.record.clone();
        fighter
            .fields
            .insert("trainer_class".into(), FieldValue::U8(12));
        let notes = adapter.notes(&rom, &sawyer.record, &fighter);
        let [note] = &notes[..] else {
            panic!("expected one note, got {notes:?}");
        };
        assert_eq!(note.text, "Still the Hiker picture.");
        let offer = note.offer.as_ref().expect("offer");
        assert_eq!(
            (offer.label.as_str(), &offer.value),
            ("Use Black Belt", &FieldValue::U8(11))
        );

        // 64 Battle Pyramid characters name trainer 494 as a placeholder; one real battle uses it.
        let events = adapter
            .list_entities(&rom, "map_events")
            .expect("list events");
        let battle_of = |event: &EntitySummary| {
            let event = adapter.read_entity(&rom, "map_events", &event.id);
            match event.expect("read event").fields.get("linked_trainer") {
                Some(FieldValue::EntityRef(id)) => format!("(trainer {id})"),
                _ => String::new(),
            }
        };
        let battles: Vec<String> = events.iter().map(battle_of).collect();
        let linked = |text: &str| battles.iter().filter(|b| b.contains(text)).count();
        assert_eq!((events.len(), linked("(trainer ")), (2941, 513));
        assert_eq!(linked("(trainer 494)"), 1);
    }

    #[test]
    fn matches_rom_and_cartridge_descendant_provenance() {
        let (base, adapter) = synthetic_emerald_fixture();
        let platform = GbaPlatformAdapter::new();
        let header = platform.probe_header(&base).expect("probe base");

        let matched = adapter.match_rom(&header, &base);
        match matched {
            ProfileMatch::Matched {
                profile_id,
                capabilities,
                ..
            } => {
                assert_eq!(profile_id, "synthetic-emerald");
                assert!(capabilities
                    .iter()
                    .any(|c| c.kind == CapabilityKind::EntityRead && c.available));
                assert!(capabilities
                    .iter()
                    .any(|c| c.kind == CapabilityKind::EntityEdit && c.available));
            }
            other => panic!("expected Matched, got {other:?}"),
        }

        // After a committed rev 1 edit, head SHA-256 changes, but base provenance still matches.
        let mut rev1 = base.clone();
        rev1[0x0800 + 2] = 25;
        let rev1_header = platform.probe_header(&rev1).expect("probe rev1");
        assert_ne!(rev1_header.sha256, header.sha256);
        assert!(!adapter.match_rom(&rev1_header, &rev1).is_matched());
        assert!(adapter
            .match_rom_with_base(
                &rev1_header,
                &rev1,
                Some(BaseProvenance {
                    sha256: &header.sha256,
                    rom: &base,
                }),
            )
            .is_matched());
    }

    #[test]
    fn another_game_is_one_cartridge_does_not_know() {
        let (_, adapter) = synthetic_emerald_fixture();
        let rom = crate::homebrew_fixture::build_homebrew_rom();
        let header = GbaPlatformAdapter::new().probe_header(&rom).expect("probe");
        assert_eq!(
            adapter.match_rom(&header, &rom),
            ProfileMatch::DowngradedToLayer1 {
                reason: "Cartridge doesn't know this game yet".into()
            }
        );
    }

    #[test]
    fn says_what_to_do_when_a_known_game_no_longer_matches() {
        let (base, mut adapter) = synthetic_emerald_fixture();
        let platform = GbaPlatformAdapter::new();
        let sha = platform.probe_header(&base).expect("probe").sha256;
        let why = |adapter: &Gen3Adapter, rom: &[u8], base: &[u8], sha: &str| {
            let header = platform.probe_header(rom).expect("probe");
            let base = Some(BaseProvenance {
                sha256: sha,
                rom: base,
            });
            match adapter.match_rom_with_base(&header, rom, base) {
                ProfileMatch::DowngradedToLayer1 { reason } => reason,
                ProfileMatch::Matched { .. } => panic!("should not match"),
            }
        };

        // An edit broke it, whichever check notices.
        let mut longer = base.clone();
        longer.push(0);
        let mut renamed = base.clone();
        renamed[0xAC] = b'X';
        renamed[0xBD] = crate::homebrew_fixture::compute_header_checksum(&renamed);
        for edited in [&longer, &renamed] {
            let reason = why(&adapter, edited, &base, &sha);
            assert!(reason.starts_with("A change moved something"), "{reason}");
        }
        // Another version was the starting point, so going back wouldn't help.
        let reason = why(&adapter, &longer, &longer, &"0".repeat(64));
        assert!(
            reason.starts_with("Cartridge knows a different version of"),
            "{reason}"
        );

        // Nothing was changed, so there is no earlier version to go back to.
        let mut original = base.clone();
        original[0x0400] = 0xFF;
        let sha = platform.probe_header(&original).expect("probe").sha256;
        adapter.profile.base_sha256.clone_from(&sha);
        assert_eq!(
            why(&adapter, &original, &original, &sha),
            format!(
                "Cartridge can't read the records in this copy of {}",
                adapter.profile.title
            )
        );
    }

    #[test]
    fn fails_closed_on_signature_sha_or_party_ptr_corruption() {
        let (base, adapter) = synthetic_emerald_fixture();
        let platform = GbaPlatformAdapter::new();
        let base_sha = platform.probe_header(&base).expect("probe").sha256;

        let base_prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base,
        };

        let refused = |reason: &str| ProfileMatch::DowngradedToLayer1 {
            reason: reason.replace("{}", &adapter.profile.title),
        };
        let moved = refused("A change moved something Cartridge needs to read this game's records. Go back to an earlier version to see them again");
        let other_version = refused("Cartridge knows a different version of {}. Start a project from that version to see its records");

        // Corrupt a signature byte -> downgraded even with valid base provenance.
        let mut bad_sig = base.clone();
        bad_sig[0x0400] = 0xFF;
        let h_sig = platform.probe_header(&bad_sig).expect("probe");
        assert_eq!(
            adapter.match_rom_with_base(&h_sig, &bad_sig, Some(base_prov)),
            moved
        );

        // Wrong base SHA-256 -> downgraded.
        assert_eq!(
            adapter.match_rom_with_base(
                &h_sig,
                &base,
                Some(BaseProvenance {
                    sha256: &"0".repeat(64),
                    rom: &base,
                }),
            ),
            other_version
        );

        // Corrupt party_ptr outside ROM bounds -> downgraded.
        let mut bad_ptr = base.clone();
        let t1 = 0x0400 + 40;
        bad_ptr[t1 + 36..t1 + 40].copy_from_slice(&(GBA_ROM_BASE_ADDR + 0x2000).to_le_bytes());
        let h_ptr = platform.probe_header(&bad_ptr).expect("probe");
        assert_eq!(
            adapter.match_rom_with_base(&h_ptr, &bad_ptr, Some(base_prov)),
            moved
        );

        // Repointing trainer 1's party_ptr to another valid in-bounds party (trainer 2 at 0x0900)
        // on a descendant ROM must fail closed against the verified base layout, including in stage_edit.
        let mut repointed = base.clone();
        repointed[t1 + 36..t1 + 40].copy_from_slice(&(GBA_ROM_BASE_ADDR + 0x0900).to_le_bytes());
        let h_repointed = platform.probe_header(&repointed).expect("probe");
        assert_eq!(
            adapter.match_rom_with_base(&h_repointed, &repointed, Some(base_prov)),
            moved
        );
        let stage_edit = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([("party_0_lvl".into(), FieldValue::U8(42))]),
        };
        assert!(matches!(
            adapter.apply_stage(&repointed, &stage_edit),
            Err(AdapterError::DowngradedToLayer1(_))
        ));
        assert!(matches!(
            adapter.apply_stage_with_base(&repointed, &stage_edit, Some(base_prov)),
            Err(AdapterError::DowngradedToLayer1(_))
        ));

        // A valid rev 1 descendant stages cleanly with base provenance, but not without it.
        let mut rev1 = base.clone();
        rev1[0x0800 + 2] = 25;
        assert!(matches!(
            adapter.apply_stage(&rev1, &stage_edit),
            Err(AdapterError::DowngradedToLayer1(_))
        ));
        assert!(adapter
            .apply_stage_with_base(&rev1, &stage_edit, Some(base_prov))
            .is_ok());
    }

    #[test]
    fn reads_and_stages_trainer_and_party_fields_with_bounds_checks() {
        let (base, adapter) = synthetic_emerald_fixture();

        let list = adapter.list_entities(&base, "trainers").expect("list");
        assert_eq!(list.len(), 3);
        assert_eq!(list[1].id, EntityId::from("1"));
        assert_eq!(list[1].label, "MAY");
        assert_eq!(list[2].label, "STEVEN");

        let may = adapter
            .read_entity(&base, "trainers", &EntityId::from("1"))
            .expect("read MAY");
        assert_eq!(
            may.fields.get("trainer_name"),
            Some(&FieldValue::Text("MAY".into()))
        );
        assert_eq!(may.fields.get("party_0_lvl"), Some(&FieldValue::U8(15)));
        assert_eq!(
            may.fields.get("party_0_species"),
            Some(&FieldValue::U16(277))
        );
        assert_eq!(may.fields.get("party_1_lvl"), Some(&FieldValue::U8(17)));
        assert_eq!(
            may.fields.get("party_1_species"),
            Some(&FieldValue::U16(280))
        );
        assert!(!may.fields.contains_key("party_2_lvl"));

        let steven = adapter
            .read_entity(&base, "trainers", &EntityId::from("2"))
            .expect("read STEVEN");
        assert_eq!(steven.fields.get("party_0_lvl"), Some(&FieldValue::U8(77)));
        assert_eq!(
            steven.fields.get("party_0_species"),
            Some(&FieldValue::U16(376))
        );

        // Stage valid trainer + party edit.
        let edit = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([
                ("trainer_name".into(), FieldValue::Text("ROXANNE".into())),
                ("party_0_lvl".into(), FieldValue::U8(24)),
                ("party_1_species".into(), FieldValue::U16(252)),
            ]),
        };
        let patches = adapter.apply_stage(&base, &edit).expect("stage edit");
        let mut modified = base.clone();
        for patch in &patches {
            modified[patch.offset..patch.offset + patch.bytes.len()].copy_from_slice(&patch.bytes);
        }
        let after = adapter
            .read_entity(&modified, "trainers", &EntityId::from("1"))
            .expect("read after write");
        assert_eq!(
            after.fields.get("trainer_name"),
            Some(&FieldValue::Text("ROXANNE".into()))
        );
        assert_eq!(after.fields.get("party_0_lvl"), Some(&FieldValue::U8(24)));
        assert_eq!(
            after.fields.get("party_1_species"),
            Some(&FieldValue::U16(252))
        );

        // Reject out-of-range party_size (0 and 7), over-length text, readonly party_ptr, and out-of-range party slot.
        for bad_size in [0u8, 7u8] {
            let err = adapter
                .apply_stage(
                    &base,
                    &StagedEdit {
                        schema_id: "trainers".into(),
                        id: EntityId::from("1"),
                        changes: BTreeMap::from([("party_size".into(), FieldValue::U8(bad_size))]),
                    },
                )
                .expect_err("bad party_size must fail");
            assert!(matches!(err, AdapterError::ConstraintViolation { .. }));
        }
        let too_long = adapter
            .apply_stage(
                &base,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("1"),
                    changes: BTreeMap::from([(
                        "trainer_name".into(),
                        FieldValue::Text("ABCDEFGHIJKL".into()),
                    )]),
                },
            )
            .expect_err("over-length name must fail");
        assert!(matches!(too_long, AdapterError::ConstraintViolation { .. }));

        let bad_slot = adapter
            .apply_stage(
                &base,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("1"),
                    changes: BTreeMap::from([("party_2_lvl".into(), FieldValue::U8(50))]),
                },
            )
            .expect_err("slot >= party_size must fail");
        assert!(matches!(bad_slot, AdapterError::ConstraintViolation { .. }));

        // A padded slot would let one edit name the same byte twice.
        let padded_slot = adapter
            .apply_stage(
                &base,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("1"),
                    changes: BTreeMap::from([("party_00_lvl".into(), FieldValue::U8(50))]),
                },
            )
            .expect_err("non-canonical slot must fail");
        assert!(matches!(padded_slot, AdapterError::UnknownField { .. }));

        let readonly_ptr = adapter
            .apply_stage(
                &base,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("1"),
                    changes: BTreeMap::from([(
                        "party_ptr".into(),
                        FieldValue::Pointer(GBA_ROM_BASE_ADDR + 0x0900),
                    )]),
                },
            )
            .expect_err("readonly party_ptr must fail");
        assert!(matches!(
            readonly_ptr,
            AdapterError::ConstraintViolation { .. }
        ));

        // Growing party_size beyond allocated in-place slots fails closed (no repointing).
        let grow_err = adapter
            .apply_stage(
                &base,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("1"),
                    changes: BTreeMap::from([("party_size".into(), FieldValue::U8(3))]),
                },
            )
            .expect_err("growing party_size without repointing must fail");
        assert!(matches!(grow_err, AdapterError::ConstraintViolation { .. }));

        // Editing a field covered by an immutable signature (trainer 0 sentinel) must fail closed.
        let sig_err = adapter
            .apply_stage(
                &base,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("0"),
                    changes: BTreeMap::from([("trainer_class".into(), FieldValue::U8(0x01))]),
                },
            )
            .expect_err("editing signature-covered sentinel field must fail");
        assert!(matches!(sig_err, AdapterError::ConstraintViolation { .. }));

        // Corrupting party_ptr to point into GBA header (0x00..0xC0) fails closed.
        let mut hdr_ptr_rom = base.clone();
        let t1 = 0x0400 + 40;
        hdr_ptr_rom[t1 + 36..t1 + 40].copy_from_slice(&(GBA_ROM_BASE_ADDR + 0xA0).to_le_bytes());
        let h = GbaPlatformAdapter::new()
            .probe_header(&hdr_ptr_rom)
            .expect("probe");
        let base_sha = GbaPlatformAdapter::new()
            .probe_header(&base)
            .expect("probe")
            .sha256;
        assert!(matches!(
            adapter.match_rom_with_base(
                &h,
                &hdr_ptr_rom,
                Some(BaseProvenance {
                    sha256: &base_sha,
                    rom: &base,
                }),
            ),
            ProfileMatch::DowngradedToLayer1 { .. }
        ));
    }

    /// Trainer 1 with music 11 and gender 1 packed into byte 2.
    struct PackedByte {
        base: Vec<u8>,
        rom: Vec<u8>,
        sha256: String,
        adapter: Gen3Adapter,
    }

    impl PackedByte {
        const OFFSET: usize = 0x0400 + 40 + 2;

        fn new() -> Self {
            let (base, adapter) = synthetic_emerald_fixture();
            let sha256 = GbaPlatformAdapter::new()
                .probe_header(&base)
                .expect("probe")
                .sha256;
            let mut rom = base.clone();
            rom[Self::OFFSET] = 0x8B;
            Self {
                base,
                rom,
                sha256,
                adapter,
            }
        }

        fn stage(&self, changes: &[(&str, u8)]) -> Result<Vec<BytePatch>, AdapterError> {
            let edit = StagedEdit {
                schema_id: "trainers".into(),
                id: EntityId::from("1"),
                changes: changes
                    .iter()
                    .map(|(name, value)| ((*name).to_owned(), FieldValue::U8(*value)))
                    .collect(),
            };
            let base = BaseProvenance {
                sha256: &self.sha256,
                rom: &self.base,
            };
            self.adapter
                .apply_stage_with_base(&self.rom, &edit, Some(base))
        }

        fn patch(byte: u8) -> Vec<BytePatch> {
            vec![BytePatch {
                offset: Self::OFFSET,
                bytes: vec![byte],
            }]
        }
    }

    #[test]
    fn staging_edits_separately_checks_the_rom_once() {
        let t = PackedByte::new();
        let base = BaseProvenance {
            sha256: &t.sha256,
            rom: &t.base,
        };
        let edit = |id: &str, level: u8| StagedEdit {
            schema_id: "trainers".into(),
            id: id.into(),
            changes: BTreeMap::from([("party_0_lvl".into(), FieldValue::U8(level))]),
        };
        for edits in [vec![], vec![edit("1", 40), edit("2", 0), edit("2", 41)]] {
            ROM_VERIFICATIONS.set(0);
            let staged = t.adapter.stage_each_with_base(&t.rom, &edits, Some(base));
            let worked: Vec<bool> = staged
                .expect("verified")
                .iter()
                .map(Result::is_ok)
                .collect();
            assert_eq!(ROM_VERIFICATIONS.get(), 1);
            assert_eq!(worked, [true, false, true][..edits.len()]);
        }
        // Even with nothing to stage, a ROM that isn't this game is refused.
        let refused = t.adapter.stage_each_with_base(&[0; 16], &[], Some(base));
        assert!(matches!(refused, Err(AdapterError::DowngradedToLayer1(_))));
    }

    #[test]
    fn music_and_gender_read_as_separate_values() {
        let t = PackedByte::new();
        let may = t
            .adapter
            .read_entity(&t.rom, "trainers", &EntityId::from("1"))
            .expect("read MAY");
        let value = |name: &str| may.fields.get(name).cloned();
        assert_eq!(value("encounter_music"), Some(FieldValue::U8(11)));
        assert_eq!(value("gender"), Some(FieldValue::U8(1)));
        assert_eq!(value("encounter_music_gender"), Some(FieldValue::U8(0x8B)));
    }

    #[test]
    fn changing_music_keeps_gender_and_the_reverse() {
        let t = PackedByte::new();
        let music = t.stage(&[("encounter_music", 4)]).expect("music");
        assert_eq!(music, PackedByte::patch(0x84));
        let gender = t.stage(&[("gender", 0)]).expect("gender");
        assert_eq!(gender, PackedByte::patch(0x0B));
    }

    #[test]
    fn changing_both_makes_one_patch() {
        let t = PackedByte::new();
        let both = t
            .stage(&[("encounter_music", 4), ("gender", 0)])
            .expect("both");
        assert_eq!(both, PackedByte::patch(0x04));
    }

    #[test]
    fn the_whole_byte_can_no_longer_be_edited() {
        let t = PackedByte::new();
        let err = t
            .stage(&[("encounter_music_gender", 4)])
            .expect_err("whole byte is read-only");
        assert!(matches!(err, AdapterError::ConstraintViolation { .. }));
    }

    #[test]
    fn a_value_too_wide_for_its_bits_is_refused() {
        let t = PackedByte::new();
        let err = t.stage(&[("gender", 2)]).expect_err("gender is one bit");
        assert!(matches!(err, AdapterError::ConstraintViolation { .. }));
    }

    #[test]
    fn overlapping_fields_need_separate_bits_or_a_readonly_whole() {
        let (_, adapter) = synthetic_emerald_fixture();
        let (editable, readonly) = (false, true);
        let at_offset_2 = |parts: &[(bool, Option<(u8, u8)>)]| {
            let mut profile = adapter.profile().clone();
            let table = profile.tables.records.get_mut("trainers").expect("table");
            let plain = table
                .fields
                .iter()
                .find(|f| f.name == "trainer_pic")
                .expect("plain u8")
                .clone();
            table.fields.retain(|f| f.offset != 2);
            for (i, &(readonly, bits)) in parts.iter().enumerate() {
                let mut field = plain.clone();
                field.name = format!("part_{i}");
                field.offset = 2;
                field.readonly = readonly;
                field.bits = bits;
                table.fields.push(field);
            }
            Gen3Adapter::from_profile(profile).map(|_| ())
        };
        let (low, top) = ((editable, Some((0, 7))), (editable, Some((7, 1))));
        assert!(at_offset_2(&[(editable, None), (editable, None)]).is_err());
        assert!(at_offset_2(&[(readonly, None), (editable, None)]).is_ok());
        assert!(at_offset_2(&[low, (editable, Some((6, 2)))]).is_err());
        assert!(at_offset_2(&[(editable, None), low, top]).is_err());
        assert!(at_offset_2(&[(readonly, None), low, top]).is_ok());
    }

    #[test]
    fn a_part_must_fit_one_byte_and_is_bounded_by_its_bits() {
        let (_, adapter) = synthetic_emerald_fixture();
        let with_bits = |name: &str, bits: (u8, u8)| {
            let mut profile = adapter.profile().clone();
            let table = profile.tables.records.get_mut("trainers").expect("table");
            let field = table.fields.iter_mut().find(|f| f.name == name);
            field.expect("field").bits = Some(bits);
            Gen3Adapter::from_profile(profile)
        };
        for bits in [(0, 0), (8, 1), (4, 5), (255, 255)] {
            assert!(with_bits("trainer_pic", bits).is_err(), "{bits:?}");
        }
        assert!(with_bits("trainer_name", (0, 1)).is_err());

        // With no `max` of its own, a part stops at what its bits hold.
        let nibble = with_bits("trainer_pic", (4, 4)).expect("a part");
        let field = |f: &&ProfileField| f.name == "trainer_pic";
        let profile = &nibble.profile().tables.records["trainers"];
        let pic = profile.fields.iter().find(field).expect("field");
        assert!(encode_part(pic, &FieldValue::U8(16), 0).is_err());
        assert_eq!(
            encode_part(pic, &FieldValue::U8(15), 0x0A).expect("fits"),
            0xFA
        );
        let schema = &nibble.schemas()[0];
        let pic = schema.fields.iter().find(|f| f.name == "trainer_pic");
        assert_eq!(pic.expect("schema field").constraints.max, Some(15));
    }

    #[test]
    fn labels_are_short_and_never_repeat_their_group() {
        let adapter = Gen3Adapter::builtin_emerald().expect("load builtin emerald");
        let schema = adapter.schemas().iter().find(|s| s.id == "trainers");
        for field in &schema.expect("trainers").fields {
            let shown = field.display.short_label.as_ref();
            let shown = shown.unwrap_or(&field.label).to_lowercase();
            for label in [&field.label.to_lowercase(), &shown] {
                let words = label.split(' ').count();
                assert!((1..=3).contains(&words), "{label}");
            }
            let group = field.display.group.as_deref().unwrap_or("Trainer");
            let group = group.to_lowercase();
            assert!(!shown.contains(&group), "'{shown}' repeats '{group}'");
        }
    }

    /// The game reads past its tables when a number has no name.
    #[test]
    fn every_named_number_stops_at_its_lists_last_entry() {
        let adapter = Gen3Adapter::builtin_emerald().expect("load builtin emerald");
        let fields = adapter.schemas().iter().flat_map(|s| &s.fields);
        let named: Vec<_> = fields
            .filter_map(|f| Some((f, f.display.names.as_ref()?)))
            .collect();
        assert_eq!(named.len(), 11);
        for (field, list) in named {
            let list = &adapter.profile().name_lists[list];
            let in_game = list.table.as_ref().map(|table| table.count);
            let count = in_game.or(list.labels.as_ref().map(Vec::len));
            let last = count.and_then(|count| i64::try_from(count - 1).ok());
            assert_eq!(field.constraints.max, last, "{}", field.name);
        }
    }

    #[test]
    fn trainer_values_say_how_to_show_them() {
        let adapter = Gen3Adapter::builtin_emerald().expect("load builtin emerald");
        let schema = adapter.schemas().iter().find(|s| s.id == "trainers");
        let shown: Vec<_> = schema
            .expect("trainers")
            .fields
            .iter()
            .filter(|f| !f.display.technical && f.display.member.unwrap_or(0) == 0)
            .map(|f| {
                let d = &f.display;
                (
                    f.name.as_str(),
                    d.short_label.as_deref(),
                    d.group.as_deref().unwrap_or(""),
                    d.names.as_deref(),
                )
            })
            .collect();
        let battle = "In battle";
        let spotted = "When they spot you";
        assert_eq!(
            shown,
            [
                ("trainer_name", None, battle, None),
                ("trainer_class", None, battle, Some("trainer_classes")),
                ("trainer_pic", None, battle, Some("trainer_pictures")),
                (
                    "encounter_music",
                    Some("Music"),
                    spotted,
                    Some("encounter_music")
                ),
                ("gender", None, spotted, Some("gender")),
                ("party_size", Some("Size"), "Party", None),
                ("party_0_species", Some("Species"), "Party", Some("species")),
                ("party_0_lvl", Some("Level"), "Party", None),
            ]
        );
        let technical: Vec<_> = schema
            .expect("trainers")
            .fields
            .iter()
            .filter(|f| f.display.technical)
            .map(|f| f.name.as_str())
            .collect();
        assert_eq!(
            technical,
            ["party_flags", "encounter_music_gender", "party_ptr"]
        );
    }
}
