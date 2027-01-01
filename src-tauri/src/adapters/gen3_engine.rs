use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};
use std::ops::Range;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::adapters::gba_platform::{
    validate_free_space_no_overlaps, validate_free_space_ranges, AllocationSession, FreeSpaceRange,
    DEFAULT_FREE_SPACE_ALIGN,
};
use crate::adapters::gen3::derived::{
    declared_name_count, derive_bitset_divisions, validate_bitset_divisions, validate_derived,
    BitsetDivisionConfig, DerivedReader, LearnsetsReader, TableDerivedConfig,
};
use crate::adapters::gen3::event_edit::{
    shifted_door, split_lists, EventChange, EventEditor, SharedMaps,
};
use crate::adapters::gen3::event_lists::{
    live_event_space, problem, script_id, sharing_block, verify_event_lists, why_not_as_bytes,
    EventSpace, MAP_SCRIPTS,
};
use crate::adapters::gen3::event_records::{
    added_schemas, is_in_place, list_events, list_scripts, list_sprites, lock_shared, open_people,
    parse_sprite, read_event, read_script, script_ref, EventKind, LinkNames, CANT_MOVE_MAPS,
};
use crate::adapters::gen3::events::{
    list_map_events, parse_map_event_id, read_map_event, validate_map_configs, verify_map_groups,
    MapEventsConfig,
};
use crate::adapters::gen3::field_codec::{
    validate_writable_overlaps, FieldSpecRef, ProfileBitFlag,
};
use crate::adapters::gen3::locate::{locate_events, locate_map_fields, locate_record_fields};
use crate::adapters::gen3::map::{list_maps, map_schema, parse_map_id, read_map, MapTableConfig};
use crate::adapters::gen3::map_look::{map_look, People};
use crate::adapters::gen3::map_names::MapNames;
use crate::adapters::gen3::map_people::{
    last_look, map_events_schema, person_limits, stage_person, Fighters, MapPeople,
};
use crate::adapters::gen3::members::{
    build_member_fields, build_member_schema, count_member_ptrs, member_availability,
    member_capabilities, parse_member_field_name, resolve_members, validate_members, MembersConfig,
    ResolvedMembers,
};
use crate::adapters::gen3::names::{list_names, validate_name_lists, NameListConfig, NameReader};
use crate::adapters::gen3::outcome::{
    member_limits, notes, outcome, records_in_use, validate_outcome, FieldNames, FieldPictures,
    NoteConfig, OutcomeConfig,
};
use crate::adapters::gen3::pictures::{validate_picture_sets, PictureReader, PictureSetConfig};
use crate::adapters::gen3::reverse_usage::{
    derive_related_records, validate_related_records, validate_used_by, RelatedRecordConfig,
    ReverseUsageReader, UsedByConfig,
};
use crate::adapters::gen3::script_actors::{warn_of_other_maps, with_numbers};
use crate::adapters::gen3::shape_check::{
    check_table_shape, validate_shape_check, TableShapeCheck,
};
use crate::adapters::gen3::sprite_import::{
    live_picture_free_space_spans, plan_sprite_import, verify_picture_free_space_integrity,
};
pub use crate::adapters::gen3::sprite_import::{SpriteImportError, SpriteImportPlan};
use crate::adapters::gen3::upgrades::{
    build_member_buffer, finalize_member_buffer, parse_order_request, parse_upgrade_request,
};
use crate::adapters::gen3_script::{compile_script, gen3_script_verbs, Gen3ScriptConfig};
use crate::sdk::{
    AdapterError, AssetSpec, AuthoringDiagnostic, AuthoringMutation, BaseProvenance, BytePatch,
    CapabilityDescriptor, CapabilityKind, DiagnosticSeverity, EntityId, EntityRecord, EntitySchema,
    EntitySummary, FieldAvailability, FieldConstraints, FieldDescriptor, FieldDisplay,
    FieldLocation, FieldValue, GameAdapter, MapLook, NameEntry, OutcomeNote, Picture, ProfileMatch,
    RecordView, RomHeader, ScriptProgram, ScriptVerbDescriptor, StagedAuthoring, StagedEdit,
    UNKNOWN_GAME,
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
    #[serde(default)]
    pub free_space: Vec<FreeSpaceRange>,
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
    #[serde(default)]
    pub label_name_list: Option<String>,
    pub fields: Vec<ProfileField>,
    pub members: Option<MembersConfig>,
    pub derived: Option<TableDerivedConfig>,
    #[serde(default)]
    pub bitset_divisions: Vec<BitsetDivisionConfig>,
    pub shape_check: Option<TableShapeCheck>,
    pub outcome: Option<OutcomeConfig>,
    #[serde(default)]
    pub notes: Vec<NoteConfig>,
    #[serde(default)]
    pub used_by: Vec<UsedByConfig>,
    #[serde(default)]
    pub related_records: Vec<RelatedRecordConfig>,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProfileFieldKind {
    U8,
    U16,
    U32,
    I8,
    I16,
    I32,
    Bool,
    Gen3Text,
    GbaPtr,
    ScaledInt,
    Bitset,
    List,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileField {
    pub name: String,
    pub label: String,
    pub kind: ProfileFieldKind,
    pub offset: usize,
    #[serde(default)]
    pub length: usize,
    /// First bit and width, for a value stored in part of an 8-, 16-, or 32-bit word.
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
    /// Target schema id for cross-record links.
    pub link_schema: Option<String>,
    #[serde(default)]
    pub technical: bool,
    #[serde(default)]
    pub raw_max: Option<u32>,
    #[serde(default)]
    pub display_max: Option<u32>,
    #[serde(default)]
    pub flags: Vec<ProfileBitFlag>,
    #[serde(default)]
    pub min_selected: Option<u8>,
    #[serde(default)]
    pub max_selected: Option<u8>,
    #[serde(default)]
    pub item_kind: Option<ProfileFieldKind>,
    #[serde(default)]
    pub item_length: Option<usize>,
    #[serde(default)]
    pub min_len: Option<usize>,
    #[serde(default)]
    pub max_len: Option<usize>,
    #[serde(default)]
    pub item_min: Option<i64>,
    #[serde(default)]
    pub item_max: Option<i64>,
    #[serde(default)]
    pub empty_value: Option<i64>,
    #[serde(default)]
    pub gapless: bool,
    #[serde(default)]
    pub unique: bool,
}

impl ProfileField {
    pub(crate) fn spec(&self) -> FieldSpecRef<'_> {
        FieldSpecRef {
            name: &self.name,
            kind: self.kind,
            length: self.length,
            bits: self.bits,
            min: self.min,
            max: self.max,
            readonly: self.readonly,
            raw_max: self.raw_max,
            display_max: self.display_max,
            flags: &self.flags,
            min_selected: self.min_selected,
            max_selected: self.max_selected,
            item_kind: self.item_kind,
            item_length: self.item_length,
            min_len: self.min_len,
            max_len: self.max_len,
            item_min: self.item_min,
            item_max: self.item_max,
            empty_value: self.empty_value,
            gapless: self.gapless,
            unique: self.unique,
        }
    }

    pub(crate) fn effective_length(&self) -> usize {
        self.spec().effective_length().unwrap_or(self.length)
    }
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

#[derive(Clone, Copy)]
enum AddedKind {
    Event(EventKind),
    Script,
    Sprite,
}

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

    fn table_enabled(&self, rom: &[u8], table_id: &str) -> bool {
        let Some(table) = self.profile.tables.records.get(table_id) else {
            return true;
        };
        let Some(check) = table.shape_check.as_ref() else {
            return true;
        };
        check_table_shape(rom, table_id, table, check, &self.profile.name_lists).is_ok()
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

    /// Whether things can be added to maps, which takes free space to put them in.
    fn can_author_maps(&self) -> bool {
        self.map_events_ctx().is_ok() && !self.profile.free_space.is_empty()
    }

    fn shared_maps<'a>(&'a self, rom: &'a [u8]) -> Option<SharedMaps<'a>> {
        let maps = self.maps_cfg().ok()?;
        SharedMaps::open(rom, maps, self.map_names(rom, maps)).ok()
    }

    fn last_look(&self) -> Option<u8> {
        let people = self.profile.tables.map_events.as_ref()?;
        last_look(people, &self.profile.picture_sets)
    }

    /// The kinds of record that only a game with room to add things has.
    fn added_kind(&self, schema_id: &str) -> Option<AddedKind> {
        if !self.can_author_maps() {
            return None;
        }
        let people = self.profile.tables.map_events.as_ref()?;
        match EventKind::of(schema_id) {
            Some(EventKind::Person) => None,
            Some(kind) => Some(AddedKind::Event(kind)),
            None if schema_id == MAP_SCRIPTS => Some(AddedKind::Script),
            None if people.sprite_picture.as_deref() == Some(schema_id) => Some(AddedKind::Sprite),
            None => None,
        }
    }

    fn list_added(&self, rom: &[u8], kind: AddedKind) -> Result<Vec<EntitySummary>, AdapterError> {
        let (maps, people, _) = self.map_events_ctx()?;
        let names = || self.map_names(rom, maps);
        match kind {
            AddedKind::Event(kind) => list_events(rom, maps, &names(), kind),
            AddedKind::Script => list_scripts(rom, maps, &names()),
            AddedKind::Sprite => {
                let list = people.sprite_names.as_ref();
                let list = list.and_then(|id| self.profile.name_lists.get(id));
                let list = list.and_then(|list| NameReader::open(rom, list).ok());
                let last = self.last_look();
                Ok(last.map_or_else(Vec::new, |last| list_sprites(last, list.as_ref())))
            }
        }
    }

    fn read_added(
        &self,
        rom: &[u8],
        kind: AddedKind,
        schema_id: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError> {
        let maps = self.maps_cfg()?;
        match kind {
            AddedKind::Event(kind) => read_event(rom, maps, kind, id),
            AddedKind::Script => read_script(rom, maps, &self.map_names(rom, maps), id),
            AddedKind::Sprite => {
                let last = self.last_look();
                let look = last.and_then(|last| parse_sprite(id.as_str(), last));
                let look = look.ok_or_else(|| AdapterError::UnknownEntity {
                    schema_id: schema_id.to_owned(),
                    id: id.clone(),
                })?;
                Ok(EntityRecord {
                    schema_id: schema_id.to_owned(),
                    id: id.clone(),
                    fields: BTreeMap::from([("look".into(), FieldValue::U8(look))]),
                })
            }
        }
    }

    fn read_person(&self, rom: &[u8], id: &EntityId) -> Result<EntityRecord, AdapterError> {
        let (maps, events, count) = self.map_events_ctx()?;
        let mut person = read_map_event(rom, maps, events, count, id)?;
        if !self.can_author_maps() {
            return Ok(person);
        }
        if let Some(FieldValue::Text(map)) = person.fields.get("map_id") {
            let map = FieldValue::EntityRef(map.clone());
            person.fields.insert("map_id".into(), map);
        }
        if let (Some(FieldValue::U8(look)), true) =
            (person.fields.get("graphics_id"), self.last_look().is_some())
        {
            let sprite = FieldValue::EntityRef(look.to_string());
            person.fields.insert("sprite".into(), sprite);
        }
        if let Some(&FieldValue::Pointer(ptr)) = person.fields.get("script_ptr") {
            let script = script_ref(rom, ptr).map(|script| ("script".into(), script));
            person.fields.extend(script);
        }
        Ok(person)
    }

    /// Callers must have passed `verify_rom_bytes` for this ROM first.
    fn plan_event(
        &self,
        rom: &[u8],
        base: &[u8],
        kind: EventKind,
        change: &EventChange<'_>,
        session: &mut AllocationSession<'_>,
    ) -> Result<StagedAuthoring, AdapterError> {
        let (maps, cfg, _) = self.map_events_ctx()?;
        let editor = EventEditor {
            rom,
            base,
            maps,
            cfg,
            last_look: self.last_look(),
            free_space: &self.profile.free_space,
            names: self.map_names(rom, maps),
            blocked: self.blocked_free_space(rom, base),
        };
        let staged = editor.plan(kind, change, session)?;
        for patch in &staged.patches {
            reject_signature_overlap(&self.checks, "*", patch.offset, &patch.bytes)?;
        }
        Ok(staged)
    }

    fn plan_mutation(
        &self,
        rom: &[u8],
        mutation: &AuthoringMutation,
        base: Option<BaseProvenance<'_>>,
    ) -> Result<StagedAuthoring, AdapterError> {
        let schema_id = mutation.schema_id();
        let kind = EventKind::of(schema_id).filter(|_| self.can_author_maps());
        let change = match mutation {
            AuthoringMutation::Create {
                id: None, fields, ..
            } => EventChange::Add(fields),
            AuthoringMutation::Update { id, changes, .. } => EventChange::Set(id, changes),
            AuthoringMutation::Delete { id, .. } => EventChange::Remove(id),
            AuthoringMutation::Create { id: Some(_), .. } if kind.is_some() => {
                return Ok(StagedAuthoring {
                    resolved_id: String::new(),
                    patches: Vec::new(),
                    diagnostics: vec![problem(
                        "ENTITY_ID_NOT_ACCEPTED",
                        "/id",
                        "A new one gets its id from its place on the map".into(),
                        "Leave id out.",
                    )],
                });
            }
            _ => return Err(unsupported(mutation.required_capability(), schema_id)),
        };
        let Some(kind) = kind else {
            return Err(unsupported(mutation.required_capability(), schema_id));
        };
        self.verify_rom_bytes(rom, base)
            .map_err(AdapterError::DowngradedToLayer1)?;
        let base = base.map_or(rom, |base| base.rom);
        let mut session = self.seeded_session(base, rom);
        self.plan_event(rom, base, kind, &change, &mut session)
    }

    fn script_config(&self) -> Gen3ScriptConfig {
        let tables = &self.profile.tables;
        let last = |count: usize| u16::try_from(count.saturating_sub(1)).ok();
        let trainers = self.map_events_ctx().ok().and_then(|(_, _, n)| last(n));
        let species = tables.records.get("species").map(|table| table.count);
        let named = || self.profile.name_lists.get("species")?.table.as_ref();
        let species = species.or_else(|| named().map(|names| names.count));
        let mut config = Gen3ScriptConfig::default();
        config.max_trainer_id = trainers.unwrap_or(config.max_trainer_id);
        config.max_species_id = species.and_then(last).unwrap_or(config.max_species_id);
        config.bank_sizes = tables
            .maps
            .as_ref()
            .map_or_else(Vec::new, |maps| maps.bank_sizes.clone());
        config
    }

    fn map_names(&self, rom: &[u8], maps: &MapTableConfig) -> MapNames {
        let tables = &self.profile.tables;
        let people = tables.map_events.as_ref();
        let trainers = people.and_then(|p| tables.records.get(&p.linked_trainer_schema));
        MapNames::open(rom, maps, &self.profile.name_lists, trainers)
    }

    fn link_names(&self, rom: &[u8]) -> Option<LinkNames<'_>> {
        let (maps, cfg, _) = self.map_events_ctx().ok()?;
        let sprites = self.list_added(rom, AddedKind::Sprite).ok()?;
        LinkNames::open(rom, maps, cfg, self.map_names(rom, maps), sprites).ok()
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

    /// Reads the 16-color BGR555 palette for an existing sprite so callers can use `PreservePalette`.
    pub fn picture_palette(
        &self,
        rom: &[u8],
        set: &str,
        id: u32,
    ) -> Result<Vec<u16>, AdapterError> {
        let (set_name, config) = self
            .profile
            .picture_sets
            .get_key_value(set)
            .ok_or_else(|| AdapterError::UnknownPicture {
                set: set.to_owned(),
                id,
            })?;
        PictureReader::open(rom, set_name, config)?.palette_bgr555(id)
    }

    /// Stages a sprite/palette import with repointing and exact hardware-quantized RGBA preview.
    pub fn import_sprite(
        &self,
        rom: &[u8],
        set: &str,
        id: u32,
        spec: &AssetSpec,
        base: Option<BaseProvenance<'_>>,
    ) -> Result<SpriteImportPlan, SpriteImportError> {
        self.verify_rom_bytes(rom, base).map_err(|reason| {
            SpriteImportError::Adapter(AdapterError::DowngradedToLayer1(reason))
        })?;
        let Some((set_name, config)) = self.profile.picture_sets.get_key_value(set) else {
            return Err(SpriteImportError::Adapter(AdapterError::UnknownPicture {
                set: set.to_owned(),
                id,
            }));
        };
        let base_rom = base.map_or(rom, |prov| prov.rom);
        if let Some(blocked) = self.blocked_free_space(rom, base_rom) {
            return Err(SpriteImportError::Diagnostics(vec![blocked]));
        }
        let mut session = self.seeded_session(base_rom, rom);
        let plan = plan_sprite_import(
            rom,
            base_rom,
            set_name,
            config,
            &self.profile.picture_sets,
            id,
            spec,
            &self.profile.free_space,
            &mut session,
        )?;
        for patch in &plan.patches {
            reject_signature_overlap(&self.checks, set_name, patch.offset, &patch.bytes)?;
        }
        Ok(plan)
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
        let mut in_place_ptr_counts: BTreeMap<u32, usize> = BTreeMap::new();
        let mut collected = Vec::with_capacity(self.profile.tables.records.len());
        for (table_id, table) in &self.profile.tables.records {
            let disabled = table.shape_check.as_ref().is_some_and(|check| {
                check_table_shape(rom, table_id, table, check, &self.profile.name_lists).is_err()
            });
            let pairs = collect_table_integrity(
                rom,
                base_rom,
                table_id,
                table,
                &mut in_place_ptr_counts,
                disabled,
            )
            .map_err(|_| self.unreadable())?;
            collected.push((disabled, table_id.as_str(), table, pairs));
        }
        // Every moved table, so that no two can share bytes.
        let mut free_space_ledger = Vec::new();
        if let Some(base) = base_rom {
            // Seed ledger with resolvable repointed spans from shape-disabled tables first.
            for &(disabled, _, table, ref pairs) in &collected {
                if !disabled {
                    continue;
                }
                let Some(members) = table.members.as_ref() else {
                    continue;
                };
                for (_, current, orig) in pairs {
                    if current.ptr == orig.ptr {
                        continue;
                    }
                    if let Some(bytes) = current.total_bytes(members) {
                        if let Some(end) = current.offset.checked_add(bytes) {
                            free_space_ledger.push(current.offset..end);
                        }
                    }
                }
            }
            for (disabled, table_id, table, pairs) in collected {
                if disabled {
                    continue;
                }
                verify_table_integrity(
                    base,
                    table_id,
                    table,
                    pairs,
                    &self.profile.free_space,
                    &in_place_ptr_counts,
                    &mut free_space_ledger,
                )
                .map_err(|_| self.unreadable())?;
            }
            verify_picture_free_space_integrity(
                rom,
                base,
                &self.profile.picture_sets,
                &self.profile.free_space,
                &mut free_space_ledger,
            )
            .map_err(|_| self.unreadable())?;
        }
        if let Some(ref maps) = self.profile.tables.maps {
            verify_map_groups(rom, base_rom, maps).map_err(|_| self.unreadable())?;
            if let Some(base) = base_rom {
                let free_space = &self.profile.free_space;
                verify_event_lists(rom, base, maps, free_space, &mut free_space_ledger)
                    .map_err(|_| self.unreadable())?;
            }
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
        if !self.profile.picture_sets.is_empty() && !self.profile.free_space.is_empty() {
            capabilities.push(cap(CapabilityKind::AssetImport));
        }
        if self.can_author_maps() {
            capabilities.push(cap(CapabilityKind::EntityCreate));
            capabilities.push(cap(CapabilityKind::EntityDelete));
            capabilities.push(cap(CapabilityKind::ScriptEdit));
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

    fn schemas_for_rom(&self, rom: &[u8]) -> Vec<EntitySchema> {
        self.schemas
            .iter()
            .filter(|schema| self.table_enabled(rom, &schema.id))
            .cloned()
            .collect()
    }

    fn name_list(&self, rom: &[u8], list: &str) -> Result<Vec<NameEntry>, AdapterError> {
        let cfg = self
            .profile
            .name_lists
            .get(list)
            .ok_or_else(|| AdapterError::UnknownNameList(list.to_owned()))?;
        list_names(rom, cfg, &self.profile.name_lists)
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
        self.view_entity_with_base(rom, schema_id, id, None)
    }

    fn view_entities<'a>(
        &'a self,
        rom: &'a [u8],
        schema_id: &'a str,
        ids: &'a [EntityId],
    ) -> Box<dyn Iterator<Item = Result<RecordView, AdapterError>> + 'a> {
        self.view_entities_with_base(rom, schema_id, ids, None)
    }

    fn view_entity_with_base(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
        base: Option<BaseProvenance<'_>>,
    ) -> Result<RecordView, AdapterError> {
        if !self.table_enabled(rom, schema_id) {
            return Err(AdapterError::UnknownSchema(schema_id.to_owned()));
        }
        self.view_with_unchecked(rom, &self.field_links(rom, schema_id, base), schema_id, id)
    }

    fn view_entities_with_base<'a>(
        &'a self,
        rom: &'a [u8],
        schema_id: &'a str,
        ids: &'a [EntityId],
        base: Option<BaseProvenance<'a>>,
    ) -> Box<dyn Iterator<Item = Result<RecordView, AdapterError>> + 'a> {
        if !self.table_enabled(rom, schema_id) {
            return Box::new(
                ids.iter()
                    .map(move |_| Err(AdapterError::UnknownSchema(schema_id.to_owned()))),
            );
        }
        let links = self.field_links(rom, schema_id, base);
        Box::new(
            ids.iter()
                .map(move |id| self.view_with_unchecked(rom, &links, schema_id, id)),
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
        let mut learnsets_cache: BTreeMap<&str, OnceCell<Option<LearnsetsReader<'_>>>> =
            BTreeMap::new();
        let mut people = None;
        let for_change = |&(before, after): &(&EntityRecord, &EntityRecord)| {
            let schema_id = &after.schema_id;
            if is_people(schema_id) {
                let people = people.get_or_insert_with(|| self.map_people(rom));
                return Some(people.as_mut()?.notes((before, after), changes));
            }
            let (schema_id, table) = self.profile.tables.records.get_key_value(schema_id)?;
            if !self.table_enabled(rom, schema_id) {
                return None;
            }
            let records = &*in_use.entry(schema_id).or_default();
            let read = |id: &EntityId| self.read_entity_unchecked(rom, schema_id, id).ok();
            let records = || &records.get_or_init(|| records_in_use(table, read))[..];
            let lists = &self.profile.name_lists;
            let learnsets_cell = &*learnsets_cache.entry(schema_id).or_default();
            let learnsets = || {
                learnsets_cell
                    .get_or_init(|| {
                        let derived = table.derived.as_ref()?;
                        LearnsetsReader::open(
                            rom,
                            &derived.learnsets,
                            declared_name_count(lists, &derived.move_names),
                        )
                    })
                    .as_ref()
            };
            Some(notes(
                rom, schema_id, table, lists, before, after, changes, records, learnsets,
            ))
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
        let is_alone = parse_map_id(map, maps).and_then(|place| sharing_block(rom, maps, place));
        let can_edit_doors =
            self.can_author_maps() && is_alone.is_ok_and(|others| others.is_empty());
        let names = self.map_names(rom, maps);
        map_look(rom, maps, people.as_ref(), &names, can_edit_doors, map)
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
        if let Some(kind) = self.added_kind(schema_id) {
            return self.list_added(rom, kind);
        }
        if is_people(schema_id) {
            let (maps, events, count) = self.map_events_ctx()?;
            let names = self.map_names(rom, maps);
            return list_map_events(rom, maps, events, count, &names);
        }
        if !self.table_enabled(rom, schema_id) {
            return Err(AdapterError::UnknownSchema(schema_id.to_owned()));
        }
        let table = self
            .profile
            .tables
            .records
            .get(schema_id)
            .ok_or_else(|| AdapterError::UnknownSchema(schema_id.to_owned()))?;
        let label_reader = table
            .label_name_list
            .as_deref()
            .and_then(|id| self.profile.name_lists.get(id))
            .and_then(|cfg| NameReader::open_in(rom, cfg, &self.profile.name_lists).ok());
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
                label: record_label_in(rec, table, idx, rom.len(), start, label_reader.as_ref())?,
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
        if let Some(kind) = self.added_kind(schema_id) {
            return self.read_added(rom, kind, schema_id, id);
        }
        if is_people(schema_id) {
            return self.read_person(rom, id);
        }
        if !self.table_enabled(rom, schema_id) {
            return Err(AdapterError::UnknownSchema(schema_id.to_owned()));
        }
        self.read_entity_unchecked(rom, schema_id, id)
    }

    fn locate_fields(
        &self,
        rom: &[u8],
        ranges: &[Range<usize>],
    ) -> Result<Vec<FieldLocation>, AdapterError> {
        let mut out = Vec::new();
        for (schema_id, table) in &self.profile.tables.records {
            if !self.table_enabled(rom, schema_id) {
                continue;
            }
            locate_record_fields(
                rom,
                schema_id,
                table,
                &self.profile.name_lists,
                ranges,
                &mut out,
            )?;
        }
        if let Some(maps) = &self.profile.tables.maps {
            let events = self.map_events_ctx().ok().map(|(_, cfg, n)| (cfg, n));
            let names = self.map_names(rom, maps);
            locate_map_fields(rom, maps, events, &names, ranges, &mut out)?;
            for kind in [EventKind::Door, EventKind::Trigger] {
                if self.can_author_maps() {
                    locate_events(rom, maps, &names, kind, ranges, &mut out)?;
                }
            }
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
        let mut session = base.map(|prov| self.seeded_session(prov.rom, rom));
        let ptr_counts = self.member_ptr_counts(rom);
        self.stage_on_verified_rom(rom, edit, session.as_mut(), &ptr_counts)
    }

    fn stage_each_with_base(
        &self,
        rom: &[u8],
        edits: &[StagedEdit],
        base: Option<BaseProvenance<'_>>,
    ) -> Result<Vec<Result<Vec<BytePatch>, AdapterError>>, AdapterError> {
        self.verify_rom_bytes(rom, base)
            .map_err(AdapterError::DowngradedToLayer1)?;
        let mut session = base.map(|prov| self.seeded_session(prov.rom, rom));
        let ptr_counts = self.member_ptr_counts(rom);
        let split = match self.map_events_ctx() {
            Ok((maps, ..)) if self.can_author_maps() => split_lists(rom, maps, edits)?,
            _ => BTreeSet::new(),
        };
        let mut results = Vec::with_capacity(edits.len());
        for (nth, edit) in edits.iter().enumerate() {
            if split.contains(&nth) {
                results.push(Err(AdapterError::ConstraintViolation {
                    field: "*".into(),
                    message: "Another map shares this list, so changes to it have to be made one at a time".into(),
                }));
                continue;
            }
            results.push(self.stage_on_verified_rom(rom, edit, session.as_mut(), &ptr_counts));
        }
        Ok(results)
    }

    fn canonical_schema_id<'a>(&self, schema_id: &'a str) -> &'a str {
        match EventKind::of(schema_id) {
            Some(kind) => kind.schema_id(),
            None => schema_id,
        }
    }

    fn id_after_delete(
        &self,
        (deleted_in, deleted): (&str, &EntityId),
        (schema_id, id): (&str, &EntityId),
    ) -> Option<EntityId> {
        let kind = EventKind::of(schema_id);
        if kind.is_none() || EventKind::of(deleted_in) != kind {
            return ((deleted_in, deleted) != (schema_id, id)).then(|| id.clone());
        }
        let place = |id| parse_map_event_id(id, self.maps_cfg().ok()?).ok();
        match (place(deleted), place(id)) {
            (Some((bank, index, gone)), Some((b, i, nth))) if (b, i) == (bank, index) => {
                let now = nth.checked_sub(usize::from(nth > gone))?;
                (nth != gone).then(|| format!("{bank}:{index}:{now}").into())
            }
            _ => Some(id.clone()),
        }
    }

    fn check_after_deletes(
        &self,
        rom: &[u8],
        deleted: &[(String, EntityId)],
        mutation: &AuthoringMutation,
    ) -> Option<AuthoringDiagnostic> {
        let maps = self.maps_cfg().ok()?;
        let cfg = self.map_events_ctx().ok()?.1;
        let ((bank, index), door) = shifted_door((rom, maps, cfg), deleted, mutation)?;
        let map = self.map_names(rom, maps).map_name(bank, index);
        Some(problem(
            "DOOR_NUMBER_UNCLEAR",
            "/fields/dest_warp",
            format!("An earlier part of this bundle removes a door from {map}, so door {door} there could mean two different doors"),
            "Suggest removing that door first. Once the person approves it, set where this one arrives in a second suggestion.",
        ))
    }

    fn validate_mutation(
        &self,
        rom: &[u8],
        mutation: &AuthoringMutation,
        base: Option<BaseProvenance<'_>>,
    ) -> Result<Vec<AuthoringDiagnostic>, AdapterError> {
        let staged = self.plan_mutation(rom, mutation, base)?;
        let is_error = |d: &AuthoringDiagnostic| d.severity == DiagnosticSeverity::Error;
        Ok(staged.diagnostics.into_iter().filter(is_error).collect())
    }

    fn stage_authoring_mutation(
        &self,
        rom: &[u8],
        mutation: &AuthoringMutation,
        base: Option<BaseProvenance<'_>>,
    ) -> Result<StagedAuthoring, AdapterError> {
        self.plan_mutation(rom, mutation, base)
    }

    fn script_verbs(&self) -> Vec<ScriptVerbDescriptor> {
        gen3_script_verbs()
    }

    fn why_not_as_bytes(&self, before: &[u8], after: &[u8]) -> Option<String> {
        let (maps, cfg, _) = self.map_events_ctx().ok()?;
        let name = |(bank, index)| self.map_names(before, maps).map_name(bank, index);
        // A game whose maps can't be read any more is refused for that.
        why_not_as_bytes(before, after, (maps, cfg), name).ok()?
    }

    fn stage_script(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: Option<&EntityId>,
        program: &ScriptProgram,
        base: Option<BaseProvenance<'_>>,
    ) -> Result<StagedAuthoring, AdapterError> {
        if !self.can_author_maps() {
            return Err(unsupported(CapabilityKind::ScriptEdit, schema_id));
        }
        if schema_id != MAP_SCRIPTS {
            return Err(AdapterError::UnknownSchema(schema_id.to_owned()));
        }
        self.verify_rom_bytes(rom, base)
            .map_err(AdapterError::DowngradedToLayer1)?;
        let refused = |diagnostics| StagedAuthoring {
            resolved_id: String::new(),
            patches: Vec::new(),
            diagnostics,
        };
        if id.is_some() {
            return Ok(refused(vec![problem(
                "SCRIPT_ID_NOT_ACCEPTED",
                "/id",
                "A script is always added as a new one".into(),
                "Leave id out, then set the script value of whoever should run it to this resource's $ref.",
            )]));
        }
        let base = base.map_or(rom, |b| b.rom);
        if let Some(blocked) = self.blocked_free_space(rom, base) {
            return Ok(refused(vec![blocked]));
        }
        let program = match with_numbers(rom, self.maps_cfg()?, program) {
            Ok(program) => program,
            Err(diagnostics) => return Ok(refused(diagnostics)),
        };
        let mut session = self.seeded_session(base, rom);
        let compiled = match compile_script(&program, &mut session, &self.script_config()) {
            Ok(compiled) => compiled,
            Err(diagnostics) => return Ok(refused(diagnostics)),
        };
        Ok(StagedAuthoring {
            resolved_id: script_id(compiled.entry_offset),
            patches: compiled.patches,
            diagnostics: Vec::new(),
        })
    }

    fn check_script_links(
        &self,
        rom: &[u8],
        id: &EntityId,
        program: &ScriptProgram,
    ) -> Result<Vec<AuthoringDiagnostic>, AdapterError> {
        let maps = self.maps_cfg()?;
        warn_of_other_maps(rom, maps, &self.map_names(rom, maps), id, program)
    }

    fn stage_asset(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: Option<&EntityId>,
        spec: &AssetSpec,
        base: Option<BaseProvenance<'_>>,
    ) -> Result<StagedAuthoring, AdapterError> {
        if self.profile.picture_sets.is_empty() || self.profile.free_space.is_empty() {
            return Err(unsupported(CapabilityKind::AssetImport, schema_id));
        }
        let invalid_id = |message: String, suggested_fix: String| {
            Ok(StagedAuthoring {
                resolved_id: String::new(),
                patches: Vec::new(),
                diagnostics: vec![AuthoringDiagnostic {
                    code: "INVALID_ASSET_ID".to_string(),
                    severity: DiagnosticSeverity::Error,
                    resource_ref: None,
                    field_path: Some("/id".to_string()),
                    message,
                    constraints: BTreeMap::new(),
                    suggested_fix: Some(suggested_fix),
                }],
            })
        };
        let Some(raw_id) = id.map(EntityId::as_str) else {
            return invalid_id(
                format!("asset import into '{schema_id}' requires a numeric sprite slot id"),
                "Specify the target numeric sprite slot id (e.g., \"0\" or \"1\").".to_string(),
            );
        };
        let Ok(slot_id) = raw_id.parse::<u32>() else {
            return invalid_id(
                format!("sprite slot id '{raw_id}' is not a valid non-negative integer"),
                "Provide a canonical base-10 non-negative integer slot id.".to_string(),
            );
        };
        if slot_id.to_string() != raw_id {
            return invalid_id(
                format!("sprite slot id '{raw_id}' must not have leading zeros or signs"),
                format!("Use canonical slot id \"{slot_id}\"."),
            );
        }
        match self.import_sprite(rom, schema_id, slot_id, spec, base) {
            Ok(plan) => Ok(StagedAuthoring {
                resolved_id: slot_id.to_string(),
                patches: plan.patches,
                diagnostics: Vec::new(),
            }),
            Err(SpriteImportError::Diagnostics(diagnostics)) => Ok(StagedAuthoring {
                resolved_id: slot_id.to_string(),
                patches: Vec::new(),
                diagnostics,
            }),
            Err(SpriteImportError::Adapter(err)) => Err(err),
        }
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
    /// Only where people, doors and triggers can be changed.
    shared_maps: Option<SharedMaps<'a>>,
    link_names: Option<LinkNames<'a>>,
    reverse_usage: Option<ReverseUsageReader<'a>>,
    related_targets: BTreeSet<&'a str>,
    derived: Option<DerivedReader<'a>>,
    alloc_session: Option<AllocationSession<'a>>,
    ptr_counts: BTreeMap<u32, usize>,
}

impl Gen3Adapter {
    fn live_member_spans(&self, rom: &[u8]) -> Vec<Range<usize>> {
        let mut spans = Vec::new();
        for (schema_id, table) in &self.profile.tables.records {
            // Reserve resolvable spans even on shape-disabled tables so allocations never collide.
            let Some(members) = table.members.as_ref() else {
                continue;
            };
            for idx in 0..table.count {
                let Ok((start, end)) = record_span(rom.len(), table, schema_id, idx) else {
                    continue;
                };
                let Some(rec) = rom.get(start..end) else {
                    continue;
                };
                let Ok(current) = resolve_members(rom, rec, table, members, start) else {
                    continue;
                };
                let has_span = current.size > 0 || members.terminator_u16.is_some();
                if has_span {
                    if let Some(span_end) = current
                        .total_bytes(members)
                        .and_then(|bytes| current.offset.checked_add(bytes))
                    {
                        spans.push(current.offset..span_end);
                    }
                }
            }
        }
        spans
    }

    fn seeded_session<'a>(&'a self, base_rom: &'a [u8], rom: &'a [u8]) -> AllocationSession<'a> {
        let mut session = AllocationSession::new(base_rom, rom, &self.profile.free_space);
        for span in self.live_member_spans(rom) {
            session.reserve_span(span);
        }
        for span in
            live_picture_free_space_spans(rom, &self.profile.picture_sets, &self.profile.free_space)
        {
            session.reserve_span(span);
        }
        let events = self.event_space(rom, base_rom);
        for span in events.lists.into_iter().chain(events.scripts) {
            session.reserve_span(span);
        }
        if let Some(why) = events.unreadable {
            session.block(format!("{why}, so adding anything could overwrite it"));
        }
        session
    }

    /// A map that can't be read counts as holding a script of unknown size.
    fn event_space(&self, rom: &[u8], base: &[u8]) -> EventSpace {
        let Some(maps) = self.profile.tables.maps.as_ref() else {
            return EventSpace::default();
        };
        let name = |(bank, index)| self.map_names(rom, maps).map_name(bank, index);
        let space = live_event_space(rom, base, maps, &self.profile.free_space, name);
        space.unwrap_or_else(|_| EventSpace {
            unreadable: Some("Cartridge can't read this game's maps".into()),
            ..EventSpace::default()
        })
    }

    /// Why nothing can be added to free space, if a script there has an unknown size.
    fn blocked_free_space(&self, rom: &[u8], base: &[u8]) -> Option<AuthoringDiagnostic> {
        let why = self.event_space(rom, base).unreadable?;
        Some(problem(
            "LIVE_SCRIPT_UNREADABLE",
            "",
            format!("{why}, so adding anything could overwrite it"),
            "Go back to a version before that script changed, or point them at another script.",
        ))
    }

    fn member_ptr_counts(&self, rom: &[u8]) -> BTreeMap<u32, usize> {
        let mut counts = BTreeMap::new();
        for (schema_id, table) in &self.profile.tables.records {
            if let Some(members) = &table.members {
                count_member_ptrs(rom, schema_id, table, members, &mut counts);
            }
        }
        counts
    }

    fn field_links<'a>(
        &'a self,
        rom: &'a [u8],
        schema_id: &str,
        base: Option<BaseProvenance<'a>>,
    ) -> Links<'a> {
        let is_people = is_people(schema_id);
        let schema_id = if is_people { "map_events" } else { schema_id };
        let schema = self.schemas.iter().find(|s| s.id == schema_id);
        let fields = schema.map_or(&[][..], |s| &s.fields);
        let derived = self.profile.tables.records.get(schema_id).and_then(|t| {
            let members = t.members.as_ref()?;
            let cfg = t.derived.as_ref()?;
            Some(DerivedReader::open(
                rom,
                t,
                members,
                cfg,
                &self.profile.name_lists,
                |id| self.table_enabled(rom, id),
            ))
        });
        let reverse_usage = self.profile.tables.records.get(schema_id).and_then(|t| {
            ReverseUsageReader::open(
                rom,
                t,
                &self.profile.tables.records,
                &self.profile.name_lists,
                |id| self.table_enabled(rom, id),
            )
        });
        let related_targets: BTreeSet<&'a str> = self
            .profile
            .tables
            .records
            .get(schema_id)
            .map(|t| {
                t.related_records
                    .iter()
                    .map(|rel| rel.target_schema.as_str())
                    .filter(|target| self.table_enabled(rom, target))
                    .collect()
            })
            .unwrap_or_default();
        let has_members = self
            .profile
            .tables
            .records
            .get(schema_id)
            .is_some_and(|t| t.members.is_some());
        let ptr_counts = if has_members {
            self.member_ptr_counts(rom)
        } else {
            BTreeMap::new()
        };
        let alloc_session = if has_members {
            base.map(|b| self.seeded_session(b.rom, rom))
        } else {
            None
        };
        Links {
            names: FieldNames::open(rom, &self.profile.name_lists, fields),
            pictures: FieldPictures::open(rom, &self.profile.picture_sets, fields),
            people: is_people.then(|| self.map_people(rom)).flatten(),
            fighters: self.fighters(rom, schema_id),
            shared_maps: (EventKind::of(schema_id).is_some() && self.can_author_maps())
                .then(|| self.shared_maps(rom))
                .flatten(),
            link_names: (EventKind::of(schema_id).is_some() && self.can_author_maps())
                .then(|| self.link_names(rom))
                .flatten(),
            reverse_usage,
            related_targets,
            derived,
            alloc_session,
            ptr_counts,
        }
    }

    fn read_entity_unchecked(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError> {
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

        if let Some(members) = &table.members {
            let info = resolve_members(rom, rec, table, members, start)?;
            if !self.profile.free_space.is_empty() {
                fields.insert(
                    members.order_field_name(),
                    FieldValue::List((0..info.size).map(FieldValue::U8).collect()),
                );
            }
            for upgrade in &members.upgrades {
                fields.insert(
                    upgrade.field.clone(),
                    FieldValue::Bool((info.flags & (1u8 << upgrade.bit)) != 0),
                );
            }
            for slot in 0..info.size {
                let entry_off = info
                    .offset
                    .checked_add(usize::from(slot).saturating_mul(info.layout.stride))
                    .ok_or(AdapterError::OutOfBounds {
                        offset: info.offset,
                        len: info.layout.stride,
                        rom_len: rom.len(),
                    })?;
                let entry_end =
                    entry_off
                        .checked_add(info.layout.stride)
                        .ok_or(AdapterError::OutOfBounds {
                            offset: entry_off,
                            len: info.layout.stride,
                            rom_len: rom.len(),
                        })?;
                let entry = rom
                    .get(entry_off..entry_end)
                    .ok_or(AdapterError::OutOfBounds {
                        offset: entry_off,
                        len: info.layout.stride,
                        rom_len: rom.len(),
                    })?;
                for mf in &members.fields {
                    let Some(&rel_off) = info.layout.fields.get(&mf.name) else {
                        continue;
                    };
                    let val = mf.spec().read(entry, rel_off, rom.len(), entry_off)?;
                    fields.insert(members.field_name(slot, &mf.name), val);
                }
            }
        }

        Ok(EntityRecord {
            schema_id: schema_id.to_owned(),
            id: id.clone(),
            fields,
        })
    }

    fn view_with_unchecked(
        &self,
        rom: &[u8],
        links: &Links<'_>,
        schema_id: &str,
        id: &EntityId,
    ) -> Result<RecordView, AdapterError> {
        let is_table = self.profile.tables.records.contains_key(schema_id);
        let record = if !is_table {
            self.read_entity(rom, schema_id, id)?
        } else {
            self.read_entity_unchecked(rom, schema_id, id)?
        };
        let table = self.profile.tables.records.get(schema_id);
        let members = table.and_then(|t| t.members.as_ref());
        let (limits, availability, derived, member_caps) = if EventKind::of(schema_id).is_some() {
            let (maps, events, _) = self.map_events_ctx()?;
            let mut limits = person_limits(rom, maps, events, &record);
            // A link has no limits, so this is how a view locks one.
            let mut locked = BTreeMap::new();
            if self.can_author_maps() {
                let reason = CANT_MOVE_MAPS.into();
                locked.insert("map_id".into(), FieldAvailability::NotStored { reason });
            }
            if let Some(why) = links.shared_maps.as_ref().and_then(|maps| maps.why(id)) {
                lock_shared(&record, &why, &mut limits, &mut locked);
            }
            (limits, locked, Vec::new(), None)
        } else if let Some(table) = table {
            let idx = parse_entity_index(schema_id, id, table.count)?;
            let (start, end) = record_span(rom.len(), table, schema_id, idx)?;
            let rec = rom.get(start..end).ok_or(AdapterError::OutOfBounds {
                offset: start,
                len: table.record_size,
                rom_len: rom.len(),
            })?;
            let limits = members.map_or_else(BTreeMap::new, |m| {
                member_limits(
                    rom,
                    rec,
                    table,
                    m,
                    start,
                    &record,
                    &self.profile.free_space,
                    links.alloc_session.as_ref(),
                    &links.ptr_counts,
                )
            });
            let availability = members.map_or_else(BTreeMap::new, |m| {
                member_availability(
                    rom,
                    rec,
                    table,
                    m,
                    start,
                    &self.profile.free_space,
                    links.alloc_session.as_ref(),
                    &links.ptr_counts,
                )
            });
            let member_caps = members.and_then(|m| {
                member_capabilities(
                    rom,
                    rec,
                    table,
                    m,
                    start,
                    &self.profile.free_space,
                    links.alloc_session.as_ref(),
                    &links.ptr_counts,
                )
            });
            let mut derived = links
                .derived
                .as_ref()
                .map_or_else(Vec::new, |reader| reader.of(rom, rec, start, &record));
            derived.extend(derive_bitset_divisions(table, &record));
            derived.extend(derive_related_records(
                table,
                &record,
                &self.profile.tables.records,
                |id| links.related_targets.contains(id),
            ));
            (limits, availability, derived, member_caps)
        } else {
            (BTreeMap::new(), BTreeMap::new(), Vec::new(), None)
        };
        let (outcome, shared) = match &links.people {
            Some(people) => (people.outcome(&record), people.shared(&record)),
            None => (
                table.and_then(|t| outcome(t, &links.names, &links.pictures, &record)),
                links
                    .fighters
                    .as_ref()
                    .and_then(|f| f.shared(&record))
                    .or_else(|| links.reverse_usage.as_ref().and_then(|u| u.shared(&record))),
            ),
        };
        let mut names = links.names.of(&record);
        if let Some(links) = &links.link_names {
            links.add_to(&record, &mut names);
        }
        Ok(RecordView {
            names,
            limits,
            outcome,
            record,
            shared,
            availability,
            derived,
            member_capabilities: member_caps,
        })
    }

    fn stage_person(&self, rom: &[u8], edit: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        let (maps, events, trainers) = self.map_events_ctx()?;
        let schema = self.schemas.iter().find(|s| s.id == "map_events");
        let schema = schema.ok_or_else(|| AdapterError::UnknownSchema(edit.schema_id.clone()))?;
        let checked = |(field, patch): (&str, BytePatch)| {
            reject_signature_overlap(&self.checks, field, patch.offset, &patch.bytes)?;
            Ok(patch)
        };
        let patches = stage_person(rom, maps, events, schema, trainers, edit)?;
        patches.into_iter().map(checked).collect()
    }

    fn stage_event(
        &self,
        rom: &[u8],
        kind: EventKind,
        edit: &StagedEdit,
        session: Option<&mut AllocationSession<'_>>,
    ) -> Result<Vec<BytePatch>, AdapterError> {
        require_changes(edit)?;
        let change = EventChange::Set(&edit.id, &edit.changes);
        let staged = match session {
            Some(session) => self.plan_event(rom, session.base_rom(), kind, &change, session)?,
            // Without the original to compare with, only the original itself gets this far.
            None => {
                let mut session = self.seeded_session(rom, rom);
                self.plan_event(rom, rom, kind, &change, &mut session)?
            }
        };
        let Some(problem) = staged.diagnostics.into_iter().next() else {
            return Ok(staged.patches);
        };
        let field = problem.field_path.as_deref();
        let field = field.and_then(|path| path.strip_prefix("/fields/"));
        Err(AdapterError::ConstraintViolation {
            field: field.unwrap_or("*").into(),
            message: problem.message,
        })
    }

    /// Callers must have passed `verify_rom_bytes` for this ROM first.
    fn stage_on_verified_rom(
        &self,
        rom: &[u8],
        edit: &StagedEdit,
        session: Option<&mut AllocationSession<'_>>,
        ptr_counts: &BTreeMap<u32, usize>,
    ) -> Result<Vec<BytePatch>, AdapterError> {
        if let Some(kind) = EventKind::of(&edit.schema_id) {
            let in_place = is_in_place(&edit.changes);
            if kind == EventKind::Person && (in_place || !self.can_author_maps()) {
                return self.stage_person(rom, edit);
            }
            if self.can_author_maps() {
                return self.stage_event(rom, kind, edit, session);
            }
        }
        if edit.schema_id == "maps" && self.profile.tables.maps.is_some() {
            return Err(AdapterError::ConstraintViolation {
                field: "*".into(),
                message: "These records can't be changed".into(),
            });
        }
        if !self.table_enabled(rom, &edit.schema_id) {
            return Err(AdapterError::UnknownSchema(edit.schema_id.clone()));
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

        let member_info = match &table.members {
            Some(members) => Some((members, resolve_members(rom, rec, table, members, start)?)),
            None => None,
        };
        let mut effective_member_size = member_info.as_ref().map_or(0, |(_, info)| info.size);
        let parsed_upgrade = match &member_info {
            Some((members, info)) => Some(parse_upgrade_request(members, info, edit)?),
            None => None,
        };
        let has_free_space = !self.profile.free_space.is_empty();
        let parsed_order = match &member_info {
            Some((members, info)) if has_free_space => parse_order_request(members, info, edit)?,
            _ => None,
        };
        let is_upgrading = member_info
            .as_ref()
            .zip(parsed_upgrade.as_ref())
            .is_some_and(|((_, info), up)| up.is_upgrading(info.flags));
        let is_reordering = member_info
            .as_ref()
            .zip(parsed_order.as_ref())
            .is_some_and(|((_, info), ord)| ord.is_changing(info.size));
        let mut rewrite_members = is_upgrading || is_reordering;
        if let Some(ord) = &parsed_order {
            effective_member_size = ord.new_size();
        }
        if let Some((members, info)) = &member_info {
            let ptr_is_shared = ptr_counts.get(&info.ptr).copied().unwrap_or(0) > 1;
            let has_member_edits = edit
                .changes
                .keys()
                .any(|k| parse_member_field_name(members, k).is_some());
            if members.terminator_u16.is_some() && ptr_is_shared && has_member_edits {
                rewrite_members = true;
            }
            if let Some(size_field) = members.size_field.as_deref() {
                if let Some(val) = edit.changes.get(size_field) {
                    let FieldValue::U8(new_size) = *val else {
                        return Err(AdapterError::TypeMismatch {
                            field: size_field.to_owned(),
                            expected: "u8",
                        });
                    };
                    let refused = |message: String| AdapterError::ConstraintViolation {
                        field: size_field.to_owned(),
                        message,
                    };
                    if info.size == 0 {
                        return Err(refused(format!(
                            "there is no {} to change",
                            members.label.to_lowercase()
                        )));
                    }
                    if new_size < members.min_count {
                        return Err(refused(format!("must be at least {}", members.min_count)));
                    }
                    if new_size > info.size {
                        let msg = if has_free_space {
                            format!(
                                "can't grow directly; use {} with 255 to add a {}",
                                members.order_field_name(),
                                members.item_label.to_lowercase()
                            )
                        } else {
                            format!("can't grow past {} yet", info.size)
                        };
                        return Err(refused(msg));
                    }
                    let needed = usize::from(new_size)
                        .checked_mul(info.layout.stride)
                        .and_then(|n| info.offset.checked_add(n))
                        .ok_or(AdapterError::OutOfBounds {
                            offset: info.offset,
                            len: info.layout.stride,
                            rom_len: rom.len(),
                        })?;
                    if needed > rom.len() {
                        return Err(AdapterError::OutOfBounds {
                            offset: info.offset,
                            len: usize::from(new_size).saturating_mul(info.layout.stride),
                            rom_len: rom.len(),
                        });
                    }
                    effective_member_size = new_size;
                    if has_free_space && ptr_is_shared && new_size < info.size && has_member_edits {
                        rewrite_members = true;
                    }
                }
            }
        }

        let mut patches = Vec::with_capacity(edit.changes.len());
        // One byte per offset that holds packed bits or bitsets, with the blamed field.
        let mut packed: BTreeMap<usize, (&str, u8)> = BTreeMap::new();
        let mut buffered_member_edits = Vec::new();
        for (field_name, value) in &edit.changes {
            if let Some(f) = table.fields.iter().find(|f| f.name == *field_name) {
                let spec = f.spec();
                let len = f.effective_length();
                let offset = start
                    .checked_add(f.offset)
                    .ok_or(AdapterError::OutOfBounds {
                        offset: start,
                        len,
                        rom_len: rom.len(),
                    })?;
                if spec.uses_packed_word() {
                    spec.stage_packed(field_name, offset, value, rom, &mut packed)?;
                    continue;
                }
                let Some(bytes) = spec.stage_direct(field_name, offset, value, rom)? else {
                    continue;
                };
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
            if let Some((members, info)) = &member_info {
                if (has_free_space && *field_name == members.order_field_name())
                    || members.upgrades.iter().any(|u| u.field == *field_name)
                {
                    continue;
                }
                if let Some((slot, mf)) = parse_member_field_name(members, field_name) {
                    if rewrite_members {
                        buffered_member_edits.push((field_name.as_str(), slot, mf, value));
                        continue;
                    }
                    if slot >= effective_member_size {
                        return Err(AdapterError::ConstraintViolation {
                            field: field_name.clone(),
                            message: match effective_member_size {
                                0 => format!(
                                    "there is no {} to change",
                                    members.label.to_lowercase()
                                ),
                                size => {
                                    format!("the {} has only {size}", members.label.to_lowercase())
                                }
                            },
                        });
                    }
                    let Some(&rel_off) = info.layout.fields.get(&mf.name) else {
                        return Err(AdapterError::ConstraintViolation {
                            field: field_name.clone(),
                            message: mf.missing_reason_text(),
                        });
                    };
                    let entry_off = info
                        .offset
                        .checked_add(usize::from(slot).saturating_mul(info.layout.stride))
                        .ok_or(AdapterError::OutOfBounds {
                            offset: info.offset,
                            len: info.layout.stride,
                            rom_len: rom.len(),
                        })?;
                    let spec = mf.spec();
                    let len = mf.effective_length();
                    let offset =
                        entry_off
                            .checked_add(rel_off)
                            .ok_or(AdapterError::OutOfBounds {
                                offset: entry_off,
                                len,
                                rom_len: rom.len(),
                            })?;
                    if spec.uses_packed_word() {
                        spec.stage_packed(field_name, offset, value, rom, &mut packed)?;
                        continue;
                    }
                    let Some(bytes) = spec.stage_direct(field_name, offset, value, rom)? else {
                        continue;
                    };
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

        if !rewrite_members {
            if let Some((members, orig)) = &member_info {
                if let Some(terminator) = members.terminator_u16 {
                    let mut touched_slots = BTreeMap::new();
                    for field_name in edit.changes.keys() {
                        if let Some((slot, _)) = parse_member_field_name(members, field_name) {
                            touched_slots.entry(slot).or_insert(field_name.as_str());
                        }
                    }
                    for (slot, field_name) in touched_slots {
                        let entry_off = orig
                            .offset
                            .saturating_add(usize::from(slot).saturating_mul(2));
                        let lo = packed
                            .get(&entry_off)
                            .map(|&(_, b)| b)
                            .or_else(|| rom.get(entry_off).copied())
                            .unwrap_or(0);
                        let hi = packed
                            .get(&entry_off.saturating_add(1))
                            .map(|&(_, b)| b)
                            .or_else(|| rom.get(entry_off.saturating_add(1)).copied())
                            .unwrap_or(0);
                        if u16::from_le_bytes([lo, hi]) == terminator {
                            return Err(AdapterError::ConstraintViolation {
                                field: field_name.to_owned(),
                                message: format!("entry matches end marker 0x{terminator:04X}"),
                            });
                        }
                    }
                }
            }
        }

        for (&offset, &(field_name, byte)) in &packed {
            reject_signature_overlap(&self.checks, field_name, offset, &[byte])?;
        }
        let mut iter = packed.into_iter();
        if let Some((first_off, (_, first_byte))) = iter.next() {
            let mut cur_off = first_off;
            let mut cur_bytes = vec![first_byte];
            for (off, (_, byte)) in iter {
                if off == cur_off.saturating_add(cur_bytes.len()) {
                    cur_bytes.push(byte);
                } else {
                    patches.push(BytePatch {
                        offset: cur_off,
                        bytes: cur_bytes,
                    });
                    cur_off = off;
                    cur_bytes = vec![byte];
                }
            }
            patches.push(BytePatch {
                offset: cur_off,
                bytes: cur_bytes,
            });
        }

        // Build and validate rewritten member bytes before touching `AllocationSession`.
        if rewrite_members {
            if let (Some((members, orig)), Some(up)) = (&member_info, &parsed_upgrade) {
                let new_flags = up.new_flags;
                let new_layout = members.layout_for(new_flags).ok_or_else(|| {
                    AdapterError::CodecError(format!(
                        "missing member layout for flags 0x{new_flags:02X}"
                    ))
                })?;
                let default_order: Vec<u8> = (0..effective_member_size).collect();
                let order = parsed_order
                    .as_ref()
                    .map_or(default_order.as_slice(), |o| o.indices.as_slice());
                let new_buf = build_member_buffer(
                    rom,
                    table,
                    members,
                    orig,
                    new_layout,
                    order,
                    &up.newly_enabled,
                    &buffered_member_edits,
                    &self.profile.name_lists,
                )?;
                let blamed = parsed_order
                    .as_ref()
                    .filter(|o| o.is_changing(orig.size))
                    .map(|o| o.field.as_str())
                    .or(up.blamed_field)
                    .or(members.size_field.as_deref())
                    .or_else(|| buffered_member_edits.first().map(|&(name, ..)| name))
                    .unwrap_or(members.ptr_field.as_str());
                let ptr_is_shared = ptr_counts.get(&orig.ptr).copied().unwrap_or(0) > 1;
                finalize_member_buffer(
                    rom,
                    start,
                    table,
                    members,
                    orig,
                    new_flags,
                    effective_member_size,
                    is_reordering,
                    new_buf,
                    blamed,
                    ptr_is_shared,
                    session,
                    |field, off, bytes| reject_signature_overlap(&self.checks, field, off, bytes),
                    &mut patches,
                )?;
            }
        }

        patches.sort_by_key(|p| p.offset);
        Ok(patches)
    }
}

fn is_people(schema_id: &str) -> bool {
    EventKind::of(schema_id) == Some(EventKind::Person)
}

fn unsupported(capability: CapabilityKind, schema_id: &str) -> AdapterError {
    let diagnostic = AuthoringDiagnostic::unsupported_capability(capability, schema_id);
    AdapterError::UnsupportedCapability {
        capability,
        diagnostic: Box::new(diagnostic),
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
    let mut valid_schemas: BTreeSet<&str> =
        profile.tables.records.keys().map(String::as_str).collect();
    if profile.tables.maps.is_some() {
        valid_schemas.insert("maps");
    }
    if profile.tables.map_events.is_some() {
        valid_schemas.insert("map_events");
    }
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
        let mut plain_spans: Vec<(usize, usize)> = Vec::new();
        let mut packed_spans: Vec<(usize, usize)> = Vec::new();
        let table_ctx = format!("table '{tid}'");
        for f in &t.fields {
            if f.name.trim().is_empty() || !seen.insert(f.name.as_str()) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' invalid or duplicate field '{}'",
                    f.name
                )));
            }
            let spec = f.spec();
            let byte_len = spec.validate(&table_ctx)?;
            let Some(end) = f
                .offset
                .checked_add(byte_len)
                .filter(|&e| e <= t.record_size)
            else {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' field '{}' exceeds record_size",
                    f.name
                )));
            };
            // Read-only fields never make patches, so they may cover editable ones.
            if !f.readonly {
                ranges.extend(spec.bit_ranges(f.offset));
                if spec.uses_packed_word() {
                    packed_spans.push((f.offset, end));
                } else {
                    plain_spans.push((f.offset, end));
                }
            }
        }
        validate_writable_overlaps(&table_ctx, &mut ranges, &plain_spans, &packed_spans)?;
        for list in t.fields.iter().filter_map(|f| f.names.as_ref()) {
            if !profile.name_lists.contains_key(list) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' uses unknown name list '{list}'"
                )));
            }
        }
        for set in t.fields.iter().filter_map(|f| f.picture.as_ref()) {
            if !profile.picture_sets.contains_key(set) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' uses unknown picture set '{set}'"
                )));
            }
        }
        for link in t.fields.iter().filter_map(|f| f.link_schema.as_ref()) {
            if link.trim().is_empty() || !valid_schemas.contains(link.as_str()) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' uses unknown link_schema '{link}'"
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
        if let Some(ref list) = t.label_name_list {
            if !profile.name_lists.contains_key(list) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' label_name_list '{list}' not found"
                )));
            }
        }
        validate_outcome(tid, t)?;
        if let Some(members) = &t.members {
            validate_members(
                tid,
                t,
                members,
                &seen,
                &profile.name_lists,
                &profile.picture_sets,
                &valid_schemas,
                rom_size,
            )?;
        }
        if let Some(derived) = &t.derived {
            validate_derived(
                tid,
                t,
                derived,
                &profile.tables.records,
                &profile.name_lists,
                rom_size,
            )?;
        }
        validate_bitset_divisions(tid, t)?;
        validate_used_by(tid, t, &profile.tables.records, &profile.name_lists)?;
        validate_related_records(tid, t, &profile.tables.records)?;
        if let Some(shape_check) = &t.shape_check {
            validate_shape_check(tid, t, shape_check, &profile.name_lists, rom_size)?;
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
    let taken = |name: &&str| {
        EventKind::of(name).is_some() || *name == MAP_SCRIPTS || sprites.is_some_and(|s| s == name)
    };
    if let Some(name) = table_names.iter().find(|name| taken(name)) {
        return Err(ProfileLoadError(format!(
            "table '{name}' uses a name that maps need"
        )));
    }
    validate_map_configs(
        profile.tables.maps.as_ref(),
        profile.tables.map_events.as_ref(),
        rom_size,
        &table_names,
    )?;
    validate_profile_free_space(profile, &checks, rom_size)?;
    Ok(checks)
}

