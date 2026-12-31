use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;

use serde::{Deserialize, Serialize};

use super::asset::AssetSpec;
use super::map_look::MapLook;
use super::platform::RomHeader;
use super::schema::{CapabilityDescriptor, CapabilityKind, EntitySchema, FieldValue};
use super::script::{ScriptProgram, ScriptVerbDescriptor};
use super::view::{NameEntry, OutcomeNote, Picture, RecordView};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EntityId(pub String);

impl EntityId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for EntityId {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl From<String> for EntityId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl fmt::Display for EntityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The reason to give when a game isn't one this adapter reads.
pub const UNKNOWN_GAME: &str = "Cartridge doesn't know this game yet";

/// Fail-closed profile match result; unverified ROMs downgrade to Layer 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ProfileMatch {
    Matched {
        profile_id: String,
        title: String,
        capabilities: Vec<CapabilityDescriptor>,
    },
    DowngradedToLayer1 {
        reason: String,
    },
}

impl ProfileMatch {
    pub fn is_matched(&self) -> bool {
        matches!(self, Self::Matched { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntitySummary {
    pub id: EntityId,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityRecord {
    pub schema_id: String,
    pub id: EntityId,
    pub fields: BTreeMap<String, FieldValue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedEdit {
    pub schema_id: String,
    pub id: EntityId,
    pub changes: BTreeMap<String, FieldValue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum AuthoringMutation {
    Create {
        schema_id: String,
        #[serde(default)]
        id: Option<EntityId>,
        fields: BTreeMap<String, FieldValue>,
    },
    Update {
        schema_id: String,
        id: EntityId,
        changes: BTreeMap<String, FieldValue>,
    },
    Upsert {
        schema_id: String,
        match_key: BTreeMap<String, FieldValue>,
        fields: BTreeMap<String, FieldValue>,
    },
    Delete {
        schema_id: String,
        id: EntityId,
    },
}

impl AuthoringMutation {
    pub fn schema_id(&self) -> &str {
        match self {
            Self::Create { schema_id, .. }
            | Self::Update { schema_id, .. }
            | Self::Upsert { schema_id, .. }
            | Self::Delete { schema_id, .. } => schema_id,
        }
    }

    pub fn required_capability(&self) -> CapabilityKind {
        match self {
            Self::Create { .. } | Self::Upsert { .. } => CapabilityKind::EntityCreate,
            Self::Update { .. } => CapabilityKind::EntityEdit,
            Self::Delete { .. } => CapabilityKind::EntityDelete,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthoringDiagnostic {
    pub code: String,
    pub severity: DiagnosticSeverity,
    pub resource_ref: Option<String>,
    pub field_path: Option<String>,
    pub message: String,
    #[serde(default)]
    pub constraints: BTreeMap<String, String>,
    pub suggested_fix: Option<String>,
}

impl AuthoringDiagnostic {
    pub fn unsupported_capability(capability: CapabilityKind, resource_ref: &str) -> Self {
        Self {
            code: "UNSUPPORTED_CAPABILITY".to_string(),
            severity: DiagnosticSeverity::Error,
            resource_ref: Some(resource_ref.to_string()),
            field_path: None,
            message: format!(
                "adapter does not support capability '{}'",
                capability.as_str()
            ),
            constraints: BTreeMap::new(),
            suggested_fix: Some(
                "Use an adapter or profile that advertises this capability.".to_string(),
            ),
        }
    }
}

/// Where one typed field is stored in a ROM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldLocation {
    pub schema_id: String,
    pub id: EntityId,
    pub entity_label: String,
    pub field: String,
    pub bytes: Range<usize>,
    /// False when the bytes can change the value but do not hold it; they are still unnamed.
    pub stored: bool,
}

/// Pure byte-patch intent returned by GameAdapter; only runtime commits bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BytePatch {
    pub offset: usize,
    pub bytes: Vec<u8>,
}

/// Result of staging one authoring resource: byte patches, resolved `$ref` ID, and diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedAuthoring {
    pub resolved_id: String,
    pub patches: Vec<BytePatch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<AuthoringDiagnostic>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdapterError {
    DowngradedToLayer1(String),
    UnknownSchema(String),
    UnknownEntity {
        schema_id: String,
        id: EntityId,
    },
    UnknownField {
        schema_id: String,
        field: String,
    },
    TypeMismatch {
        field: String,
        expected: &'static str,
    },
    ConstraintViolation {
        field: String,
        message: String,
    },
    OutOfBounds {
        offset: usize,
        len: usize,
        rom_len: usize,
    },
    CodecError(String),
    UnsupportedCapability {
        capability: CapabilityKind,
        diagnostic: Box<AuthoringDiagnostic>,
    },
    /// A batch edit failed; names the record so the caller can find it.
    InRecord {
        schema_id: String,
        id: EntityId,
        source: Box<AdapterError>,
    },
    UnknownNameList(String),
    UnknownPicture {
        set: String,
        id: u32,
    },
}

impl AdapterError {
    /// What a game without maps answers when asked for one.
    pub fn maps_unsupported(map: &EntityId) -> Self {
        let capability = CapabilityKind::MapView;
        let mut diagnostic = AuthoringDiagnostic::unsupported_capability(capability, map.as_str());
        diagnostic.message = "Cartridge can't show maps for this game".to_string();
        Self::UnsupportedCapability {
            capability,
            diagnostic: Box::new(diagnostic),
        }
    }

    /// Errors that already name the record, or concern the whole ROM, pass through.
    pub fn in_record(self, edit: &StagedEdit) -> Self {
        match self {
            Self::DowngradedToLayer1(_)
            | Self::UnknownSchema(_)
            | Self::UnknownEntity { .. }
            | Self::UnknownNameList(_)
            | Self::UnknownPicture { .. }
            | Self::UnsupportedCapability { .. }
            | Self::InRecord { .. } => self,
            other => Self::InRecord {
                schema_id: edit.schema_id.clone(),
                id: edit.id.clone(),
                source: Box::new(other),
            },
        }
    }
}

impl fmt::Display for AdapterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DowngradedToLayer1(reason) => f.write_str(reason),
            Self::UnknownSchema(id) => write!(f, "This game has no kind of record called '{id}'"),
            Self::UnknownEntity { schema_id, id } => {
                write!(f, "There is no record {id} in {schema_id}")
            }
            Self::UnknownField { schema_id, field } => {
                write!(f, "A record in {schema_id} has no value called '{field}'")
            }
            Self::TypeMismatch { field, expected } => {
                write!(f, "{field}: needs {expected}")
            }
            Self::ConstraintViolation { field, message } => {
                write!(f, "{field}: {message}")
            }
            Self::OutOfBounds {
                offset,
                len,
                rom_len,
            } => write!(
                f,
                "This goes past the end of the game file ({len} bytes at 0x{offset:X}, in a file of {rom_len})"
            ),
            Self::CodecError(msg) => write!(f, "{msg}"),
            Self::UnsupportedCapability { diagnostic, .. } => {
                write!(f, "{}: {}", diagnostic.code, diagnostic.message)
            }
            Self::InRecord {
                schema_id,
                id,
                source,
            } => write!(f, "{schema_id} {id}: {source}"),
            Self::UnknownNameList(list) => write!(f, "This game has no list of names called '{list}'"),
            Self::UnknownPicture { set, id } => write!(f, "This game has no picture {id} in {set}"),
        }
    }
}

impl std::error::Error for AdapterError {}

/// Immutable rev-0 base ROM provenance used to verify descendant layout invariants.
#[derive(Debug, Clone, Copy)]
pub struct BaseProvenance<'a> {
    pub sha256: &'a str,
    pub rom: &'a [u8],
}

/// Layer 2/3 contract: pure ROM schema inspection and byte-patch staging.
pub trait GameAdapter: Send + Sync {
    fn match_rom(&self, header: &RomHeader, rom: &[u8]) -> ProfileMatch;

    /// Match a ROM with optional immutable base-ROM provenance from Cartridge.
    fn match_rom_with_base(
        &self,
        header: &RomHeader,
        rom: &[u8],
        base: Option<BaseProvenance<'_>>,
    ) -> ProfileMatch {
        let _ = base;
        self.match_rom(header, rom)
    }

    fn schemas(&self) -> &[EntitySchema];

    /// Schemas active for `rom`. Defaults to `self.schemas()`.
    fn schemas_for_rom(&self, rom: &[u8]) -> Vec<EntitySchema> {
        let _ = rom;
        self.schemas().to_vec()
    }

    fn list_entities(
        &self,
        rom: &[u8],
        schema_id: &str,
    ) -> Result<Vec<EntitySummary>, AdapterError>;
    fn read_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError>;

    /// Fields stored in any of `ranges`, which are sorted and disjoint, on a matched ROM.
    /// Changed bytes left out here are reported as unnamed, so never return a guess.
    fn locate_fields(
        &self,
        rom: &[u8],
        ranges: &[Range<usize>],
    ) -> Result<Vec<FieldLocation>, AdapterError> {
        let _ = (rom, ranges);
        Ok(Vec::new())
    }

    fn stage_edit(&self, rom: &[u8], edit: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError>;

    /// Stage an edit against a descendant ROM with verified rev-0 base provenance.
    fn stage_edit_with_base(
        &self,
        rom: &[u8],
        edit: &StagedEdit,
        base: Option<BaseProvenance<'_>>,
    ) -> Result<Vec<BytePatch>, AdapterError> {
        let _ = base;
        self.stage_edit(rom, edit)
    }

    /// Stage each edit on its own; override to verify the ROM once for all of them.
    /// The outer error means the whole ROM was refused.
    fn stage_each_with_base(
        &self,
        rom: &[u8],
        edits: &[StagedEdit],
        base: Option<BaseProvenance<'_>>,
    ) -> Result<Vec<Result<Vec<BytePatch>, AdapterError>>, AdapterError> {
        let mut staged = Vec::with_capacity(edits.len());
        for edit in edits {
            match self.stage_edit_with_base(rom, edit, base) {
                Err(e @ AdapterError::DowngradedToLayer1(_)) => return Err(e),
                result => staged.push(result),
            }
        }
        Ok(staged)
    }

    /// The names behind a list's numbers.
    fn name_list(&self, rom: &[u8], list: &str) -> Result<Vec<NameEntry>, AdapterError> {
        let _ = rom;
        Err(AdapterError::UnknownNameList(list.to_string()))
    }

    /// A record with its names, limits and outcome.
    fn view_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<RecordView, AdapterError> {
        Ok(RecordView {
            record: self.read_entity(rom, schema_id, id)?,
            names: BTreeMap::new(),
            limits: BTreeMap::new(),
            outcome: None,
            shared: None,
            availability: BTreeMap::new(),
            derived: Vec::new(),
            member_capabilities: None,
        })
    }

    /// Views of several records, read one at a time; override to prepare shared data once.
    fn view_entities<'a>(
        &'a self,
        rom: &'a [u8],
        schema_id: &'a str,
        ids: &'a [EntityId],
    ) -> Box<dyn Iterator<Item = Result<RecordView, AdapterError>> + 'a> {
        Box::new(
            ids.iter()
                .map(move |id| self.view_entity(rom, schema_id, id)),
        )
    }

    /// A record view with optional immutable rev-0 base provenance for free-space checks.
    fn view_entity_with_base(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
        base: Option<BaseProvenance<'_>>,
    ) -> Result<RecordView, AdapterError> {
        let _ = base;
        self.view_entity(rom, schema_id, id)
    }

    /// Views of several records with optional rev-0 base provenance; override to share setup.
    fn view_entities_with_base<'a>(
        &'a self,
        rom: &'a [u8],
        schema_id: &'a str,
        ids: &'a [EntityId],
        base: Option<BaseProvenance<'a>>,
    ) -> Box<dyn Iterator<Item = Result<RecordView, AdapterError>> + 'a> {
        let _ = base;
        self.view_entities(rom, schema_id, ids)
    }

    /// Short facts about a change, which `rom` already has. A note never blocks saving.
    fn notes(&self, rom: &[u8], before: &EntityRecord, after: &EntityRecord) -> Vec<OutcomeNote> {
        let _ = (rom, before, after);
        Vec::new()
    }

    /// Notes for each (before, after) pair, in order; override to read shared data once.
    fn notes_for_each(
        &self,
        rom: &[u8],
        changes: &[(&EntityRecord, &EntityRecord)],
    ) -> Vec<Vec<OutcomeNote>> {
        let notes =
            |(before, after): &(&EntityRecord, &EntityRecord)| self.notes(rom, before, after);
        changes.iter().map(notes).collect()
    }

    /// The whole of one map: its squares and what stands on them.
    fn map_look(&self, rom: &[u8], map: &EntityId) -> Result<MapLook, AdapterError> {
        let _ = rom;
        Err(AdapterError::maps_unsupported(map))
    }

    /// Pixels for one picture in a set.
    fn picture(&self, rom: &[u8], set: &str, id: u32) -> Result<Picture, AdapterError> {
        let _ = rom;
        Err(AdapterError::UnknownPicture {
            set: set.to_string(),
            id,
        })
    }

    /// Why bytes alone may not turn `before` into `after`, for what no record's values show.
    fn why_not_as_bytes(&self, before: &[u8], after: &[u8]) -> Option<String> {
        let _ = (before, after);
        None
    }

    /// The id a kind of record is saved under, for a game that also takes another name for it.
    fn canonical_schema_id<'a>(&self, schema_id: &'a str) -> &'a str {
        schema_id
    }

    /// The id a record has once `deleted` is gone, or `None` when it is that record.
    /// Each is a (schema id, record id). Override it where ids are positions in a list.
    fn id_after_delete(
        &self,
        deleted: (&str, &EntityId),
        record: (&str, &EntityId),
    ) -> Option<EntityId> {
        (deleted != record).then(|| record.1.clone())
    }

    /// Why `mutation` can't follow these deletes in one bundle. `rom` is the game after them, and
    /// each is a (schema id, record id) as it was when its record went.
    fn check_after_deletes(
        &self,
        rom: &[u8],
        deleted: &[(String, EntityId)],
        mutation: &AuthoringMutation,
    ) -> Option<AuthoringDiagnostic> {
        let _ = (rom, deleted, mutation);
        None
    }

    /// Validate a typed authoring mutation; fails closed unless overridden.
    fn validate_mutation(
        &self,
        rom: &[u8],
        mutation: &AuthoringMutation,
        base: Option<BaseProvenance<'_>>,
    ) -> Result<Vec<AuthoringDiagnostic>, AdapterError> {
        let _ = (rom, base);
        let capability = mutation.required_capability();
        Err(AdapterError::UnsupportedCapability {
            capability,
            diagnostic: Box::new(AuthoringDiagnostic::unsupported_capability(
                capability,
                mutation.schema_id(),
            )),
        })
    }

    /// Stage a typed authoring mutation; fails closed unless overridden.
    fn stage_mutation(
        &self,
        rom: &[u8],
        mutation: &AuthoringMutation,
        base: Option<BaseProvenance<'_>>,
    ) -> Result<Vec<BytePatch>, AdapterError> {
        let _ = (rom, base);
        let capability = mutation.required_capability();
        Err(AdapterError::UnsupportedCapability {
            capability,
            diagnostic: Box::new(AuthoringDiagnostic::unsupported_capability(
                capability,
                mutation.schema_id(),
            )),
        })
    }

    /// Stage one authoring mutation and return its resolved ID for `$ref` threading.
    fn stage_authoring_mutation(
        &self,
        rom: &[u8],
        mutation: &AuthoringMutation,
        base: Option<BaseProvenance<'_>>,
    ) -> Result<StagedAuthoring, AdapterError> {
        let patches = self.stage_mutation(rom, mutation, base)?;
        let resolved_id = match mutation {
            AuthoringMutation::Create { id, schema_id, .. } => id
                .as_ref()
                .map(|id| id.0.clone())
                .unwrap_or_else(|| format!("{schema_id}:created")),
            AuthoringMutation::Update { id, .. } | AuthoringMutation::Delete { id, .. } => {
                id.0.clone()
            }
            AuthoringMutation::Upsert { schema_id, .. } => format!("{schema_id}:upserted"),
        };
        Ok(StagedAuthoring {
            resolved_id,
            patches,
            diagnostics: Vec::new(),
        })
    }

    /// Stage an authoring asset; fails closed unless overridden.
    fn stage_asset(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: Option<&EntityId>,
        spec: &AssetSpec,
        base: Option<BaseProvenance<'_>>,
    ) -> Result<StagedAuthoring, AdapterError> {
        let _ = (rom, id, spec, base);
        let capability = CapabilityKind::AssetImport;
        Err(AdapterError::UnsupportedCapability {
            capability,
            diagnostic: Box::new(AuthoringDiagnostic::unsupported_capability(
                capability, schema_id,
            )),
        })
    }

    /// Stage an authoring script; fails closed unless overridden.
    fn stage_script(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: Option<&EntityId>,
        program: &ScriptProgram,
        base: Option<BaseProvenance<'_>>,
    ) -> Result<StagedAuthoring, AdapterError> {
        let _ = (rom, id, program, base);
        let capability = CapabilityKind::ScriptEdit;
        Err(AdapterError::UnsupportedCapability {
            capability,
            diagnostic: Box::new(AuthoringDiagnostic::unsupported_capability(
                capability, schema_id,
            )),
        })
    }

    /// Warnings about what a script made in a bundle links to, once all of the bundle is in `rom`.
    fn check_script_links(
        &self,
        rom: &[u8],
        id: &EntityId,
        program: &ScriptProgram,
    ) -> Result<Vec<AuthoringDiagnostic>, AdapterError> {
        let _ = (rom, id, program);
        Ok(Vec::new())
    }

    /// Script verbs supported by this adapter; empty by default (fail-closed).
    fn script_verbs(&self) -> Vec<ScriptVerbDescriptor> {
        Vec::new()
    }
}
