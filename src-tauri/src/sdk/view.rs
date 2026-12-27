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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordView {
    pub record: EntityRecord,
    pub names: BTreeMap<String, String>,
    pub limits: BTreeMap<String, FieldLimit>,
    pub outcome: Option<Outcome>,
    #[serde(default)]
    pub shared: Option<Shared>,
}

/// Decoded pixels. No serde: pictures never travel as JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u16,
    pub height: u16,
    pub rgba: Vec<u8>,
}