fn validate_profile_free_space(
    profile: &Gen3Profile,
    checks: &[DecodedCheck],
    rom_size: usize,
) -> Result<(), ProfileLoadError> {
    if profile.free_space.is_empty() {
        return Ok(());
    }
    validate_free_space_ranges(&profile.free_space, rom_size)
        .map_err(|e| ProfileLoadError(e.to_string()))?;
    let mut reserved = Vec::new();
    reserved.push(0..GBA_HEADER_LEN);
    for check in checks {
        if let Some(end) = check.offset.checked_add(check.expected.len()) {
            reserved.push(check.offset..end);
        }
    }
    for table in profile.tables.records.values() {
        if let Some(end) = table
            .record_size
            .checked_mul(table.count)
            .and_then(|n| table.offset.checked_add(n))
        {
            reserved.push(table.offset..end);
        }
        if let Some(derived) = &table.derived {
            let stats = &derived.species_stats;
            if let Some(end) = stats
                .stride
                .checked_mul(stats.count)
                .and_then(|n| stats.offset.checked_add(n))
            {
                reserved.push(stats.offset..end);
            }
            if let Some(end) = derived
                .learnsets
                .count
                .checked_mul(4)
                .and_then(|n| derived.learnsets.offset.checked_add(n))
            {
                reserved.push(derived.learnsets.offset..end);
            }
        }
    }
    for list in profile.name_lists.values() {
        if let Some(tbl) = &list.table {
            if let Some(end) = tbl
                .stride
                .checked_mul(tbl.count)
                .and_then(|n| tbl.offset.checked_add(n))
            {
                reserved.push(tbl.offset..end);
            }
        }
        if let Some(detail) = &list.detail {
            if let Some(tbl) = &detail.table {
                if let Some(end) = tbl
                    .stride
                    .checked_mul(tbl.count)
                    .and_then(|n| tbl.offset.checked_add(n))
                {
                    reserved.push(tbl.offset..end);
                }
            }
        }
    }
    for set in profile.picture_sets.values() {
        for span in set.reserved_spans().into_iter().flatten() {
            reserved.push(span);
        }
    }
    if let Some(maps) = &profile.tables.maps {
        if let Some(end) = maps
            .bank_sizes
            .len()
            .checked_mul(4)
            .and_then(|n| maps.groups_offset.checked_add(n))
        {
            reserved.push(maps.groups_offset..end);
        }
    }
    validate_free_space_no_overlaps(&profile.free_space, &reserved)
        .map_err(|e| ProfileLoadError(e.to_string()))?;
    Ok(())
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
                .map(|f| {
                    let spec = f.spec();
                    FieldDescriptor {
                        name: f.name.clone(),
                        label: f.label.clone(),
                        field_type: spec.field_type(),
                        constraints: FieldConstraints {
                            min: spec.field_min(),
                            max: spec.field_max(),
                            readonly: f.readonly,
                        },
                        display: FieldDisplay {
                            short_label: f.short_label.clone(),
                            group: f.group.clone(),
                            member: None,
                            member_group: None,
                            names: f.names.clone(),
                            picture: f.picture.clone(),
                            link_schema: f.link_schema.clone(),
                            technical: f.technical,
                        },
                    }
                })
                .collect();
            let has_free_space = !profile.free_space.is_empty();
            if let Some(members) = &table.members {
                fields.extend(build_member_fields(members, has_free_space));
            }
            EntitySchema {
                id: id.clone(),
                label: table.label.clone(),
                fields,
                operations: Vec::new(),
                creation_template: None,
                members: table
                    .members
                    .as_ref()
                    .map(|m| build_member_schema(m, has_free_space)),
            }
        })
        .collect();
    if let Some(ref maps) = profile.tables.maps {
        schemas.push(map_schema(maps));
    }
    if let Some(ref events) = profile.tables.map_events {
        let mut people = map_events_schema(events, &profile.picture_sets);
        let can_add = profile.tables.maps.is_some() && !profile.free_space.is_empty();
        if can_add {
            open_people(&mut people, events);
        }
        schemas.push(people);
        if can_add {
            let last_look = last_look(events, &profile.picture_sets);
            schemas.extend(added_schemas(events, last_look));
        }
    }
    schemas
}

