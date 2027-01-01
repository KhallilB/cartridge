//! Checks a value for one field, and says what a schema calls it.

use super::problem::{problem, Details};
use super::source::Source;
use crate::sdk::*;

pub(super) fn field(name: &str, label: &str, field_type: FieldType) -> FieldDescriptor {
    FieldDescriptor {
        name: name.into(),
        label: label.into(),
        field_type,
        constraints: FieldConstraints::default(),
        display: FieldDisplay::default(),
    }
}

pub(super) fn read_only(mut field: FieldDescriptor) -> FieldDescriptor {
    field.constraints.readonly = true;
    field
}

pub(super) fn names() -> FieldType {
    FieldType::Text { max_len: 64 }
}

pub(super) fn path(field: &str) -> String {
    format!("/fields/{field}")
}

fn wrong_type(field: &str, wanted: &str) -> Vec<AuthoringDiagnostic> {
    vec![problem(
        "TYPE_MISMATCH",
        Some(&path(field)),
        format!("{field} needs {wanted}."),
        format!("Send {wanted}."),
    )]
}

pub(super) fn as_text<'v>(field: &str, value: &'v FieldValue) -> WorkspaceResult<&'v str> {
    match value {
        FieldValue::Text(v) | FieldValue::Enum(v) | FieldValue::EntityRef(v) => Ok(v),
        _ => Err(wrong_type(field, "a text value")),
    }
}

pub(super) fn as_bool(field: &str, value: &FieldValue) -> WorkspaceResult<bool> {
    match value {
        FieldValue::Bool(on) => Ok(*on),
        _ => Err(wrong_type(field, "true or false")),
    }
}

/// A name the folder defines, as it is.
pub(super) fn symbol(
    source: &Source<'_>,
    field: &str,
    value: &FieldValue,
    prefixes: &[&str],
) -> WorkspaceResult<String> {
    let name = as_text(field, value)?;
    let symbols = source.symbols()?;
    symbols.check(&path(field), name, prefixes)?;
    Ok(name.into())
}

pub(super) fn unknown_entity(schema_id: &str, id: &str) -> Vec<AuthoringDiagnostic> {
    vec![problem(
        "ENTITY_REF_MISSING",
        Some("/id"),
        format!("There is no record {id:?} in {schema_id}."),
        "Use an id this folder has, or op=\"upsert\" with a match_key.",
    )
    .with("schema_id", schema_id)
    .with("id", id)]
}

pub(super) fn unknown_field(schema_id: &str, field: &str) -> AuthoringDiagnostic {
    problem(
        "UNKNOWN_FIELD",
        Some(&path(field)),
        format!("A record in {schema_id} has no value called {field:?} that can be changed."),
        "Remove it, or use a field authoring_capabilities lists.",
    )
}

/// An internal span didn't line up, so nothing is written.
pub(super) fn cannot_place(path: &str) -> Vec<AuthoringDiagnostic> {
    vec![super::problem::unreadable(
        path,
        1,
        "this change can't be placed exactly",
    )]
}
