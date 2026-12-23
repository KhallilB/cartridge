//! Why an edit can't be made, in words for the person making it. Previewing and saving share them.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::runtime::entities::{map_adapter_error, EntityEditItem};
use crate::runtime::registry::RuntimeError;
use crate::sdk::{
    AdapterError, EntityId, EntitySchema, FieldDescriptor, FieldLimit, FieldType, FieldValue,
    RecordView, StagedEdit,
};

/// Reads each value on its own, so a bad one is named instead of failing the whole request.
/// `limits` are this record's own, asked for only when a value is bad.
pub(super) fn read_values(
    edit: &EntityEditItem,
    schemas: &[EntitySchema],
    limits: impl FnOnce() -> BTreeMap<String, FieldLimit>,
) -> Result<StagedEdit, String> {
    let mut changes = BTreeMap::new();
    for (field, value) in &edit.fields {
        let Ok(read) = serde_json::from_value::<FieldValue>(value.clone()) else {
            let known = find_field(schemas, &edit.schema_id, field);
            return Err(known.map_or_else(
                || no_such_field(field),
                |f| bad_value(f, value, limits().get(field)),
            ));
        };
        changes.insert(field.clone(), read);
    }
    Ok(StagedEdit {
        schema_id: edit.schema_id.clone(),
        id: EntityId::from(edit.entity_id.as_str()),
        changes,
    })
}

fn bad_value(field: &FieldDescriptor, value: &Value, limit: Option<&FieldLimit>) -> String {
    let label = &field.label;
    if field.constraints.readonly {
        return format!("{label}: can't be changed");
    }
    let largest = match field.field_type {
        FieldType::U8 => Some(u64::from(u8::MAX)),
        FieldType::U16 => Some(u64::from(u16::MAX)),
        FieldType::U32 => Some(u64::from(u32::MAX)),
        _ => None,
    };
    let given = value.get("value").filter(|v| v.is_i64() || v.is_u64());
    if let (Some(largest), Some(given)) = (largest, given) {
        let min = limit.map_or(field.constraints.min, |l| l.min).unwrap_or(0);
        let max = limit
            .map_or(field.constraints.max, |l| l.max)
            .unwrap_or(largest);
        // A negative number has no u64, and is below every minimum.
        let given = given.as_u64();
        if given.is_some_and(|v| v > max) {
            if let Some(reason) = limit.and_then(|l| l.reason.as_ref()) {
                return format!("{label}: {reason}");
            }
        }
        if given.is_none_or(|v| v < min || v > max) {
            return format!("{label}: must be {min} to {max}");
        }
    }
    format!("{label}: {}", what_to_send(field))
}