fn collect_table_integrity<'a>(
    rom: &[u8],
    base_rom: Option<&[u8]>,
    table_id: &str,
    table: &'a TableDescriptor,
    in_place_ptr_counts: &mut BTreeMap<u32, usize>,
    skip_unresolvable: bool,
) -> Result<Vec<(usize, ResolvedMembers<'a>, ResolvedMembers<'a>)>, String> {
    let table_end = table
        .record_size
        .checked_mul(table.count)
        .and_then(|n| table.offset.checked_add(n))
        .ok_or_else(|| format!("table '{table_id}' bounds overflow"))?;
    if table_end > rom.len() {
        if skip_unresolvable {
            return Ok(Vec::new());
        }
        return Err(format!("table '{table_id}' exceeds ROM size"));
    }
    let Some(members) = table.members.as_ref() else {
        return Ok(Vec::new());
    };
    let mut pairs = Vec::with_capacity(if base_rom.is_some() { table.count } else { 0 });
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
        let current = match resolve_members(rom, rec, table, members, start) {
            Ok(m) => m,
            Err(_) if skip_unresolvable => continue,
            Err(err) => return Err(format!("table '{table_id}' record {idx}: {err}")),
        };
        if let Some(base) = base_rom {
            let Some(base_rec) = base.get(start..end) else {
                if skip_unresolvable {
                    continue;
                }
                return Err(format!(
                    "table '{table_id}' base record {idx} out of bounds"
                ));
            };
            let orig = match resolve_members(base, base_rec, table, members, start) {
                Ok(m) => m,
                Err(_) if skip_unresolvable => continue,
                Err(err) => return Err(format!("table '{table_id}' base record {idx}: {err}")),
            };
            if (orig.size > 0 || members.terminator_u16.is_some())
                && current.ptr == orig.ptr
                && orig.ptr != 0
            {
                *in_place_ptr_counts.entry(orig.ptr).or_insert(0) += 1;
            }
            pairs.push((idx, current, orig));
        }
    }
    Ok(pairs)
}

