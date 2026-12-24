//! A map as squares and marks, in the words any game can use.

use serde::{Deserialize, Serialize};

use super::game::EntityId;
use super::view::OutcomePicture;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordRef {
    pub schema_id: String,
    pub id: EntityId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkKind {
    Person,
    Door,
    Sign,
    Item,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reach {
    pub squares: u16,
    pub directions: Vec<Direction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapMark {
    pub kind: MarkKind,
    pub name: String,
    pub x: u16,
    pub y: u16,
    /// `None`: shown, never editable.
    pub record: Option<RecordRef>,
    /// The record behind this one, as a fight is behind a person.
    pub linked: Option<RecordRef>,
    /// `None`: draw the plain marker.
    pub picture: Option<OutcomePicture>,
    pub reach: Option<Reach>,
    /// The map a door leads to.
    pub leads_to: Option<EntityId>,
    /// What it is, for marks that can't be changed.
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapLook {
    pub map: RecordRef,
    pub name: String,
    pub width: u16,
    pub height: u16,
    /// One string per row, one character per square: `.` open, `#` solid.
    pub rows: Vec<String>,
    pub marks: Vec<MapMark>,
}