fn what_to_send(field: &FieldDescriptor) -> String {
    // Only agents get this one, since the app always sends the right kind. So it shows the JSON.
    let number = |kind: &str| {
        let at_least = field.constraints.min.unwrap_or(0);
        let example = at_least.max(5).min(field.constraints.max.unwrap_or(5));
        format!(r#"send a whole number as {{"kind":"{kind}","value":{example}}}"#)
    };
    match &field.field_type {
        FieldType::U8 => number("u8"),
        FieldType::U16 => number("u16"),
        FieldType::U32 => number("u32"),
        FieldType::Bool => "needs true or false".into(),
        FieldType::Text { .. } => "needs text".into(),
        FieldType::Pointer => "needs an address in the game".into(),
        FieldType::Enum { variants } => format!("needs one of: {}", variants.join(", ")),
        FieldType::Bytes { len } => format!("needs {len} bytes"),
        FieldType::EntityRef { .. } => "needs another record".into(),
    }
}

/// `schema_id` is the edited record's kind, which gives its fields' labels.
pub(super) fn plain_reason(
    error: &AdapterError,
    schemas: &[EntitySchema],
    schema_id: &str,
) -> String {
    let find = |field: &str| find_field(schemas, schema_id, field);
    let label = |field: &str| find(field).map_or_else(|| field.to_owned(), |f| f.label.clone());
    match error {
        AdapterError::InRecord {
            schema_id, source, ..
        } => plain_reason(source, schemas, schema_id),
        AdapterError::ConstraintViolation { field, message } if field == "*" => message.clone(),
        AdapterError::ConstraintViolation { field, message } => {
            format!("{}: {message}", label(field))
        }
        AdapterError::TypeMismatch { field, .. } => {
            let wanted = find(field).map(what_to_send);
            let wanted = wanted.unwrap_or_else(|| "needs a different kind of value".into());
            format!("{}: {wanted}", label(field))
        }
        AdapterError::UnknownField { field, .. } => no_such_field(field),
        AdapterError::UnknownEntity { schema_id, id } => {
            format!("There is no {}", record_in(schemas, schema_id, id.as_str()))
        }
        AdapterError::UnknownSchema(id) => format!("There are no records called '{id}'"),
        AdapterError::OutOfBounds { .. } => "This goes past the end of the game file".into(),
        AdapterError::CodecError(message) => message.clone(),
        AdapterError::UnsupportedCapability { diagnostic, .. } => diagnostic.message.clone(),
        other => other.to_string(),
    }
}

/// The error for a whole request. An adapter's error for one record of several still says which.
/// `schema_id` is used only when the error names no record.
pub(super) fn refuse(
    command: &str,
    error: AdapterError,
    schemas: &[EntitySchema],
    schema_id: &str,
) -> RuntimeError {
    let reason = plain_reason(&error, schemas, schema_id);
    match error {
        AdapterError::DowngradedToLayer1(_) => map_adapter_error(command, error),
        AdapterError::InRecord { schema_id, id, .. } => {
            let record = record_in(schemas, &schema_id, id.as_str());
            RuntimeError::EditRefused(format!("{record}: {reason}"))
        }
        _ => RuntimeError::EditRefused(reason),
    }
}

/// What to call a record that has no name of its own.
pub(super) fn record_in(schemas: &[EntitySchema], schema_id: &str, id: &str) -> String {
    let schema = schemas.iter().find(|s| s.id == schema_id);
    format!("record {id} in {}", schema.map_or(schema_id, |s| &s.label))
}

/// What to call each of these records, given as (schema, id, view if it reads).
/// Two with the same name also get their numbers.
pub(super) fn record_names<'a>(
    schemas: &[EntitySchema],
    records: impl IntoIterator<Item = (&'a str, &'a str, Option<&'a RecordView>)>,
) -> Vec<String> {
    let records: Vec<(Option<&str>, String)> = records
        .into_iter()
        .map(|(schema_id, id, view)| {
            let name = view.and_then(|v| own_name(schemas, v));
            (name, record_in(schemas, schema_id, id))
        })
        .collect();
    let is_shared = |name: &str| records.iter().filter(|(n, _)| *n == Some(name)).count() > 1;
    let shown = |(name, number): &(Option<&str>, String)| match *name {
        None => number.clone(),
        Some(name) if is_shared(name) => format!("{name} ({number})"),
        Some(name) => name.to_owned(),
    };
    records.iter().map(shown).collect()
}

/// Its text field, as the record list shows it, or its title when it has no such field.
fn own_name<'a>(schemas: &[EntitySchema], view: &'a RecordView) -> Option<&'a str> {
    let schema = schemas.iter().find(|s| s.id == view.record.schema_id);
    let is_text = |f: &&FieldDescriptor| matches!(f.field_type, FieldType::Text { .. });
    let field = schema.and_then(|s| s.fields.iter().find(is_text));
    let name = match field.and_then(|f| view.record.fields.get(&f.name)) {
        Some(FieldValue::Text(name)) => name,
        _ => &view.outcome.as_ref()?.main.title.text,
    };
    Some(name.trim()).filter(|name| !name.is_empty())
}

fn no_such_field(field: &str) -> String {
    format!("This record has no field called '{field}'")
}

fn find_field<'a>(
    schemas: &'a [EntitySchema],
    schema_id: &str,
    field: &str,
) -> Option<&'a FieldDescriptor> {
    let schema = schemas.iter().find(|s| s.id == schema_id)?;
    schema.fields.iter().find(|f| f.name == field)
}