fn verify_table_integrity(
    base: &[u8],
    table_id: &str,
    table: &TableDescriptor,
    pairs: Vec<(usize, ResolvedMembers<'_>, ResolvedMembers<'_>)>,
    free_space: &[FreeSpaceRange],
    in_place_ptr_counts: &BTreeMap<u32, usize>,
    free_space_ledger: &mut Vec<Range<usize>>,
) -> Result<(), String> {
    let Some(members) = table.members.as_ref() else {
        return Ok(());
    };
    for (idx, current, orig) in pairs {
        if orig.size == 0 && members.terminator_u16.is_none() {
            if current.size != 0 || current.ptr != 0 {
                return Err(format!(
                    "table '{table_id}' record {idx}: empty rev-0 member list cannot change"
                ));
            }
            continue;
        }
        if (members.terminator_u16.is_none() && current.size == 0)
            || (current.size < members.min_count && current.size != orig.size)
            || current.size > members.max_count
        {
            return Err(format!(
                "table '{table_id}' record {idx}: member count {} out of bounds",
                current.size
            ));
        }
        let current_total_bytes = current
            .total_bytes(members)
            .ok_or_else(|| format!("table '{table_id}' record {idx}: byte size overflow"))?;
        let orig_total_bytes = orig
            .total_bytes(members)
            .ok_or_else(|| format!("table '{table_id}' record {idx}: base size overflow"))?;
        if current.ptr == orig.ptr {
            if current_total_bytes > orig_total_bytes {
                return Err(format!(
                    "table '{table_id}' record {idx}: in-place member layout grew past base size"
                ));
            }
            if in_place_ptr_counts.get(&orig.ptr).copied().unwrap_or(0) > 1
                && current.flags != orig.flags
            {
                return Err(format!(
                    "table '{table_id}' record {idx}: shared rev-0 pointer cannot change layout in place"
                ));
            }
            continue;
        }
        // Repointed spans must sit aligned inside declared rev-0 empty free space without overlap.
        if free_space.is_empty() || !current.offset.is_multiple_of(DEFAULT_FREE_SPACE_ALIGN) {
            return Err(format!(
                "table '{table_id}' record {idx}: invalid or unconfigured free-space repoint"
            ));
        }
        let span_end = current
            .offset
            .checked_add(current_total_bytes)
            .ok_or_else(|| format!("table '{table_id}' record {idx}: repoint span overflow"))?;
        let Some(range) = free_space
            .iter()
            .find(|r| r.contains_span(current.offset, current_total_bytes))
        else {
            return Err(format!(
                "table '{table_id}' record {idx}: repoint span outside declared free space"
            ));
        };
        let span = current.offset..span_end;
        let base_span = base.get(span.clone()).ok_or_else(|| {
            format!("table '{table_id}' record {idx}: repoint span outside base ROM")
        })?;
        if !base_span.iter().all(|&b| b == range.fill_byte) {
            return Err(format!(
                "table '{table_id}' record {idx}: repoint span is not empty in base ROM"
            ));
        }
        if free_space_ledger
            .iter()
            .any(|used| used.start < span.end && span.start < used.end)
        {
            return Err(format!(
                "table '{table_id}' record {idx}: repoint span overlaps another repointed table"
            ));
        }
        free_space_ledger.push(span);
    }
    Ok(())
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

pub(crate) fn record_label_in(
    rec: &[u8],
    table: &TableDescriptor,
    idx: usize,
    rom_len: usize,
    rec_start: usize,
    label_list: Option<&NameReader<'_>>,
) -> Result<String, AdapterError> {
    if let Some(name) = record_name(rec, table, rom_len, rec_start)? {
        return Ok(name);
    }
    if let Some(name) = label_list.and_then(|r| u32::try_from(idx).ok().and_then(|i| r.shown(i))) {
        if !name.trim().is_empty() {
            return Ok(name);
        }
    }
    Ok(format!("#{idx}"))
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

pub(crate) fn read_profile_field(
    rec: &[u8],
    f: &ProfileField,
    rom_len: usize,
    rec_start: usize,
) -> Result<FieldValue, AdapterError> {
    f.spec().read(rec, f.offset, rom_len, rec_start)
}

#[cfg(test)]
fn encode_part(f: &ProfileField, val: &FieldValue, current: u8) -> Result<u8, AdapterError> {
    let rom = [current];
    let mut packed = BTreeMap::new();
    f.spec().stage_packed(&f.name, 0, val, &rom, &mut packed)?;
    Ok(packed.get(&0).map_or(current, |(_, b)| *b))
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

pub(crate) fn decode_hex(hex: &str) -> Result<Vec<u8>, ProfileLoadError> {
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
        assert_eq!(schemas.len(), 12);
        assert!(schemas.iter().any(|s| s.id == "facility_sets"));
        for id in ["species", "moves", "items", "learnsets"] {
            assert!(schemas.iter().any(|s| s.id == id), "missing schema {id}");
        }
        let items_schema = schemas
            .iter()
            .find(|s| s.id == "items")
            .expect("items schema");
        for ro in [
            "item_id",
            "description_ptr",
            "field_use_func",
            "battle_use_func",
        ] {
            let field = items_schema
                .fields
                .iter()
                .find(|f| f.name == ro)
                .unwrap_or_else(|| panic!("missing items.{ro}"));
            assert!(
                field.constraints.readonly && field.display.technical,
                "items.{ro} must be readonly and technical"
            );
        }
        let learnsets_schema = schemas
            .iter()
            .find(|s| s.id == "learnsets")
            .expect("learnsets schema");
        let ls_ptr = learnsets_schema
            .fields
            .iter()
            .find(|f| f.name == "learnset_ptr")
            .expect("learnsets.learnset_ptr");
        assert!(
            ls_ptr.constraints.readonly && ls_ptr.display.technical,
            "learnsets.learnset_ptr must be readonly and technical"
        );
        let facility = schemas
            .iter()
            .find(|s| s.id == "facility_sets")
            .expect("facility_sets schema");
        assert!(matches!(
            facility
                .fields
                .iter()
                .find(|f| f.name == "ev_spread")
                .map(|f| &f.field_type),
            Some(crate::sdk::FieldType::Bitset {
                bits,
                min_selected: Some(1),
                ..
            }) if bits.len() == 6
        ));
        assert!(matches!(
            facility
                .fields
                .iter()
                .find(|f| f.name == "moves")
                .map(|f| &f.field_type),
            Some(crate::sdk::FieldType::List(spec))
                if spec.min_len == 1 && spec.max_len == 4 && spec.gapless
        ));
        assert_eq!(
            facility
                .fields
                .iter()
                .find(|f| f.name == "held_item")
                .and_then(|f| f.display.names.as_deref()),
            Some("frontier_items")
        );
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
            "items" => whole(at + 16, 8),
            "double_battle" => whole(at + 24, 1),
            "ai_flags" => whole(at + 28, 4),
            "party_size" => whole(at + 32, 1),
            member => {
                let slot = usize::from(member.as_bytes()[6] - b'0');
                let flags = stored_number(trainer, "party_flags");
                let stride = if flags & 1 != 0 { 16 } else { 8 };
                let party = stored_number(trainer, "party_ptr") - 0x0800_0000;
                let entry = party + slot * stride;
                if member.ends_with("_iv") {
                    whole(entry, 2)
                } else if member.ends_with("_lvl") {
                    whole(entry + 2, 1)
                } else if member.ends_with("_held_item") {
                    whole(entry + 6, 2)
                } else if member.ends_with("_moves") {
                    let moves_off = if flags & 2 != 0 { 8 } else { 6 };
                    whole(entry + moves_off, 8)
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
        assert_eq!(named.len(), 58);
        for (field, list) in named {
            let list = &adapter.profile().name_lists[list];
            let in_game = list
                .table
                .as_ref()
                .map(|table| table.count)
                .or_else(|| list.lookup.as_ref().map(|lookup| lookup.count));
            let count = in_game.or(list.labels.as_ref().map(Vec::len));
            let last = count.and_then(|count| i64::try_from(count - 1).ok());
            let max = match &field.field_type {
                crate::sdk::FieldType::List(spec) => spec.item_constraints.max,
                _ => field.constraints.max,
            };
            assert_eq!(max, last, "{}", field.name);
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
                ("items", Some("Bag items"), battle, Some("items")),
                ("double_battle", None, battle, None),
                ("ai_flags", Some("AI flags"), battle, None),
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
                ("party_0_moves", Some("Moves"), "Party", Some("moves")),
                (
                    "party_0_held_item",
                    Some("Held item"),
                    "Party",
                    Some("items")
                ),
                ("party_0_iv", Some("IVs, all stats"), "Party", None),
                ("party_0_evs", Some("EVs"), "Party", None),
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
            [
                "party_flags",
                "encounter_music_gender",
                "party_ptr",
                "party_order",
                "party_has_moves",
                "party_has_items",
            ]
        );
    }

    #[test]
    fn profile_rejects_overlapping_member_field_bytes() {
        let (_, adapter) = synthetic_emerald_fixture();
        for bad_lvl_offset in [4usize, 5usize] {
            let mut profile = adapter.profile().clone();
            let table = profile.tables.records.get_mut("trainers").expect("table");
            let members = table.members.as_mut().expect("members");
            members.layouts[0]
                .fields
                .insert("lvl".into(), bad_lvl_offset);
            assert!(
                Gen3Adapter::from_profile(profile).is_err(),
                "lvl at {bad_lvl_offset} overlaps species at 4..6"
            );
        }
    }

    #[test]
    fn profile_rejects_member_field_offset_exceeding_layout_stride() {
        let (_, adapter) = synthetic_emerald_fixture();
        for bad_offset in [7usize, 8usize, usize::MAX] {
            let mut profile = adapter.profile().clone();
            let table = profile.tables.records.get_mut("trainers").expect("table");
            let members = table.members.as_mut().expect("members");
            members.layouts[0]
                .fields
                .insert("species".into(), bad_offset);
            assert!(
                Gen3Adapter::from_profile(profile).is_err(),
                "species len 2 at offset {bad_offset} exceeds stride 8"
            );
        }
    }

    #[test]
    fn profile_rejects_unknown_member_group_or_duplicate_field_name() {
        let (_, adapter) = synthetic_emerald_fixture();

        let mut bad_group = adapter.profile().clone();
        let members = bad_group
            .tables
            .records
            .get_mut("trainers")
            .expect("table")
            .members
            .as_mut()
            .expect("members");
        members.fields[0].member_group = Some("Nonexistent".into());
        assert!(Gen3Adapter::from_profile(bad_group).is_err());

        let mut dup_field = adapter.profile().clone();
        let members = dup_field
            .tables
            .records
            .get_mut("trainers")
            .expect("table")
            .members
            .as_mut()
            .expect("members");
        let clone = members.fields[0].clone();
        members.fields.push(clone);
        assert!(Gen3Adapter::from_profile(dup_field).is_err());
    }

    #[test]
    fn profile_rejects_base_and_member_field_name_collision() {
        let (_, adapter) = synthetic_emerald_fixture();
        let mut profile = adapter.profile().clone();
        let table = profile.tables.records.get_mut("trainers").expect("table");
        let mut colliding = table
            .fields
            .iter()
            .find(|f| f.name == "trainer_pic")
            .expect("u8 field")
            .clone();
        colliding.name = "party_0_lvl".into();
        colliding.offset = 35;
        colliding.readonly = true;
        table.fields.push(colliding);
        assert!(Gen3Adapter::from_profile(profile).is_err());
    }

    #[test]
    fn profile_rejects_missing_layout_keys() {
        let (_, adapter) = synthetic_emerald_fixture();

        // Missing layout variant for a flags_value allowed by valid_flags_mask.
        let mut missing_variant = adapter.profile().clone();
        let members = missing_variant
            .tables
            .records
            .get_mut("trainers")
            .expect("table")
            .members
            .as_mut()
            .expect("members");
        members.layouts.retain(|l| l.flags_value != 2);
        assert!(Gen3Adapter::from_profile(missing_variant).is_err());

        // Layout referencing an undeclared member field key.
        let mut unknown_key = adapter.profile().clone();
        let members = unknown_key
            .tables
            .records
            .get_mut("trainers")
            .expect("table")
            .members
            .as_mut()
            .expect("members");
        members.layouts[0].fields.insert("ghost".into(), 6);
        assert!(Gen3Adapter::from_profile(unknown_key).is_err());

        // Unknown TOML key inside [tables.trainers.members] must fail closed.
        let with_unknown_key = EMERALD_EN_1_0_TOML.replace(
            "[tables.trainers.members]\n",
            "[tables.trainers.members]\nunknown_key = 1\n",
        );
        assert!(Gen3Adapter::from_toml(&with_unknown_key).is_err());
    }

    #[test]
    fn single_spelling_member_slot_rejects_leading_zeros() {
        let (base, adapter) = synthetic_emerald_fixture();
        let ok_edit = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([("party_0_lvl".into(), FieldValue::U8(22))]),
        };
        assert!(adapter.apply_stage(&base, &ok_edit).is_ok());

        for bad_field in [
            "party_00_lvl",
            "party_+0_lvl",
            "party_-1_lvl",
            "party_01_species",
            "party_6_lvl",
            "party_abc_lvl",
        ] {
            let err = adapter
                .apply_stage(
                    &base,
                    &StagedEdit {
                        schema_id: "trainers".into(),
                        id: EntityId::from("1"),
                        changes: BTreeMap::from([(bad_field.into(), FieldValue::U8(22))]),
                    },
                )
                .expect_err("malformed or non-canonical slot must fail");
            assert!(
                matches!(err, AdapterError::UnknownField { .. }),
                "{bad_field}: got {err:?}"
            );
        }
    }

    #[test]
    fn declarative_member_layouts_drive_schema_read_stage_and_locate() {
        let (mut rom, base_adapter) = synthetic_emerald_fixture();
        // Verify built-in schema exposes declarative MemberSchema metadata.
        let trainers_schema = base_adapter
            .schemas()
            .iter()
            .find(|s| s.id == "trainers")
            .expect("trainers schema");
        let member_schema = trainers_schema.members.as_ref().expect("member schema");
        assert_eq!(member_schema.label, "Party");
        assert_eq!(member_schema.item_label, "Member");
        assert_eq!((member_schema.min_count, member_schema.max_count), (1, 6));
        assert_eq!(member_schema.count_field.as_deref(), Some("party_size"));
        assert_eq!(
            member_schema.groups,
            ["Basics", "Moves", "Item", "Strength"]
        );

        // Add a field stored only in layout 3 (trainer 2) and absent from layout 0 (trainer 1).
        let mut profile = base_adapter.profile().clone();
        let members = profile
            .tables
            .records
            .get_mut("trainers")
            .expect("trainers")
            .members
            .as_mut()
            .expect("members");
        members
            .fields
            .push(crate::adapters::gen3::members::MemberField {
                name: "badge".into(),
                label: "Party {slot} badge".into(),
                kind: ProfileFieldKind::U16,
                length: 2,
                bits: None,
                min: Some(0),
                max: Some(99),
                readonly: false,
                short_label: Some("Badge".into()),
                member_group: Some("Basics".into()),
                names: None,
                picture: None,
                link_schema: None,
                technical: false,
                raw_max: None,
                display_max: None,
                flags: Vec::new(),
                min_selected: None,
                max_selected: None,
                item_kind: None,
                item_length: None,
                min_len: None,
                max_len: None,
                item_min: None,
                item_max: None,
                empty_value: None,
                gapless: false,
                unique: false,
                missing_state: None,
                missing_reason: None,
            });
        members.upgrades.clear();
        let layout_3 = members
            .layouts
            .iter_mut()
            .find(|l| l.flags_value == 3)
            .expect("layout 3");
        layout_3.fields.remove("held_item");
        layout_3.fields.insert("badge".into(), 6);
        rom[0x0900 + 6..0x0900 + 8].copy_from_slice(&42u16.to_le_bytes());
        profile.base_sha256 = GbaPlatformAdapter::new()
            .probe_header(&rom)
            .expect("probe")
            .sha256;
        let adapter = Gen3Adapter::from_profile(profile).expect("adapter");

        let t1 = adapter
            .read_entity(&rom, "trainers", &EntityId::from("1"))
            .expect("read t1");
        assert!(!t1.fields.contains_key("party_0_badge"));

        let t2 = adapter
            .read_entity(&rom, "trainers", &EntityId::from("2"))
            .expect("read t2");
        assert_eq!(t2.fields.get("party_0_badge"), Some(&FieldValue::U16(42)));

        let patches = adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("2"),
                    changes: BTreeMap::from([("party_0_badge".into(), FieldValue::U16(77))]),
                },
            )
            .expect("stage layout-3 field");
        assert_eq!(
            patches,
            vec![BytePatch {
                offset: 0x0900 + 6,
                bytes: 77u16.to_le_bytes().to_vec(),
            }]
        );

        let err = adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("1"),
                    changes: BTreeMap::from([("party_0_badge".into(), FieldValue::U16(77))]),
                },
            )
            .expect_err("absent layout-0 field must be refused");
        assert!(matches!(err, AdapterError::ConstraintViolation { .. }));

        let hits = adapter
            .locate_fields(&rom, &[0x0806..0x0808, 0x0906..0x0908])
            .expect("locate");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, EntityId::from("2"));
        assert_eq!(hits[0].field, "party_0_badge");
        assert_eq!(hits[0].bytes, 0x0906..0x0908);
    }

    fn test_rom_with_profile(rom: &mut [u8], profile_toml: &str) -> Gen3Adapter {
        let sha = GbaPlatformAdapter::new()
            .probe_header(rom)
            .expect("probe")
            .sha256;
        let toml_with_sha = profile_toml.replace("__SHA256__", &sha);
        Gen3Adapter::from_toml(&toml_with_sha).expect("load test profile")
    }

    fn base_test_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x1000];
        rom[0xA0..0xB3].copy_from_slice(b"CREW TEST   CRW101\x96");
        rom[0xBD] = crate::homebrew_fixture::compute_header_checksum(&rom);
        rom
    }

    #[test]
    fn gen3_bool_and_bits_on_16_and_32_bit_words_merge_into_one_byte_patch() {
        let mut rom = base_test_rom();
        let rec = 0x0400;
        // 16-bit word at +0: bit 0..9 = 300 (0x12C), bit 9..16 = 45 (0x2D -> 0x2D << 9 = 0x5A00) => 0x5B2C
        rom[rec..rec + 2].copy_from_slice(&0x5B2Cu16.to_le_bytes());
        // 32-bit word at +4: bit 0 = true, bit 16..20 = 9, bit 24 = false, plus reserved bit 31 = 1 => 0x8009_0001
        rom[rec + 4..rec + 8].copy_from_slice(&0x8009_0001u32.to_le_bytes());
        // Signed i32 at +8: -42_000
        rom[rec + 8..rec + 12].copy_from_slice(&(-42_000i32).to_le_bytes());
        // Plain 1-byte bool at +12: 1
        rom[rec + 12] = 1;

        let profile = r#"
id = "crew-bits-test"
title = "Crew Bits"
game_code = "CRW1"
base_sha256 = "__SHA256__"

[signatures]
rom_size = 4096
checks = []

[tables.ships]
label = "Ships"
offset = 0x0400
record_size = 16
count = 1

[[tables.ships.fields]]
name = "code"
label = "Code"
kind = "u16"
offset = 0
length = 2
bits = [0, 9]

[[tables.ships.fields]]
name = "rank"
label = "Rank"
kind = "u8"
offset = 0
length = 2
bits = [9, 7]

[[tables.ships.fields]]
name = "flag_low"
label = "Flag Low"
kind = "bool"
offset = 4
length = 4
bits = [0, 1]

[[tables.ships.fields]]
name = "flag_mid"
label = "Flag Mid"
kind = "bool"
offset = 4
length = 4
bits = [3, 1]

[[tables.ships.fields]]
name = "tier"
label = "Tier"
kind = "u8"
offset = 4
length = 4
bits = [16, 4]

[[tables.ships.fields]]
name = "flag_high"
label = "Flag High"
kind = "bool"
offset = 4
length = 4
bits = [24, 1]

[[tables.ships.fields]]
name = "offset_signed"
label = "Offset"
kind = "i32"
offset = 8
length = 4
min = -100000
max = 100000

[[tables.ships.fields]]
name = "active"
label = "Active"
kind = "bool"
offset = 12
length = 1
"#;
        let adapter = test_rom_with_profile(&mut rom, profile);
        let record = adapter
            .read_entity(&rom, "ships", &EntityId::from("0"))
            .expect("read");
        assert_eq!(record.fields.get("code"), Some(&FieldValue::U16(300)));
        assert_eq!(record.fields.get("rank"), Some(&FieldValue::U8(45)));
        assert_eq!(record.fields.get("flag_low"), Some(&FieldValue::Bool(true)));
        assert_eq!(record.fields.get("tier"), Some(&FieldValue::U8(9)));
        assert_eq!(
            record.fields.get("flag_high"),
            Some(&FieldValue::Bool(false))
        );
        assert_eq!(
            record.fields.get("offset_signed"),
            Some(&FieldValue::I32(-42_000))
        );
        assert_eq!(record.fields.get("active"), Some(&FieldValue::Bool(true)));

        // Editing two fields sharing byte 1 of the 16-bit word (code flips bit 8: 300 -> 50) merges into ONE 2-byte BytePatch.
        let p16 = adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "ships".into(),
                    id: "0".into(),
                    changes: BTreeMap::from([
                        ("code".into(), FieldValue::U16(50)),
                        ("rank".into(), FieldValue::U8(100)),
                    ]),
                },
            )
            .expect("stage 16-bit");
        let expected_u16: u16 = 50 | (100u16 << 9);
        assert_eq!(
            p16,
            vec![BytePatch {
                offset: rec,
                bytes: expected_u16.to_le_bytes().to_vec(),
            }]
        );

        // Editing fields sharing byte 0 (flag_low + flag_mid) and upper bytes of the 32-bit word merges into ONE 4-byte BytePatch and keeps bit 31.
        let p32 = adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "ships".into(),
                    id: "0".into(),
                    changes: BTreeMap::from([
                        ("flag_low".into(), FieldValue::Bool(false)),
                        ("flag_mid".into(), FieldValue::Bool(true)),
                        ("tier".into(), FieldValue::U8(15)),
                        ("flag_high".into(), FieldValue::Bool(true)),
                    ]),
                },
            )
            .expect("stage 32-bit");
        let expected_u32: u32 = 0x8000_0000 | (1u32 << 3) | (15u32 << 16) | (1u32 << 24);
        assert_eq!(
            p32,
            vec![BytePatch {
                offset: rec + 4,
                bytes: expected_u32.to_le_bytes().to_vec(),
            }]
        );

        // Signed i32 stages negative value and rejects out-of-range.
        let pi32 = adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "ships".into(),
                    id: "0".into(),
                    changes: BTreeMap::from([("offset_signed".into(), FieldValue::I32(-99_999))]),
                },
            )
            .expect("stage i32");
        assert_eq!(
            pi32,
            vec![BytePatch {
                offset: rec + 8,
                bytes: (-99_999i32).to_le_bytes().to_vec(),
            }]
        );
        assert!(adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "ships".into(),
                    id: "0".into(),
                    changes: BTreeMap::from([("offset_signed".into(), FieldValue::I32(-200_000))]),
                },
            )
            .is_err());

        // Value too wide for its bits (512 > 9-bit max 511) is refused.
        assert!(adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "ships".into(),
                    id: "0".into(),
                    changes: BTreeMap::from([("code".into(), FieldValue::U16(512))]),
                },
            )
            .is_err());
    }

    #[test]
    fn gen3_member_field_bits_read_stage_and_locate() {
        let mut rom = base_test_rom();
        let rec = 0x0400;
        let members_at = 0x0800;
        rom[rec] = 0; // flags
        rom[rec + 1] = 1; // size
        rom[rec + 4..rec + 8]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR + members_at as u32).to_le_bytes());
        // Member 0 byte 0..2: bit 0..9 = 123, bit 9..16 = 50 (0x32 << 9 = 0x6400) => 0x647B
        rom[members_at..members_at + 2].copy_from_slice(&0x647Bu16.to_le_bytes());
        // Member 0 byte 2: bit 0..4 = 5, bit 7 = 1 => 0x85
        rom[members_at + 2] = 0x85;

        let profile = r#"
