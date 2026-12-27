use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::game::EntityRecord;
use super::map_look::{Reach, RecordRef};
use super::schema::FieldValue;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameEntry {
    pub value: u32,
    pub name: String,
    /// Concise secondary metadata for pickers and agents (e.g., "Heavy · 90").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldLimit {
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutcomePart {
    pub text: String,
    pub field: Option<String>,
    /// What the text is about, as "Pace" is for "35".
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutcomePicture {
    pub set: String,
    pub id: u32,
    pub label: String,
    pub field: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutcomePiece {
    pub picture: Option<OutcomePicture>,
    pub title: OutcomePart,
    pub details: Vec<OutcomePart>,
    /// Short one-line summary of what is special on a collapsed member row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub main: OutcomePiece,
    pub members: Vec<OutcomePiece>,
    #[serde(default)]
    pub place: Option<OutcomePlace>,
    #[serde(default)]
    pub linked: Option<RecordRef>,
    /// Why a link that should exist can't be shown.
    #[serde(default)]
    pub link_problem: Option<String>,
}

/// Where a record stands on a map, and which of its values say so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutcomePlace {
    pub map: RecordRef,
    pub map_name: String,
    pub x: u16,
    pub y: u16,
    pub x_field: String,
    pub y_field: String,
    #[serde(default)]
    pub reach: Option<Reach>,
    #[serde(default)]
    pub reach_field: Option<String>,
}

/// Other records that change along with this one.
/// The list may include the record it was opened from, which a screen leaves out. One that several
/// places share is listed only under the first, so its id there may not be the one opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shared {
    pub text: String,
    pub records: Vec<RecordRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldOffer {
    pub label: String,
    pub value: FieldValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutcomeNote {
    pub field: String,
    pub text: String,
    pub offer: Option<FieldOffer>,
}

/// Honest availability state for a field on one record.
/// Fields absent from `RecordView.availability` default to `Stored`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum FieldAvailability {
    Stored,
    CanBeStored {
        reason: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        enable_action: Option<EnableStorageAction>,
    },
    NotStored {
        reason: String,
    },
}

/// Triggers a layout upgrade through the normal preview and proposal pipeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnableStorageAction {
    pub label: String,
    pub impact: String,
    pub field: String,
    pub value: FieldValue,
}

/// A worked-out value computed from other fields or records, updated in Now and After.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DerivedValue {
    pub id: String,
    pub label: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<DerivedListItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decided_by: Vec<ValueOrigin>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DerivedListItem {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<RecordRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ValueOrigin {
    Field { field: String, label: String },
    Record { record: RecordRef, label: String },
}

/// Per-record member mutation overrides when dynamic ROM state restricts schema capabilities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberCapabilities {
    pub can_add: bool,
    pub can_remove: bool,
    pub can_reorder: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resize_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordView {
    pub record: EntityRecord,
    pub names: BTreeMap<String, String>,
    pub limits: BTreeMap<String, FieldLimit>,
    pub outcome: Option<Outcome>,
    #[serde(default)]
    pub shared: Option<Shared>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub availability: BTreeMap<String, FieldAvailability>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub derived: Vec<DerivedValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_capabilities: Option<MemberCapabilities>,
}

/// Decoded pixels. No serde: pictures never travel as JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u16,
    pub height: u16,
    pub rgba: Vec<u8>,
}
