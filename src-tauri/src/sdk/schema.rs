use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SchemaOperation {
    Read,
    Update,
    Create,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntitySchema {
    pub id: String,
    pub label: String,
    pub fields: Vec<FieldDescriptor>,
    #[serde(default)]
    pub operations: Vec<SchemaOperation>,
    #[serde(default)]
    pub creation_template: Option<BTreeMap<String, FieldValue>>,
    /// Repeating member list metadata when this record owns structured members.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub members: Option<MemberSchema>,
}

/// Declares a repeating list of members owned by a record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberSchema {
    /// Section heading (e.g., "Squad", "Crew").
    pub label: String,
    /// Singular label for one member (e.g., "Member", "Crew member").
    pub item_label: String,
    pub min_count: u8,
    pub max_count: u8,
    /// Field name holding the member count, when stored explicitly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_field: Option<String>,
    /// Field name (`List<U8>` of 0-based source slot indices) for atomic add/remove/reorder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_field: Option<String>,
    /// Sentinel value inside `order_field` meaning "insert a default-initialized new member".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_slot_sentinel: Option<u8>,
    /// Ordered sub-group headings shown inside an expanded member.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<String>,
    /// Static profile capabilities for member mutation.
    #[serde(default)]
    pub can_add: bool,
    #[serde(default)]
    pub can_remove: bool,
    #[serde(default)]
    pub can_reorder: bool,
    /// Plain reason shown when add/remove/reorder is unavailable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resize_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldDescriptor {
    pub name: String,
    pub label: String,
    pub field_type: FieldType,
    pub constraints: FieldConstraints,
    #[serde(default)]
    pub display: FieldDisplay,
}

/// How a value is shown. Every hint is optional.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FieldDisplay {
    /// Used under the group's heading. Everywhere else shows the full label.
    pub short_label: Option<String>,
    pub group: Option<String>,
    /// Which outcome member this value belongs to.
    pub member: Option<u8>,
    /// Sub-group heading inside an expanded member (from `MemberSchema.groups`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_group: Option<String>,
    /// Name list id.
    pub names: Option<String>,
    /// Picture set id.
    pub picture: Option<String>,
    /// Target schema id for cross-record jump when this field holds an ID into another table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_schema: Option<String>,
    pub technical: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntStorage {
    U8,
    U16,
    U32,
}

impl IntStorage {
    pub const fn max_value(self) -> u32 {
        match self {
            Self::U8 => u8::MAX as u32,
            Self::U16 => u16::MAX as u32,
            Self::U32 => u32::MAX,
        }
    }
}

/// Integer stored on `0..=raw_max` and displayed on `0..=display_max`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScaledIntSpec {
    pub storage: IntStorage,
    pub raw_max: u32,
    pub display_max: u32,
}

impl ScaledIntSpec {
    pub const fn is_valid(&self) -> bool {
        self.display_max > 0
            && self.display_max <= self.raw_max
            && self.raw_max <= self.storage.max_value()
    }

    /// Maps `raw` to `0..=display_max`, or `None` when `raw > raw_max`.
    pub fn raw_to_display(&self, raw: u32) -> Option<u32> {
        if !self.is_valid() || raw > self.raw_max {
            return None;
        }
        let num = u64::from(raw).checked_mul(u64::from(self.display_max))?;
        u32::try_from(num / u64::from(self.raw_max)).ok()
    }

    /// Smallest `raw` whose floor-scaled display equals `display` (`ceil(d * raw_max / display_max)`).
    pub fn display_to_raw(&self, display: u32) -> Option<u32> {
        if !self.is_valid() || display > self.display_max {
            return None;
        }
        let scaled = u64::from(display).checked_mul(u64::from(self.raw_max))?;
        let num = scaled.checked_add(u64::from(self.display_max) - 1)?;
        u32::try_from(num / u64::from(self.display_max)).ok()
    }

    /// True when `requested` is a no-op relative to `current` (preserving unchanged raw bytes).
    pub fn values_equivalent(&self, current: ScaledIntValue, requested: ScaledIntValue) -> bool {
        if current == requested {
            return true;
        }
        match (requested.display, requested.raw) {
            (Some(d), None) => match current.raw {
                Some(r) => self.raw_to_display(r) == Some(d),
                None => current.display == Some(d),
            },
            (None, Some(r)) => current.raw == Some(r),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BitFlagSpec {
    pub bit: u8,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListFieldSpec {
    pub item_type: Box<FieldType>,
    pub item_constraints: FieldConstraints,
    pub min_len: usize,
    pub max_len: usize,
    /// Trailing fill value in fixed-size storage (e.g., `FieldValue::U16(0)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_value: Option<Box<FieldValue>>,
    /// Refuse empty slots before non-empty entries when true.
    #[serde(default)]
    pub gapless: bool,
    /// Refuse duplicate entries when true.
    #[serde(default)]
    pub unique: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FieldType {
    U8,
    U16,
    U32,
    I8,
    I16,
    I32,
    Bool,
    Text {
        max_len: usize,
    },
    Pointer,
    Enum {
        variants: Vec<String>,
    },
    Bytes {
        len: usize,
    },
    EntityRef {
        target_schema: String,
    },
    ScaledInt(ScaledIntSpec),
    Bitset {
        bits: Vec<BitFlagSpec>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_selected: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_selected: Option<u8>,
    },
    List(ListFieldSpec),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawScaledIntValue {
    #[serde(default)]
    display: Option<u32>,
    #[serde(default)]
    raw: Option<u32>,
}

/// Wire value for `FieldType::ScaledInt`. On read, `raw` is always present and `display` is `None`
/// if `raw > raw_max`. On write, callers send `display` (or explicit `raw`); `{}` is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawScaledIntValue")]
pub struct ScaledIntValue {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<u32>,
}

impl TryFrom<RawScaledIntValue> for ScaledIntValue {
    type Error = &'static str;

    fn try_from(value: RawScaledIntValue) -> Result<Self, Self::Error> {
        if value.display.is_none() && value.raw.is_none() {
            return Err("scaled_int requires 'display' or 'raw'");
        }
        Ok(Self {
            display: value.display,
            raw: value.raw,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum FieldValue {
    U8(u8),
    U16(u16),
    U32(u32),
    I8(i8),
    I16(i16),
    I32(i32),
    Bool(bool),
    Text(String),
    Pointer(u32),
    Enum(String),
    Bytes(Vec<u8>),
    EntityRef(String),
    ScaledInt(ScaledIntValue),
    Bitset(u32),
    List(Vec<FieldValue>),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldConstraints {
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub readonly: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityKind {
    HexInspect,
    ByteDiff,
    EntityRead,
    EntityEdit,
    EntityCreate,
    EntityDelete,
    ScriptEdit,
    AssetImport,
    MapView,
    MapAuthor,
    PatchExport,
    Playtest,
    SourceBuild,
}

impl CapabilityKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::HexInspect => "hex_inspect",
            Self::ByteDiff => "byte_diff",
            Self::EntityRead => "entity_read",
            Self::EntityEdit => "entity_edit",
            Self::EntityCreate => "entity_create",
            Self::EntityDelete => "entity_delete",
            Self::ScriptEdit => "script_edit",
            Self::AssetImport => "asset_import",
            Self::MapView => "map_view",
            Self::MapAuthor => "map_author",
            Self::PatchExport => "patch_export",
            Self::Playtest => "playtest",
            Self::SourceBuild => "source_build",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityDescriptor {
    pub kind: CapabilityKind,
    pub available: bool,
    pub reason: Option<String>,
}
