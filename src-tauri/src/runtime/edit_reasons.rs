//! Why an edit can't be made, in words for the person making it. Previewing and saving share them.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::runtime::entities::{map_adapter_error, EntityEditItem, FIELD_EXAMPLE};
use crate::runtime::registry::RuntimeError;
use crate::sdk::{
    AdapterError, EntityId, EntitySchema, FieldDescriptor, FieldLimit, FieldType, FieldValue,
    StagedEdit,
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
    // An agent may send the bare value.
    if value.get("kind").is_none() || value.get("value").is_none() {
        return format!(
            "{label}: must be written as {FIELD_EXAMPLE}, using the kind entity_get shows for it"
        );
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
    format!("{label}: needs {}", kind_needed(&field.field_type))
}

fn kind_needed(field_type: &FieldType) -> String {
    match field_type {
        FieldType::U8 | FieldType::U16 | FieldType::U32 => "a whole number".into(),
        FieldType::Bool => "true or false".into(),
        FieldType::Text { .. } => "text".into(),
        FieldType::Pointer => "an address in the game".into(),
        FieldType::Enum { variants } => format!("one of: {}", variants.join(", ")),
        FieldType::Bytes { len } => format!("{len} bytes"),
        FieldType::EntityRef { .. } => "another record".into(),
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
            let kind = find(field).map(|f| kind_needed(&f.field_type));
            let kind = kind.unwrap_or_else(|| "a different kind of value".into());
            format!("{}: needs {kind}", label(field))
        }
        AdapterError::UnknownField { field, .. } => no_such_field(field),
        AdapterError::UnknownEntity { schema_id, id } => {
            format!("There is no {}", record_in(schemas, schema_id, id))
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
            RuntimeError::EditRefused(format!("{schema_id} {id}: {reason}"))
        }
        _ => RuntimeError::EditRefused(reason),
    }
}

/// What to call a record that has no name of its own.
pub(super) fn record_in(schemas: &[EntitySchema], schema_id: &str, id: &EntityId) -> String {
    let schema = schemas.iter().find(|s| s.id == schema_id);
    format!("record {id} in {}", schema.map_or(schema_id, |s| &s.label))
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
