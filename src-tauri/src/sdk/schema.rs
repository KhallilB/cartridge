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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FieldType {
    U8,
    U16,
    U32,
    I8,
    I16,
    Bool,
    Text { max_len: usize },
    Pointer,
    Enum { variants: Vec<String> },
    Bytes { len: usize },
    EntityRef { target_schema: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum FieldValue {
    U8(u8),
    U16(u16),
    U32(u32),
    I8(i8),
    I16(i16),
    Bool(bool),
    Text(String),
    Pointer(u32),
    Enum(String),
    Bytes(Vec<u8>),
    EntityRef(String),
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