id = "crew-member-bits"
title = "Crew Member Bits"
game_code = "CRW1"
base_sha256 = "__SHA256__"

[signatures]
rom_size = 4096
checks = []

[tables.squads]
label = "Squads"
offset = 0x0400
record_size = 8
count = 1

[[tables.squads.fields]]
name = "crew_flags"
label = "Flags"
kind = "u8"
offset = 0
length = 1
readonly = true
technical = true

[[tables.squads.fields]]
name = "crew_size"
label = "Size"
kind = "u8"
offset = 1
length = 1
min = 1
max = 4

[[tables.squads.fields]]
name = "crew_ptr"
label = "Pointer"
kind = "gba_ptr"
offset = 4
length = 4
readonly = true
technical = true

[tables.squads.members]
prefix = "crew"
label = "Crew"
item_label = "Member"
ptr_field = "crew_ptr"
size_field = "crew_size"
flags_field = "crew_flags"
max_count = 4
valid_flags_mask = 0
groups = ["Basics"]

[[tables.squads.members.layouts]]
flags_value = 0
stride = 4
fields = { skill = 0, rank = 0, badge = 2, ready = 2 }

[[tables.squads.members.fields]]
name = "skill"
label = "Crew {slot} skill"
kind = "u16"
length = 2
bits = [0, 9]
member_group = "Basics"

[[tables.squads.members.fields]]
name = "rank"
label = "Crew {slot} rank"
kind = "u8"
length = 2
bits = [9, 7]
member_group = "Basics"

[[tables.squads.members.fields]]
name = "badge"
label = "Crew {slot} badge"
kind = "u8"
length = 1
bits = [0, 4]
member_group = "Basics"

