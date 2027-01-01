//! Checks a value for one field, and says what a schema calls it.

use super::problem::{problem, Details};
use super::source::Source;
use super::symbols::unknown_symbol;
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

pub(super) fn link(target_schema: &str) -> FieldType {
    FieldType::EntityRef {
        target_schema: target_schema.into(),
    }
}

/// A list of names, such as flags joined with `|`.
pub(super) fn name_list(max_len: usize) -> FieldType {
    FieldType::List(ListFieldSpec {
        item_type: Box::new(names()),
        item_constraints: FieldConstraints::default(),
        min_len: 0,
        max_len,
        empty_value: None,
        gapless: false,
        unique: false,
    })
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

pub(super) fn as_int(field: &str, value: &FieldValue, min: i64, max: i64) -> WorkspaceResult<i64> {
    let number = match *value {
        FieldValue::U8(v) => v.into(),
        FieldValue::U16(v) => v.into(),
        FieldValue::U32(v) => v.into(),
        FieldValue::I8(v) => v.into(),
        FieldValue::I16(v) => v.into(),
        FieldValue::I32(v) => v.into(),
        _ => return Err(wrong_type(field, "a whole number")),
    };
    if (min..=max).contains(&number) {
        return Ok(number);
    }
    Err(vec![problem(
        "CONSTRAINT_VIOLATION",
        Some(&path(field)),
        format!("{field} must be from {min} to {max}, not {number}."),
        format!("Use a number from {min} to {max}."),
    )
    .with("min", min)
    .with("max", max)
    .with("actual", number)])
}

pub(super) fn as_names<'v>(field: &str, value: &'v FieldValue) -> WorkspaceResult<Vec<&'v str>> {
    match value {
        FieldValue::List(items) => items.iter().map(|item| as_text(field, item)).collect(),
        _ => Err(wrong_type(field, "a list of names")),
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

/// What a script field holds when nobody has a script.
pub(super) const NO_SCRIPT: &[&str] = &["0x0", "NULL", "0"];

pub(super) fn script(
    source: &Source<'_>,
    field: &str,
    value: &FieldValue,
) -> WorkspaceResult<String> {
    let label = as_text(field, value)?;
    let scripts = source.known_scripts()?;
    if NO_SCRIPT.contains(&label) || scripts.find(label).is_some() {
        return Ok(label.into());
    }
    let mut found = unknown_symbol(&path(field), label, &["a script label"], scripts.labels());
    found.code = "SCRIPT_NOT_FOUND".into();
    found.message = format!("No script file here has the label {label:?}.");
    // It could be in a file that can't be read.
    Err(std::iter::once(found)
        .chain(scripts.unread.clone())
        .collect())
}

pub(super) fn map_id(
    source: &Source<'_>,
    field: &str,
    id: &str,
) -> Result<(), Vec<AuthoringDiagnostic>> {
    let maps = source.maps()?;
    if maps.iter().any(|m| m.id == id) {
        return Ok(());
    }
    let ids = maps.iter().map(|m| m.id.as_str());
    Err(vec![unknown_symbol(&path(field), id, &["MAP_"], ids)])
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
