use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use super::platform::RomHeader;
use super::schema::{CapabilityDescriptor, EntitySchema, FieldValue};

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

/// Pure byte-patch intent returned by GameAdapter; only runtime commits bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BytePatch {
    pub offset: usize,
    pub bytes: Vec<u8>,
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
    /// A batch edit failed; names the record so the caller can find it.
    InRecord {
        schema_id: String,
        id: EntityId,
        source: Box<AdapterError>,
    },
}

impl AdapterError {
    /// Errors that already name the record, or concern the whole ROM, pass through.
    pub fn in_record(self, edit: &StagedEdit) -> Self {
        match self {
            Self::DowngradedToLayer1(_)
            | Self::UnknownSchema(_)
            | Self::UnknownEntity { .. }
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
            Self::DowngradedToLayer1(reason) => {
                write!(f, "ROM downgraded to Layer 1 read-only mode: {reason}")
            }
            Self::UnknownSchema(id) => write!(f, "unknown entity schema: {id}"),
            Self::UnknownEntity { schema_id, id } => {
                write!(f, "unknown entity {id} in schema {schema_id}")
            }
            Self::UnknownField { schema_id, field } => {
                write!(f, "unknown field {field} in schema {schema_id}")
            }
            Self::TypeMismatch { field, expected } => {
                write!(f, "type mismatch for field {field}: expected {expected}")
            }
            Self::ConstraintViolation { field, message } => {
                write!(f, "constraint violation on field {field}: {message}")
            }
            Self::OutOfBounds {
                offset,
                len,
                rom_len,
            } => write!(
                f,
                "adapter access out of bounds: offset 0x{offset:X} + {len} exceeds ROM size {rom_len}"
            ),
            Self::CodecError(msg) => write!(f, "codec error: {msg}"),
            Self::InRecord {
                schema_id,
                id,
                source,
            } => write!(f, "{schema_id} {id}: {source}"),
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

    /// Stage several edits to different records; override to verify the ROM once for all of them.
    fn stage_edits_with_base(
        &self,
        rom: &[u8],
        edits: &[StagedEdit],
        base: Option<BaseProvenance<'_>>,
    ) -> Result<Vec<BytePatch>, AdapterError> {
        let mut patches = Vec::new();
        for edit in edits {
            patches.extend(
                self.stage_edit_with_base(rom, edit, base)
                    .map_err(|e| e.in_record(edit))?,
            );
        }
        Ok(patches)
    }
}