[[tables.squads.members.fields]]
name = "ready"
label = "Crew {slot} ready"
kind = "bool"
length = 1
bits = [7, 1]
member_group = "Basics"
"#;
        let adapter = test_rom_with_profile(&mut rom, profile);
        let rec_val = adapter
            .read_entity(&rom, "squads", &EntityId::from("0"))
            .expect("read");
        assert_eq!(
            rec_val.fields.get("crew_0_skill"),
            Some(&FieldValue::U16(123))
        );
        assert_eq!(rec_val.fields.get("crew_0_rank"), Some(&FieldValue::U8(50)));
        assert_eq!(rec_val.fields.get("crew_0_badge"), Some(&FieldValue::U8(5)));
        assert_eq!(
            rec_val.fields.get("crew_0_ready"),
            Some(&FieldValue::Bool(true))
        );

        // Two member bitfields sharing a byte merge into one BytePatch, keeping untouched middle bits.
        let patches = adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "squads".into(),
                    id: "0".into(),
                    changes: BTreeMap::from([
                        ("crew_0_badge".into(), FieldValue::U8(9)),
                        ("crew_0_ready".into(), FieldValue::Bool(false)),
                    ]),
                },
            )
            .expect("stage member byte bits");
        assert_eq!(
            patches,
            vec![BytePatch {
                offset: members_at + 2,
                bytes: vec![0x09],
            }]
        );

        // Two member bitfields sharing a 16-bit word merge into one 2-byte BytePatch.
        let word_patches = adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "squads".into(),
                    id: "0".into(),
                    changes: BTreeMap::from([
                        ("crew_0_skill".into(), FieldValue::U16(200)),
                        ("crew_0_rank".into(), FieldValue::U8(60)),
                    ]),
                },
            )
            .expect("stage member word bits");
        let expected: u16 = 200 | (60u16 << 9);
        assert_eq!(
            word_patches,
            vec![BytePatch {
                offset: members_at,
                bytes: expected.to_le_bytes().to_vec(),
            }]
        );

        // locate_fields finds member bitfields at their byte offsets.
        let hits = adapter
            .locate_fields(
                &rom,
                std::slice::from_ref(&(members_at + 2..members_at + 3)),
            )
            .expect("locate");
        let names: BTreeSet<&str> = hits.iter().map(|h| h.field.as_str()).collect();
        assert_eq!(names, BTreeSet::from(["crew_0_badge", "crew_0_ready"]));

        // Invalid or overlapping MemberField bits are rejected at profile load.
        let bad_overlap = profile.replace("bits = [7, 1]", "bits = [3, 1]");
        let sha = GbaPlatformAdapter::new()
            .probe_header(&rom)
            .expect("probe")
            .sha256;
        assert!(Gen3Adapter::from_toml(&bad_overlap.replace("__SHA256__", &sha)).is_err());
        let bad_width = profile.replace("bits = [7, 1]", "bits = [7, 2]");
        assert!(Gen3Adapter::from_toml(&bad_width.replace("__SHA256__", &sha)).is_err());
    }

    #[test]
    fn gen3_scaled_int_encodes_smallest_raw_keeps_unchanged_raw_and_shows_over_max_raw() {
        use crate::sdk::ScaledIntValue;

        let mut rom = base_test_rom();
        let rec = 0x0400;
        // Record 0 has raw = 100 (display = 12, whereas smallest raw for 12 is 99).
        rom[rec..rec + 2].copy_from_slice(&100u16.to_le_bytes());
        // Record 1 has raw = 300 (> raw_max 255).
        rom[rec + 4..rec + 6].copy_from_slice(&300u16.to_le_bytes());

        let profile = r#"
id = "crew-scaled-test"
title = "Crew Scaled"
game_code = "CRW1"
base_sha256 = "__SHA256__"

[signatures]
rom_size = 4096
checks = []

[tables.ships]
label = "Ships"
offset = 0x0400
record_size = 4
count = 2

[[tables.ships.fields]]
name = "strength"
label = "Strength"
kind = "scaled_int"
offset = 0
length = 2
raw_max = 255
display_max = 31

[[tables.ships.fields]]
name = "rank"
label = "Rank"
kind = "u8"
offset = 2
length = 1
min = 0
max = 99
"#;
        let adapter = test_rom_with_profile(&mut rom, profile);

        // Record 0 reads display = Some(12), raw = Some(100).
        let r0 = adapter
            .read_entity(&rom, "ships", &EntityId::from("0"))
            .expect("read 0");
        assert_eq!(
            r0.fields.get("strength"),
            Some(&FieldValue::ScaledInt(ScaledIntValue {
                display: Some(12),
                raw: Some(100),
            }))
        );

        // Sending display=12 without raw keeps unchanged raw=100 untouched (no churn to 99!).
        let noop_patches = adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "ships".into(),
                    id: "0".into(),
                    changes: BTreeMap::from([(
                        "strength".into(),
                        FieldValue::ScaledInt(ScaledIntValue {
                            display: Some(12),
                            raw: None,
                        }),
                    )]),
                },
            )
            .expect("unchanged display must succeed");
        assert!(
            noop_patches.is_empty(),
            "must not rewrite unchanged raw 100"
        );

        // Record 1 reads raw = 300 > 255 with display = None without guessing or clamping.
        let r1 = adapter
            .read_entity(&rom, "ships", &EntityId::from("1"))
            .expect("read 1");
        assert_eq!(
            r1.fields.get("strength"),
            Some(&FieldValue::ScaledInt(ScaledIntValue {
                display: None,
                raw: Some(300),
            }))
        );

        // Editing an unrelated sibling field (or echoing untouched raw=300) preserves raw=300 cleanly.
        let sibling_patches = adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "ships".into(),
                    id: "1".into(),
                    changes: BTreeMap::from([
                        ("rank".into(), FieldValue::U8(7)),
                        (
                            "strength".into(),
                            FieldValue::ScaledInt(ScaledIntValue {
                                display: None,
                                raw: Some(300),
                            }),
                        ),
                    ]),
                },
            )
            .expect("sibling edit with untouched over-max scaled int must succeed");
        assert_eq!(
            sibling_patches,
            vec![BytePatch {
                offset: rec + 6,
                bytes: vec![7],
            }]
        );

        // New write with raw > raw_max (300 on record 0) is refused, and {} / conflicting {display, raw} are refused.
        for bad in [
            ScaledIntValue {
                display: None,
                raw: None,
            },
            ScaledIntValue {
                display: None,
                raw: Some(256),
            },
            ScaledIntValue {
                display: Some(32),
                raw: None,
            },
            ScaledIntValue {
                display: Some(10),
                raw: Some(255),
            },
        ] {
            assert!(
                adapter
                    .apply_stage(
                        &rom,
                        &StagedEdit {
                            schema_id: "ships".into(),
                            id: "0".into(),
                            changes: BTreeMap::from([(
                                "strength".into(),
                                FieldValue::ScaledInt(bad),
                            )]),
                        },
                    )
                    .is_err(),
                "must refuse {bad:?}"
            );
        }

        // Verify ALL 32 display values 0..=31 encode to exact smallest raw and round-trip cleanly.
        let base_sha = GbaPlatformAdapter::new()
            .probe_header(&rom)
            .expect("probe")
            .sha256;
        let base = BaseProvenance {
            sha256: &base_sha,
            rom: &rom,
        };
        for d in 0u32..=31 {
            // Start from record 1 (raw=300) so every d in 0..=31 is a genuine change.
            let patches = adapter
                .apply_stage_with_base(
                    &rom,
                    &StagedEdit {
                        schema_id: "ships".into(),
                        id: "1".into(),
                        changes: BTreeMap::from([(
                            "strength".into(),
                            FieldValue::ScaledInt(ScaledIntValue {
                                display: Some(d),
                                raw: None,
                            }),
                        )]),
                    },
                    Some(base),
                )
                .expect("stage display");
            let mut copy = rom.clone();
            for p in &patches {
                copy[p.offset..p.offset + p.bytes.len()].copy_from_slice(&p.bytes);
            }
            let expected_raw = (d * 255).div_ceil(31);
            let stored_raw = u16::from_le_bytes([copy[rec + 4], copy[rec + 5]]) as u32;
            assert_eq!(stored_raw, expected_raw, "display={d}");
            assert_eq!((stored_raw * 31) / 255, d, "floor inverse for display={d}");
            if expected_raw > 0 {
                assert!(
                    ((expected_raw - 1) * 31) / 255 < d,
                    "raw must be smallest for display={d}"
                );
            }
            let back = adapter
                .read_entity(&copy, "ships", &EntityId::from("1"))
                .expect("read back");
            assert_eq!(
                back.fields.get("strength"),
                Some(&FieldValue::ScaledInt(ScaledIntValue {
                    display: Some(d),
                    raw: Some(expected_raw),
                }))
            );
        }
    }

    #[test]
    fn gen3_bitset_round_trips_and_enforces_min_and_max_selected() {
        let mut rom = base_test_rom();
        let rec = 0x0400;
        // Declared bits: 0, 1, 2, 3. Reserved bit 7 is set (0x80) and must be preserved!
        rom[rec] = 0b1000_0101;

        let profile = r#"
id = "crew-bitset-test"
title = "Crew Bitset"
game_code = "CRW1"
base_sha256 = "__SHA256__"

[signatures]
rom_size = 4096
checks = []

[tables.ships]
label = "Ships"
offset = 0x0400
record_size = 4
count = 1

[[tables.ships.fields]]
name = "certs"
label = "Certifications"
kind = "bitset"
offset = 0
length = 1
min_selected = 1
max_selected = 2
flags = [
  { bit = 0, label = "Rigging" },
  { bit = 1, label = "Navigation" },
  { bit = 2, label = "Signal" },
  { bit = 3, label = "Repair" },
]

[[tables.ships.fields]]
name = "ready"
label = "Ready"
kind = "bool"
offset = 0
length = 1
bits = [6, 1]
"#;
        let adapter = test_rom_with_profile(&mut rom, profile);
        let read = adapter
            .read_entity(&rom, "ships", &EntityId::from("0"))
            .expect("read");
        assert_eq!(read.fields.get("certs"), Some(&FieldValue::Bitset(0b0101)));
        assert_eq!(read.fields.get("ready"), Some(&FieldValue::Bool(false)));

        // Valid write preserves undeclared bit 7, and Bitset + Bool sharing a byte merge into ONE BytePatch.
        let patches = adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "ships".into(),
                    id: "0".into(),
                    changes: BTreeMap::from([
                        ("certs".into(), FieldValue::Bitset(0b1010)),
                        ("ready".into(), FieldValue::Bool(true)),
                    ]),
                },
            )
            .expect("stage valid bitset and shared bool");
        assert_eq!(
            patches,
            vec![BytePatch {
                offset: rec,
                bytes: vec![0b1100_1010],
            }]
        );

        // Enforce min_selected (0), max_selected (3 bits), and unknown bits (bit 4).
        for bad in [0u32, 0b0111, 0b1_0001] {
            assert!(
                adapter
                    .apply_stage(
                        &rom,
                        &StagedEdit {
                            schema_id: "ships".into(),
                            id: "0".into(),
                            changes: BTreeMap::from([("certs".into(), FieldValue::Bitset(bad))]),
                        },
                    )
                    .is_err(),
                "must refuse bitset {bad:#b}"
            );
        }
    }

    #[test]
    fn gen3_ordered_list_round_trips_locates_names_and_enforces_gapless_min_max_bounds() {
        let mut rom = base_test_rom();
        let rec = 0x0400;
        let members_at = 0x0800;
        rom[rec] = 0; // flags
        rom[rec + 1] = 1; // size
        rom[rec + 4..rec + 8]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR + members_at as u32).to_le_bytes());
        // Member 0 skills list at members_at + 0..8: [1, 0, 2, 0] (interior gap preserved on read, trailing 0 stripped!).
        rom[members_at..members_at + 2].copy_from_slice(&1u16.to_le_bytes());
        rom[members_at + 2..members_at + 4].copy_from_slice(&0u16.to_le_bytes());
        rom[members_at + 4..members_at + 6].copy_from_slice(&2u16.to_le_bytes());
        rom[members_at + 6..members_at + 8].copy_from_slice(&0u16.to_le_bytes());

        let profile = r#"
id = "crew-list-test"
title = "Crew List"
game_code = "CRW1"
base_sha256 = "__SHA256__"

[signatures]
rom_size = 4096
checks = []

[name_lists.skills]
labels = ["None", "Strike", "Guard", "Dash", "Brace"]

[tables.squads]
label = "Squads"
offset = 0x0400
record_size = 8
count = 1

[[tables.squads.fields]]
name = "crew_flags"
label = "Flags"
kind = "u8"
offset = 0
length = 1
readonly = true
technical = true

[[tables.squads.fields]]
name = "crew_size"
label = "Size"
kind = "u8"
offset = 1
length = 1
min = 1
max = 4

[[tables.squads.fields]]
name = "crew_ptr"
label = "Pointer"
kind = "gba_ptr"
offset = 4
length = 4
readonly = true
technical = true

[tables.squads.members]
prefix = "crew"
label = "Crew"
item_label = "Member"
ptr_field = "crew_ptr"
size_field = "crew_size"
flags_field = "crew_flags"
max_count = 4
valid_flags_mask = 0
groups = ["Skills"]

[[tables.squads.members.layouts]]
flags_value = 0
stride = 8
fields = { skills = 0 }

[[tables.squads.members.fields]]
name = "skills"
label = "Crew {slot} skills"
short_label = "Skills"
member_group = "Skills"
kind = "list"
item_kind = "u16"
item_length = 2
min_len = 1
max_len = 4
item_min = 1
item_max = 4
empty_value = 0
gapless = true
unique = true
names = "skills"
"#;
        let adapter = test_rom_with_profile(&mut rom, profile);

        // Read preserves interior gap [1, 0, 2] and strips trailing empty 0.
        let view = adapter
            .view_entity(&rom, "squads", &EntityId::from("0"))
            .expect("view");
        assert_eq!(
            view.record.fields.get("crew_0_skills"),
            Some(&FieldValue::List(vec![
                FieldValue::U16(1),
                FieldValue::U16(0),
                FieldValue::U16(2),
            ]))
        );

        // Write valid 2-item list writes full 8-byte fixed span with trailing 0 padding.
        let patches = adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "squads".into(),
                    id: "0".into(),
                    changes: BTreeMap::from([(
                        "crew_0_skills".into(),
                        FieldValue::List(vec![FieldValue::U16(3), FieldValue::U16(1)]),
                    )]),
                },
            )
            .expect("stage valid list");
        let mut expected_bytes = Vec::new();
        for v in [3u16, 1, 0, 0] {
            expected_bytes.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(
            patches,
            vec![BytePatch {
                offset: members_at,
                bytes: expected_bytes,
            }]
        );

        let mut modified = rom.clone();
        modified[members_at..members_at + 8].copy_from_slice(&patches[0].bytes);
        let after = adapter
            .view_entity(&modified, "squads", &EntityId::from("0"))
            .expect("view after");
        assert_eq!(
            after.record.fields.get("crew_0_skills"),
            Some(&FieldValue::List(vec![
                FieldValue::U16(3),
                FieldValue::U16(1),
            ]))
        );
        assert_eq!(
            after.names.get("crew_0_skills").map(String::as_str),
            Some("Dash, Strike")
        );

        // locate_fields maps the full 8-byte list span (even the trailing padded slot at +6..+8).
        let hits = adapter
            .locate_fields(
                &modified,
                std::slice::from_ref(&(members_at + 6..members_at + 8)),
            )
            .expect("locate");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].field, "crew_0_skills");
        assert_eq!(hits[0].bytes, members_at..members_at + 8);

        // Enforce min_len, max_len, gapless, unique, item bounds, and reject nested list items.
        for bad_items in [
            vec![],
            vec![
                FieldValue::U16(1),
                FieldValue::U16(2),
                FieldValue::U16(3),
                FieldValue::U16(4),
                FieldValue::U16(1),
            ],
            vec![FieldValue::U16(0), FieldValue::U16(2)],
            vec![FieldValue::U16(2), FieldValue::U16(2)],
            vec![FieldValue::U16(5)],
            vec![FieldValue::List(vec![FieldValue::U16(1)])],
        ] {
            assert!(
                adapter
                    .apply_stage(
                        &rom,
                        &StagedEdit {
                            schema_id: "squads".into(),
                            id: "0".into(),
                            changes: BTreeMap::from([(
                                "crew_0_skills".into(),
                                FieldValue::List(bad_items.clone()),
                            )]),
                        },
                    )
                    .is_err(),
                "must refuse {bad_items:?}"
            );
        }

        // Profile load rejects nested list (item_kind = "list").
        let nested_profile = profile.replace(r#"item_kind = "u16""#, r#"item_kind = "list""#);
        let sha = GbaPlatformAdapter::new()
            .probe_header(&rom)
            .expect("probe")
            .sha256;
        assert!(Gen3Adapter::from_toml(&nested_profile.replace("__SHA256__", &sha)).is_err());

        // P1-1: trailing empty_value slots cannot bypass min_len on either gapless=false or gapless=true (without item_min).
        let gapped_profile = profile.replace("gapless = true", "gapless = false");
        let gapped_adapter = test_rom_with_profile(&mut rom, &gapped_profile);
        assert!(gapped_adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "squads".into(),
                    id: "0".into(),
                    changes: BTreeMap::from([(
                        "crew_0_skills".into(),
                        FieldValue::List(vec![FieldValue::U16(0)]),
                    )]),
                },
            )
            .is_err());
        let no_min_profile = profile
            .replace("min_len = 1\n", "min_len = 2\n")
            .replace("item_min = 1\n", "");
        let no_min_adapter = test_rom_with_profile(&mut rom, &no_min_profile);
        assert!(no_min_adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "squads".into(),
                    id: "0".into(),
                    changes: BTreeMap::from([(
                        "crew_0_skills".into(),
                        FieldValue::List(vec![FieldValue::U16(3), FieldValue::U16(0)]),
                    )]),
                },
            )
            .is_err());
    }

    #[test]
    fn profile_rejects_oversized_member_stride_and_unknown_link_schema() {
        let (_, adapter) = synthetic_emerald_fixture();

        // P2-1: oversized layout.stride (> rom_size or max_count * stride overflow/exceeds rom_size).
        for bad_stride in [usize::MAX, adapter.profile().signatures.rom_size + 1, 1024] {
            let mut profile = adapter.profile().clone();
            let members = profile
                .tables
                .records
                .get_mut("trainers")
                .expect("table")
                .members
                .as_mut()
                .expect("members");
            members.layouts[0].stride = bad_stride;
            assert!(
                Gen3Adapter::from_profile(profile).is_err(),
                "stride {bad_stride} must be rejected"
            );
        }

        // P2-2: unknown or empty link_schema rejected on both ProfileField and MemberField.
        for bad_link in ["", "nonexistent"] {
            let mut p_top = adapter.profile().clone();
            p_top
                .tables
                .records
                .get_mut("trainers")
                .expect("table")
                .fields[1]
                .link_schema = Some(bad_link.into());
            assert!(
                Gen3Adapter::from_profile(p_top).is_err(),
                "top link_schema '{bad_link}' must be rejected"
            );

            let mut p_mem = adapter.profile().clone();
            p_mem
                .tables
                .records
                .get_mut("trainers")
                .expect("table")
                .members
                .as_mut()
                .expect("members")
                .fields[0]
                .link_schema = Some(bad_link.into());
            assert!(
                Gen3Adapter::from_profile(p_mem).is_err(),
                "member link_schema '{bad_link}' must be rejected"
            );
        }

        // Valid link_schema targeting an existing table is accepted.
        let mut p_ok = adapter.profile().clone();
        p_ok.tables
            .records
            .get_mut("trainers")
            .expect("table")
            .fields[1]
            .link_schema = Some("trainers".into());
        assert!(Gen3Adapter::from_profile(p_ok).is_ok());

        // P2-3: min/max on non-integer field kinds (e.g. gen3_text / gba_ptr) are rejected.
        let mut p_bad_min = adapter.profile().clone();
        let name_field = p_bad_min
            .tables
            .records
            .get_mut("trainers")
            .expect("table")
            .fields
            .iter_mut()
            .find(|f| f.name == "trainer_name")
            .expect("trainer_name");
        name_field.min = Some(1);
        assert!(
            Gen3Adapter::from_profile(p_bad_min).is_err(),
            "min on non-integer kind must be rejected"
        );
    }

    /// Clean-room 4-trainer fixture derived from the built-in profile covering layouts 0..=3.
    fn four_layout_practice_fixture() -> (Vec<u8>, Gen3Adapter) {
        let mut rom = vec![0u8; 0x1000];
        rom[0xA0..0xB3].copy_from_slice(b"POKEMON EMERBPEE01\x96");
        rom[0xBD] = crate::homebrew_fixture::compute_header_checksum(&rom);

        // Trainer 0 is the 0x0400 sentinel; trainers 1..=4 cover party_flags 0..=3 at 0x0700..=0x07C0.
        let names = ["REX", "VENA", "KORA", "NIRA"];
        for (idx, (flags, name)) in (0u8..4).zip(names).enumerate() {
            let tid = idx + 1;
            let t = 0x0400 + tid * 40;
            let party_off = 0x0700 + idx * 0x40;
            rom[t] = flags;
            rom[t + 1] = 1;
            rom[t + 4..t + 16].copy_from_slice(&encode_gen3_text(name, 12).expect("name"));
            rom[t + 32] = 1;
            rom[t + 36..t + 40]
                .copy_from_slice(&(GBA_ROM_BASE_ADDR + party_off as u32).to_le_bytes());

            // Common header across all 4 layouts: iv at +0, lvl at +2, species at +4.
            let iv_raw: u16 = if flags == 0 { 100 } else { 300 };
            rom[party_off..party_off + 2].copy_from_slice(&iv_raw.to_le_bytes());
            rom[party_off + 2] = 15 + flags;
            rom[party_off + 4..party_off + 6].copy_from_slice(&1u16.to_le_bytes());
            match flags {
                1 => {
                    rom[party_off + 6..party_off + 8].copy_from_slice(&1u16.to_le_bytes());
                    rom[party_off + 8..party_off + 10].copy_from_slice(&2u16.to_le_bytes());
                }
                2 => {
                    rom[party_off + 6..party_off + 8].copy_from_slice(&13u16.to_le_bytes());
                }
                3 => {
                    rom[party_off + 6..party_off + 8].copy_from_slice(&19u16.to_le_bytes());
                    rom[party_off + 8..party_off + 10].copy_from_slice(&3u16.to_le_bytes());
                    rom[party_off + 10..party_off + 12].copy_from_slice(&4u16.to_le_bytes());
                }
                _ => {}
            }
        }

        for (i, name) in ["SCOUT", "GUARD", "MEDIC"].into_iter().enumerate() {
            let at = CLASS_NAMES_AT + i * 13;
            rom[at..at + 13].copy_from_slice(&encode_gen3_text(name, 13).expect("class"));
        }
        for (i, name) in ["NONE", "FOXPUP", "CRAB"].into_iter().enumerate() {
            let at = SPECIES_NAMES_AT + i * 11;
            rom[at..at + 11].copy_from_slice(&encode_gen3_text(name, 11).expect("species"));
        }

        let header = GbaPlatformAdapter::new().probe_header(&rom).expect("probe");
        let mut profile: Gen3Profile =
            toml::from_str(EMERALD_EN_1_0_TOML).expect("parse emerald toml");
        profile.id = "synthetic-four-layouts".into();
        profile.base_sha256 = header.sha256;
        profile.signatures.rom_size = rom.len();
        profile.free_space.clear();
        profile.signatures.checks[2] = SignatureCheck {
            name: "trainer_table_sentinel".into(),
            offset: 0x0400,
            expected_hex: "00000000".into(),
        };
        let trainers = profile
            .tables
            .records
            .get_mut("trainers")
            .expect("trainers");
        trainers.offset = 0x0400;
        trainers.count = 5;
        place_name_tables(&mut profile, CLASS_NAMES_AT, SPECIES_NAMES_AT);
        place_picture_tables(&mut profile, PICTURE_TABLES_AT);
        profile.tables.maps = None;
        profile.tables.map_events = None;

        let adapter = Gen3Adapter::from_profile(profile).expect("adapter");
        (rom, adapter)
    }

    #[test]
    fn gen3_reads_stages_and_locates_member_iv_moves_and_held_item_across_all_four_layouts() {
        let (rom, adapter) = four_layout_practice_fixture();
        let schema = adapter
            .schemas()
            .iter()
            .find(|s| s.id == "trainers")
            .expect("trainers schema");
        let members = schema.members.as_ref().expect("member schema");
        assert_eq!(members.groups, ["Basics", "Moves", "Item", "Strength"]);

        let field = |name: &str| {
            schema
                .fields
                .iter()
                .find(|f| f.name == name)
                .unwrap_or_else(|| panic!("missing field {name}"))
        };
        assert_eq!(
            field("party_0_species").display.member_group.as_deref(),
            Some("Basics")
        );
        assert_eq!(
            field("party_0_lvl").display.member_group.as_deref(),
            Some("Basics")
        );
        assert_eq!(
            field("party_0_moves").display.member_group.as_deref(),
            Some("Moves")
        );
        assert_eq!(
            field("party_0_held_item").display.member_group.as_deref(),
            Some("Item")
        );
        assert_eq!(
            field("party_0_iv").display.member_group.as_deref(),
            Some("Strength")
        );
        assert_eq!(
            field("party_0_iv").display.short_label.as_deref(),
            Some("IVs, all stats")
        );
        assert_eq!(
            field("party_0_evs").display.member_group.as_deref(),
            Some("Strength")
        );

        // Layout 0 (trainer 1): iv=100 (display 12), no moves, no held_item, evs NotStored.
        let t1 = adapter
            .view_entity(&rom, "trainers", &"1".into())
            .expect("t1");
        assert_eq!(
            t1.record.fields.get("party_0_iv"),
            Some(&FieldValue::ScaledInt(crate::sdk::ScaledIntValue {
                display: Some(12),
                raw: Some(100),
            }))
        );
        assert!(matches!(
            t1.availability.get("party_0_moves"),
            Some(crate::sdk::FieldAvailability::CanBeStored { reason, .. }) if !reason.is_empty()
        ));
        assert!(matches!(
            t1.availability.get("party_0_held_item"),
            Some(crate::sdk::FieldAvailability::CanBeStored { reason, .. }) if !reason.is_empty()
        ));
        assert!(matches!(
            t1.availability.get("party_0_evs"),
            Some(crate::sdk::FieldAvailability::NotStored { reason }) if !reason.is_empty()
        ));

        // Unchanged scaled display value (12) must never rewrite raw 100.
        let noop_patches = adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: "1".into(),
                    changes: BTreeMap::from([(
                        "party_0_iv".into(),
                        FieldValue::ScaledInt(crate::sdk::ScaledIntValue {
                            display: Some(12),
                            raw: None,
                        }),
                    )]),
                },
            )
            .expect("noop iv");
        assert!(noop_patches.is_empty());

        // Changing display to 31 writes raw 255 at 0x0700..0x0702.
        let iv_patches = adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: "1".into(),
                    changes: BTreeMap::from([(
                        "party_0_iv".into(),
                        FieldValue::ScaledInt(crate::sdk::ScaledIntValue {
                            display: Some(31),
                            raw: None,
                        }),
                    )]),
                },
            )
            .expect("stage iv");
        assert_eq!(
            iv_patches,
            vec![BytePatch {
                offset: 0x0700,
                bytes: 255u16.to_le_bytes().to_vec(),
            }]
        );

        // Layout 1 (trainer 2): raw IV 300 > 255 shown raw without guessing; moves at +6..+14; held_item CanBeStored.
        let t2 = adapter
            .view_entity(&rom, "trainers", &"2".into())
            .expect("t2");
        assert_eq!(
            t2.record.fields.get("party_0_iv"),
            Some(&FieldValue::ScaledInt(crate::sdk::ScaledIntValue {
                display: None,
                raw: Some(300),
            }))
        );
        assert_eq!(
            t2.record.fields.get("party_0_moves"),
            Some(&FieldValue::List(vec![
                FieldValue::U16(1),
                FieldValue::U16(2)
            ]))
        );
        assert!(!t2.availability.contains_key("party_0_moves"));
        assert!(matches!(
            t2.availability.get("party_0_held_item"),
            Some(crate::sdk::FieldAvailability::CanBeStored { .. })
        ));
        let l1_patches = adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: "2".into(),
                    changes: BTreeMap::from([(
                        "party_0_moves".into(),
                        FieldValue::List(vec![FieldValue::U16(5)]),
                    )]),
                },
            )
            .expect("stage layout 1 moves");
        assert_eq!(l1_patches[0].offset, 0x0740 + 6);
        assert_eq!(l1_patches[0].bytes, [5, 0, 0, 0, 0, 0, 0, 0]);

        // Layout 2 (trainer 3): held_item at +6..+8; moves CanBeStored.
        let t3 = adapter
            .view_entity(&rom, "trainers", &"3".into())
            .expect("t3");
        assert_eq!(
            t3.record.fields.get("party_0_held_item"),
            Some(&FieldValue::U16(13))
        );
        assert!(!t3.availability.contains_key("party_0_held_item"));
        assert!(matches!(
            t3.availability.get("party_0_moves"),
            Some(crate::sdk::FieldAvailability::CanBeStored { .. })
        ));
        let l2_patches = adapter
            .apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: "3".into(),
                    changes: BTreeMap::from([("party_0_held_item".into(), FieldValue::U16(42))]),
                },
            )
            .expect("stage layout 2 held_item");
        assert_eq!(
            l2_patches,
            vec![BytePatch {
                offset: 0x0780 + 6,
                bytes: 42u16.to_le_bytes().to_vec(),
            }]
        );

        // Layout 3 (trainer 4): held_item at +6..+8 AND moves at +8..+16.
        let t4 = adapter
            .view_entity(&rom, "trainers", &"4".into())
            .expect("t4");
        assert_eq!(
            t4.record.fields.get("party_0_held_item"),
            Some(&FieldValue::U16(19))
        );
        assert_eq!(
            t4.record.fields.get("party_0_moves"),
            Some(&FieldValue::List(vec![
                FieldValue::U16(3),
                FieldValue::U16(4)
            ]))
        );
        assert!(!t4.availability.contains_key("party_0_held_item"));
        assert!(!t4.availability.contains_key("party_0_moves"));

        // locate_fields maps iv, held_item, and moves across layouts with exact byte spans.
        let hits = adapter
            .locate_fields(
                &rom,
                &[
                    0x0700..0x0702,
                    0x0746..0x074E,
                    0x0786..0x0788,
                    0x07C6..0x07C8,
                    0x07C8..0x07D0,
                ],
            )
            .expect("locate member fields");
        let located: Vec<(&str, &str, Range<usize>)> = hits
            .iter()
            .map(|h| (h.id.as_str(), h.field.as_str(), h.bytes.clone()))
            .collect();
        assert_eq!(
            located,
            vec![
                ("1", "party_0_iv", 0x0700..0x0702),
                ("2", "party_0_moves", 0x0746..0x074E),
                ("3", "party_0_held_item", 0x0786..0x0788),
                ("4", "party_0_moves", 0x07C8..0x07D0),
                ("4", "party_0_held_item", 0x07C6..0x07C8),
            ]
        );
    }

    #[test]
    fn gen3_reads_stages_and_locates_trainer_bag_items_double_battle_and_ai_flags() {
        let (rom, adapter) = four_layout_practice_fixture();
        let before = adapter
            .read_entity(&rom, "trainers", &"1".into())
            .expect("read trainer 1");
        assert_eq!(before.fields.get("items"), Some(&FieldValue::List(vec![])));
        assert_eq!(
            before.fields.get("double_battle"),
            Some(&FieldValue::Bool(false))
        );
        assert_eq!(before.fields.get("ai_flags"), Some(&FieldValue::Bitset(0)));

        let ai_mask = (1u32 << 0) | (1u32 << 2) | (1u32 << 7) | (1u32 << 29);
        let edit = StagedEdit {
            schema_id: "trainers".into(),
            id: "1".into(),
            changes: BTreeMap::from([
                (
                    "items".into(),
                    FieldValue::List(vec![FieldValue::U16(13), FieldValue::U16(19)]),
                ),
                ("double_battle".into(), FieldValue::Bool(true)),
                ("ai_flags".into(), FieldValue::Bitset(ai_mask)),
            ]),
        };
        let patches = adapter.apply_stage(&rom, &edit).expect("stage top fields");
        let t1 = 0x0400 + 40;
        let mut modified = rom.clone();
        for patch in &patches {
            modified[patch.offset..patch.offset + patch.bytes.len()].copy_from_slice(&patch.bytes);
        }
        let after = adapter
            .read_entity(&modified, "trainers", &"1".into())
            .expect("read modified");
        assert_eq!(
            after.fields.get("items"),
            Some(&FieldValue::List(vec![
                FieldValue::U16(13),
                FieldValue::U16(19)
            ]))
        );
        assert_eq!(
            after.fields.get("double_battle"),
            Some(&FieldValue::Bool(true))
        );
        assert_eq!(
            after.fields.get("ai_flags"),
            Some(&FieldValue::Bitset(ai_mask))
        );

        let hits = adapter
            .locate_fields(
                &modified,
                &[t1 + 16..t1 + 24, t1 + 24..t1 + 25, t1 + 28..t1 + 32],
            )
            .expect("locate top fields");
        let located: Vec<(&str, Range<usize>)> = hits
            .iter()
            .map(|h| (h.field.as_str(), h.bytes.clone()))
            .collect();
        assert_eq!(
            located,
            vec![
                ("items", t1 + 16..t1 + 24),
                ("double_battle", t1 + 24..t1 + 25),
                ("ai_flags", t1 + 28..t1 + 32),
            ]
        );

        // Out-of-range item ID and undeclared AI bit are refused.
        assert!(matches!(
            adapter.apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: "1".into(),
                    changes: BTreeMap::from([(
                        "items".into(),
                        FieldValue::List(vec![FieldValue::U16(377)]),
                    )]),
                },
            ),
            Err(AdapterError::ConstraintViolation { .. })
        ));
        assert!(matches!(
            adapter.apply_stage(
                &rom,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: "1".into(),
                    changes: BTreeMap::from([("ai_flags".into(), FieldValue::Bitset(1 << 15))]),
                },
            ),
            Err(AdapterError::ConstraintViolation { .. })
        ));
    }

    #[test]
    #[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
    fn emerald_rom_verifies_e4_trainer_member_fields_and_name_lists_without_printing_retail_data() {
        let (rom, adapter) = retail_emerald();
        let header = GbaPlatformAdapter::new().probe_header(&rom).expect("probe");
        assert!(adapter.match_rom(&header, &rom).is_matched());

        let ids: Vec<EntityId> = (0..855).map(|id: u32| id.to_string().into()).collect();
        let mut layout_counts = [0usize; 4];
        let (mut with_bag, mut doubles, mut with_ai) = (0usize, 0usize, 0usize);
        for view in adapter.view_entities(&rom, "trainers", &ids) {
            let view = view.expect("view trainer");
            let Some(FieldValue::U8(size)) = view.record.fields.get("party_size") else {
                panic!("missing party_size");
            };
            let Some(FieldValue::U8(flags)) = view.record.fields.get("party_flags") else {
                panic!("missing party_flags");
            };
            let Some(FieldValue::List(bag)) = view.record.fields.get("items") else {
                panic!("missing items");
            };
            assert!(bag.len() <= 4);
            if !bag.is_empty() {
                with_bag += 1;
            }
            if matches!(
                view.record.fields.get("double_battle"),
                Some(FieldValue::Bool(true))
            ) {
                doubles += 1;
            }
            if matches!(view.record.fields.get("ai_flags"), Some(FieldValue::Bitset(bits)) if *bits != 0)
            {
                with_ai += 1;
            }
            if *size > 0 {
                layout_counts[usize::from(flags & 3)] += 1;
            }
            for slot in 0..*size {
                let Some(FieldValue::ScaledInt(iv)) =
                    view.record.fields.get(&format!("party_{slot}_iv"))
                else {
                    panic!("missing iv");
                };
                assert!(iv.raw.is_some_and(|r| r <= 255) && iv.display.is_some());
                assert!(matches!(
                    view.availability.get(&format!("party_{slot}_evs")),
                    Some(crate::sdk::FieldAvailability::NotStored { .. })
                ));
                let moves_key = format!("party_{slot}_moves");
                if flags & 1 != 0 {
                    let Some(FieldValue::List(moves)) = view.record.fields.get(&moves_key) else {
                        panic!("missing custom moves");
                    };
                    assert!((1..=4).contains(&moves.len()));
                } else {
                    assert!(matches!(
                        view.availability.get(&moves_key),
                        Some(crate::sdk::FieldAvailability::CanBeStored { .. })
                    ));
                }
                let item_key = format!("party_{slot}_held_item");
                if flags & 2 != 0 {
                    assert!(matches!(
                        view.record.fields.get(&item_key),
                        Some(FieldValue::U16(id)) if *id <= 376
                    ));
                } else {
                    assert!(matches!(
                        view.availability.get(&item_key),
                        Some(crate::sdk::FieldAvailability::CanBeStored { .. })
                    ));
                }
            }
        }
        assert!(layout_counts.iter().all(|&n| n > 0));
        assert!(with_bag > 0 && doubles > 0 && with_ai > 0);

        let moves = adapter.name_list(&rom, "moves").expect("moves");
        assert_eq!(moves.len(), 355);
        assert!(moves.iter().skip(1).all(|e| e.detail.is_some()));

        let items = adapter.name_list(&rom, "items").expect("items");
        assert_eq!(items.len(), 377);
        assert_eq!(items[0].name, "None");
        assert_eq!(items[0].detail, None);
        assert!(items.iter().skip(1).any(|e| e.detail.is_some()));

        let natures = adapter.name_list(&rom, "natures").expect("natures");
        assert_eq!(natures.len(), 25);
        assert!(natures.iter().all(|e| e.detail.is_some()));

        let types = adapter.name_list(&rom, "types").expect("types");
        assert_eq!(types.len(), 18);
    }

    #[test]
    fn verify_table_integrity_accepts_verified_repoint_into_free_space() {
        use crate::adapters::gen3::upgrades::tests::{
            apply_patches, default_free_space, upgrade_fixture, FREE_START,
        };

        let (base, sha, adapter) = upgrade_fixture(default_free_space());
        let platform = GbaPlatformAdapter::new();
        let prov = BaseProvenance {
            sha256: &sha,
            rom: &base,
        };

        // 1) In-place unshared upgrade (0 -> 2, same ptr) passes Layer 2 matching and follow-up edits.
        let in_place_patches = adapter
            .stage_edit_with_base(
                &base,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("1"),
                    changes: BTreeMap::from([("party_has_items".into(), FieldValue::Bool(true))]),
                },
                Some(prov),
            )
            .expect("stage in-place upgrade");
        let in_place_rom = apply_patches(&base, &in_place_patches);
        let h_in_place = platform.probe_header(&in_place_rom).expect("probe");
        assert!(adapter
            .match_rom_with_base(&h_in_place, &in_place_rom, Some(prov))
            .is_matched());

        // 2) Verified repoint into [[free_space]] (0 -> 1, stride 8 -> 16) passes Layer 2 matching.
        let repoint_patches = adapter
            .stage_edit_with_base(
                &base,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("1"),
                    changes: BTreeMap::from([("party_has_moves".into(), FieldValue::Bool(true))]),
                },
                Some(prov),
            )
            .expect("stage repoint");
        let repoint_rom = apply_patches(&base, &repoint_patches);
        let h_repoint = platform.probe_header(&repoint_rom).expect("probe");
        assert!(adapter
            .match_rom_with_base(&h_repoint, &repoint_rom, Some(prov))
            .is_matched());
        // Subsequent edits on the repointed revision also pass provenance verification.
        assert!(adapter
            .stage_edit_with_base(
                &repoint_rom,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("1"),
                    changes: BTreeMap::from([("party_0_lvl".into(), FieldValue::U8(42))]),
                },
                Some(prov),
            )
            .is_ok());

        // 3) Disjoint repoints across TWO tables pass the shared cross-table ledger.
        let mut two_table_profile = adapter.profile().clone();
        let mut second_table = two_table_profile
            .tables
            .records
            .get("trainers")
            .expect("trainers")
            .clone();
        second_table.offset = 0x0600;
        second_table.count = 1;
        two_table_profile
            .tables
            .records
            .insert("rivals".into(), second_table);
        let mut two_base = base.clone();
        // Copy trainer 1 (at 0x0400 + 40) to 0x0600 as rival 0 with its own rev-0 buffer at 0x09C0.
        two_base[0x0600..0x0628].copy_from_slice(&base[0x0400 + 40..0x0400 + 80]);
        two_base[0x0600 + 36..0x0600 + 40]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR + 0x09C0).to_le_bytes());
        two_base[0x09C0..0x09D0].copy_from_slice(&base[0x0800..0x0810]);
        two_base[0xBD] = crate::homebrew_fixture::compute_header_checksum(&two_base);
        let two_sha = platform.probe_header(&two_base).expect("probe").sha256;
        two_table_profile.base_sha256 = two_sha.clone();
        let two_adapter = Gen3Adapter::from_profile(two_table_profile).expect("two-table adapter");
        let two_prov = BaseProvenance {
            sha256: &two_sha,
            rom: &two_base,
        };
        let mut two_repointed = two_base.clone();
        // Trainer 1 repointed to FREE_START + 0x10 (32 bytes); rival 0 repointed to FREE_START + 0x40 (32 bytes).
        let t1 = 0x0400 + 40;
        two_repointed[t1] = 1;
        two_repointed[t1 + 36..t1 + 40]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR + (FREE_START + 0x10) as u32).to_le_bytes());
        two_repointed[0x0600] = 1;
        two_repointed[0x0600 + 36..0x0600 + 40]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR + (FREE_START + 0x40) as u32).to_le_bytes());
        let h_two = platform.probe_header(&two_repointed).expect("probe");
        assert!(two_adapter
            .match_rom_with_base(&h_two, &two_repointed, Some(two_prov))
            .is_matched());

        // 4) Shared rev-0 pointer copy-on-move leaves peer untouched and passes Layer 2 matching.
        let mut shared_base = base.clone();
        let t4 = 0x0400 + 4 * 40;
        shared_base[t4 + 36..t4 + 40].copy_from_slice(&(GBA_ROM_BASE_ADDR + 0x0800).to_le_bytes());
        shared_base[0xBD] = crate::homebrew_fixture::compute_header_checksum(&shared_base);
        let shared_sha = platform.probe_header(&shared_base).expect("probe").sha256;
        let mut shared_profile = adapter.profile().clone();
        shared_profile.base_sha256 = shared_sha.clone();
        let shared_adapter = Gen3Adapter::from_profile(shared_profile).expect("shared adapter");
        let shared_prov = BaseProvenance {
            sha256: &shared_sha,
            rom: &shared_base,
        };
        let copy_patches = shared_adapter
            .stage_edit_with_base(
                &shared_base,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("1"),
                    changes: BTreeMap::from([("party_has_items".into(), FieldValue::Bool(true))]),
                },
                Some(shared_prov),
            )
            .expect("stage shared copy-on-move");
        let copy_rom = apply_patches(&shared_base, &copy_patches);
        let h_copy = platform.probe_header(&copy_rom).expect("probe");
        assert!(shared_adapter
            .match_rom_with_base(&h_copy, &copy_rom, Some(shared_prov))
            .is_matched());
    }

    #[test]
    fn verify_table_integrity_refuses_adversarial_pointers() {
        use crate::adapters::gen3::upgrades::tests::{
            default_free_space, upgrade_fixture, FREE_START,
        };

        let (base, sha, adapter) = upgrade_fixture(default_free_space());
        let platform = GbaPlatformAdapter::new();
        let prov = BaseProvenance {
            sha256: &sha,
            rom: &base,
        };
        let t0 = 0x0400;
        let t1 = 0x0400 + 40;
        let t4 = 0x0400 + 4 * 40;

        let assert_downgraded = |a: &Gen3Adapter, rom: &[u8], p: BaseProvenance<'_>, case: &str| {
            let h = platform.probe_header(rom).expect("probe");
            assert!(
                matches!(
                    a.match_rom_with_base(&h, rom, Some(p)),
                    ProfileMatch::DowngradedToLayer1 { .. }
                ),
                "expected DowngradedToLayer1 for case: {case}"
            );
        };

        // 1) Pointing at another trainer's rev-0 team (trainer 4 at 0x0980), even with [[free_space]] present.
        let mut alias_rev0 = base.clone();
        alias_rev0[t1 + 36..t1 + 40].copy_from_slice(&(GBA_ROM_BASE_ADDR + 0x0980).to_le_bytes());
        assert_downgraded(
            &adapter,
            &alias_rev0,
            prov,
            "pointing at another rev-0 team",
        );

        // 2) Pointing outside [[free_space]] (even into 0xFF padding at 0x0F00).
        let mut outside_fs = base.clone();
        outside_fs[t1 + 36..t1 + 40].copy_from_slice(&(GBA_ROM_BASE_ADDR + 0x0F00).to_le_bytes());
        assert_downgraded(&adapter, &outside_fs, prov, "outside free_space");

        // 3) Misaligned pointer inside [[free_space]] (FREE_START + 2).
        let mut misaligned = base.clone();
        misaligned[t1 + 36..t1 + 40]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR + (FREE_START + 2) as u32).to_le_bytes());
        assert_downgraded(&adapter, &misaligned, prov, "misaligned in free_space");

        // 4) Overlapping two repointed records in the SAME table.
        let mut same_overlap = base.clone();
        same_overlap[t1] = 1;
        same_overlap[t1 + 36..t1 + 40]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR + (FREE_START + 0x10) as u32).to_le_bytes());
        same_overlap[t4] = 1;
        same_overlap[t4 + 36..t4 + 40]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR + (FREE_START + 0x20) as u32).to_le_bytes());
        assert_downgraded(
            &adapter,
            &same_overlap,
            prov,
            "same-table overlapping repoints",
        );

        // 5) Overlapping two repointed records across TWO DIFFERENT tables (shared cross-table ledger).
        let mut two_profile = adapter.profile().clone();
        let mut second_table = two_profile
            .tables
            .records
            .get("trainers")
            .expect("trainers")
            .clone();
        second_table.offset = 0x0600;
        second_table.count = 1;
        two_profile
            .tables
            .records
            .insert("rivals".into(), second_table);
        let mut two_base = base.clone();
        two_base[0x0600..0x0628].copy_from_slice(&base[t1..t1 + 40]);
        two_base[0x0600 + 36..0x0600 + 40]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR + 0x09C0).to_le_bytes());
        two_base[0x09C0..0x09D0].copy_from_slice(&base[0x0800..0x0810]);
        two_base[0xBD] = crate::homebrew_fixture::compute_header_checksum(&two_base);
        let two_sha = platform.probe_header(&two_base).expect("probe").sha256;
        two_profile.base_sha256 = two_sha.clone();
        let two_adapter = Gen3Adapter::from_profile(two_profile).expect("two-table adapter");
        let two_prov = BaseProvenance {
            sha256: &two_sha,
            rom: &two_base,
        };
        let mut cross_overlap = two_base.clone();
        cross_overlap[t1] = 1;
        cross_overlap[t1 + 36..t1 + 40]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR + (FREE_START + 0x10) as u32).to_le_bytes());
        cross_overlap[0x0600] = 1;
        cross_overlap[0x0600 + 36..0x0600 + 40]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR + (FREE_START + 0x20) as u32).to_le_bytes());
        assert_downgraded(
            &two_adapter,
            &cross_overlap,
            two_prov,
            "cross-table overlapping repoints",
        );

        // 6) Non-empty rev-0 bytes inside [[free_space]].
        let mut dirty_base = base.clone();
        dirty_base[FREE_START + 0x14] = 0xAA;
        dirty_base[0xBD] = crate::homebrew_fixture::compute_header_checksum(&dirty_base);
        let dirty_sha = platform.probe_header(&dirty_base).expect("probe").sha256;
        let mut dirty_profile = adapter.profile().clone();
        dirty_profile.base_sha256 = dirty_sha.clone();
        let dirty_adapter = Gen3Adapter::from_profile(dirty_profile).expect("dirty adapter");
        let dirty_prov = BaseProvenance {
            sha256: &dirty_sha,
            rom: &dirty_base,
        };
        let mut into_dirty = dirty_base.clone();
        into_dirty[t1] = 1;
        into_dirty[t1 + 36..t1 + 40]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR + (FREE_START + 0x10) as u32).to_le_bytes());
        assert_downgraded(
            &dirty_adapter,
            &into_dirty,
            dirty_prov,
            "non-empty rev-0 bytes in free_space",
        );

        // 7) Shared-pointer in-place flag divergence (trainer 1 & 4 share 0x0800; trainer 1 mutates flags 0->2 in place).
        let mut shared_base = base.clone();
        shared_base[t4 + 36..t4 + 40].copy_from_slice(&(GBA_ROM_BASE_ADDR + 0x0800).to_le_bytes());
        shared_base[0xBD] = crate::homebrew_fixture::compute_header_checksum(&shared_base);
        let shared_sha = platform.probe_header(&shared_base).expect("probe").sha256;
        let mut shared_profile = adapter.profile().clone();
        shared_profile.base_sha256 = shared_sha.clone();
        let shared_adapter = Gen3Adapter::from_profile(shared_profile).expect("shared adapter");
        let shared_prov = BaseProvenance {
            sha256: &shared_sha,
            rom: &shared_base,
        };
        let mut shared_in_place = shared_base.clone();
        shared_in_place[t1] = 2;
        assert_downgraded(
            &shared_adapter,
            &shared_in_place,
            shared_prov,
            "shared-pointer in-place flag divergence",
        );

        // 8) size == 0 when orig.size > 0 (both with ptr == 0 and ptr == orig.ptr).
        let mut zero_null = base.clone();
        zero_null[t1 + 32] = 0;
        zero_null[t1 + 36..t1 + 40].copy_from_slice(&0u32.to_le_bytes());
        assert_downgraded(&adapter, &zero_null, prov, "size == 0 with null ptr");

        let mut zero_keep_ptr = base.clone();
        zero_keep_ptr[t1 + 32] = 0;
        assert_downgraded(&adapter, &zero_keep_ptr, prov, "size == 0 keeping ptr");

        // 9) orig.size == 0 changed to size > 0 or ptr != 0.
        let mut grow_empty = base.clone();
        grow_empty[t0 + 32] = 1;
        grow_empty[t0 + 36..t0 + 40]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR + (FREE_START + 0x10) as u32).to_le_bytes());
        assert_downgraded(&adapter, &grow_empty, prov, "growing orig.size == 0");

        // 10) Missing [[free_space]] refuses repoint into 0xFF padding.
        let (no_fs_base, no_fs_sha, no_fs_adapter) = upgrade_fixture(Vec::new());
        let no_fs_prov = BaseProvenance {
            sha256: &no_fs_sha,
            rom: &no_fs_base,
        };
        let mut no_fs_repoint = no_fs_base.clone();
        no_fs_repoint[t1] = 1;
        no_fs_repoint[t1 + 36..t1 + 40]
            .copy_from_slice(&(GBA_ROM_BASE_ADDR + (FREE_START + 0x10) as u32).to_le_bytes());
        assert_downgraded(
            &no_fs_adapter,
            &no_fs_repoint,
            no_fs_prov,
            "missing free_space",
        );

        // 11) In-place growth exceeding orig.total_bytes (flags 0 -> 1 without repointing).
        let mut in_place_grow = base.clone();
        in_place_grow[t1] = 1;
        assert_downgraded(&adapter, &in_place_grow, prov, "in-place byte growth");

        // 12) Cross-table shared rev-0 pointer flag divergence in place.
        let mut cross_base = base.clone();
        let t1_rec = cross_base[t1..t1 + 40].to_vec();
        cross_base[0x0600..0x0628].copy_from_slice(&t1_rec);
        let cross_sha = sha256_hex(&cross_base);
        let mut cross_profile = adapter.profile().clone();
        cross_profile.base_sha256 = cross_sha.clone();
        let mut rivals_table = cross_profile.tables.records["trainers"].clone();
        rivals_table.offset = 0x0600;
        rivals_table.count = 1;
        cross_profile
            .tables
            .records
            .insert("rivals".into(), rivals_table);
        let cross_adapter = Gen3Adapter::from_profile(cross_profile).expect("cross-table adapter");
        let cross_prov = BaseProvenance {
            sha256: &cross_sha,
            rom: &cross_base,
        };
        assert!(matches!(
            cross_adapter.match_rom_with_base(
                &GbaPlatformAdapter::new()
                    .probe_header(&cross_base)
                    .expect("hdr"),
                &cross_base,
                Some(cross_prov),
            ),
            ProfileMatch::Matched { .. }
        ));
        let mut cross_mut = cross_base.clone();
        cross_mut[t1] = 2;
        assert_downgraded(
            &cross_adapter,
            &cross_mut,
            cross_prov,
            "cross-table shared rev-0 pointer flag divergence",
        );
    }

    #[test]
    fn validate_profile_rejects_free_space_overlapping_signatures_or_fixed_tables() {
        use crate::adapters::gen3::map::MapTableConfig;
        use crate::adapters::gen3::pictures::{CompressedTiles, ObjectSprites, PictureSetConfig};
        use crate::adapters::gen3::upgrades::tests::{upgrade_fixture, FREE_END, FREE_START};

        let (_, _, adapter) = upgrade_fixture(Vec::new());
        let mut profile = adapter.profile().clone();
        // Attach picture_sets and maps fixed tables so every reserved category is exercised.
        profile.picture_sets.insert(
            "tiles".into(),
            PictureSetConfig::CompressedTiles(CompressedTiles {
                pictures: 0x0C00,
                palettes: 0x0C40,
                count: 4,
                width: 16,
                height: 16,
            }),
        );
        profile.picture_sets.insert(
            "sprites".into(),
            PictureSetConfig::ObjectSprites(ObjectSprites {
                sprites: 0x0C80,
                count: 4,
                palettes: 0x0CA0,
                palette_count: 2,
            }),
        );
        profile.tables.maps = Some(MapTableConfig {
            label: "Maps".into(),
            area_names: None,
            groups_offset: 0x0CC0,
            bank_sizes: vec![1, 1],
            primary_metatile_count: 1,
            secondary_metatile_count: 1,
            primary_palette_count: 1,
            total_palettes: 1,
            tiles_per_primary: 1,
            tiles_per_secondary: 1,
        });

        let assert_rejected = |ranges: Vec<FreeSpaceRange>, label: &str| {
            let mut p = profile.clone();
            p.free_space = ranges;
            assert!(
                Gen3Adapter::from_profile(p).is_err(),
                "expected validate_profile to reject: {label}"
            );
        };

        let range = |start: usize, end: usize| FreeSpaceRange {
            start,
            end,
            fill_byte: 0xFF,
            guard_bytes: 16,
        };

        assert_rejected(vec![range(FREE_START, FREE_START)], "empty range");
        assert_rejected(vec![range(FREE_START, FREE_END + 4)], "out of bounds");
        assert_rejected(
            vec![
                range(FREE_START, FREE_START + 0x80),
                range(FREE_START + 0x40, FREE_START + 0xC0),
            ],
            "overlapping free_space ranges",
        );
        assert_rejected(vec![range(0x00A8, 0x00C0)], "overlaps signatures");
        assert_rejected(vec![range(0x0420, 0x0480)], "overlaps fixed record table");
        assert_rejected(
            vec![range(0x0C04, 0x0C20)],
            "overlaps CompressedTiles pictures",
        );
        assert_rejected(
            vec![range(0x0C44, 0x0C60)],
            "overlaps CompressedTiles palettes",
        );
        assert_rejected(
            vec![range(0x0C84, 0x0C90)],
            "overlaps ObjectSprites sprites",
        );
        assert_rejected(
            vec![range(0x0CA4, 0x0CB0)],
            "overlaps ObjectSprites palettes",
        );
        assert_rejected(vec![range(0x0CC0, 0x0CD0)], "overlaps maps.groups_offset");

        // Clean non-overlapping free_space still loads.
        let mut valid = profile;
        valid.free_space = vec![range(FREE_START, FREE_END)];
        assert!(Gen3Adapter::from_profile(valid).is_ok());
    }
}
