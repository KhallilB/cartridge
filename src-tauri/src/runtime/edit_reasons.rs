//! Why an edit can't be made, in words for the person making it. Previewing and saving share them.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use crate::runtime::entities::{map_adapter_error, reject_overlapping_patches, EntityEditItem};
use crate::runtime::registry::RuntimeError;
use crate::sdk::{
    AdapterError, BytePatch, EntityId, EntitySchema, FieldDescriptor, FieldLimit, FieldType,
    FieldValue, GameAdapter, RecordView, StagedEdit,
};

/// Reads each value on its own, so a bad one is named instead of failing the whole request.
/// `before` is the record as it is, if it can be read. It may set limits of its own.
pub(super) fn read_values(
    edit: &EntityEditItem,
    schemas: &[EntitySchema],
    before: Option<&RecordView>,
) -> Result<StagedEdit, String> {
    let mut changes = BTreeMap::new();
    for (field, value) in &edit.fields {
        let known = find_field(schemas, &edit.schema_id, field);
        let held = before.and_then(|v| v.record.fields.get(field));
        let limit = before.and_then(|v| v.limits.get(field));
        let can_be = |read: &FieldValue| match (held, known) {
            // What the record already holds is never an error.
            (Some(held), _) if held == read => true,
            (_, Some(f)) if f.constraints.readonly => false,
            (Some(_), Some(f)) => fits_kind(&f.field_type, read) && in_range(f, limit, read),
            // The adapter explains a value the record lacks.
            _ => true,
        };
        let read = serde_json::from_value::<FieldValue>(value.clone()).ok();
        let Some(read) = read.filter(can_be) else {
            return Err(known.map_or_else(|| no_such_field(field), |f| bad_value(f, value, limit)));
        };
        changes.insert(field.clone(), read);
    }
    Ok(StagedEdit {
        schema_id: edit.schema_id.clone(),
        id: EntityId::from(edit.entity_id.as_str()),
        changes,
    })
}

/// A limit the change brings also binds the values changed with it.
pub(super) fn check_limits_after(
    edit: &StagedEdit,
    before: Option<&RecordView>,
    after: &RecordView,
    schemas: &[EntitySchema],
) -> Result<(), String> {
    for (field, value) in &edit.changes {
        let held = before.and_then(|v| v.record.fields.get(field));
        let limit = after.limits.get(field);
        let known = find_field(schemas, &edit.schema_id, field);
        let broken = known.filter(|f| held != Some(value) && !in_range(f, limit, value));
        if let Some(broken) = broken {
            return Err(bad_value(broken, &json!(value), limit));
        }
    }
    Ok(())
}

/// False only for a number past its limits: the record's own, or else its field's.
fn in_range(field: &FieldDescriptor, limit: Option<&FieldLimit>, value: &FieldValue) -> bool {
    let number: i64 = match *value {
        FieldValue::U8(v) => v.into(),
        FieldValue::U16(v) => v.into(),
        FieldValue::U32(v) => v.into(),
        FieldValue::I8(v) => v.into(),
        FieldValue::I16(v) => v.into(),
        _ => return true,
    };
    number_range(field, limit).is_none_or(|(min, max)| (min..=max).contains(&number))
}

fn fits_kind(field_type: &FieldType, value: &FieldValue) -> bool {
    matches!(
        (field_type, value),
        (FieldType::U8, FieldValue::U8(_))
            | (FieldType::U16, FieldValue::U16(_))
            | (FieldType::U32, FieldValue::U32(_))
            | (FieldType::I8, FieldValue::I8(_))
            | (FieldType::I16, FieldValue::I16(_))
            | (FieldType::Bool, FieldValue::Bool(_))
            | (FieldType::Text { .. }, FieldValue::Text(_))
            | (FieldType::Pointer, FieldValue::Pointer(_))
            | (FieldType::Enum { .. }, FieldValue::Enum(_))
            | (FieldType::Bytes { .. }, FieldValue::Bytes(_))
            | (FieldType::EntityRef { .. }, FieldValue::EntityRef(_))
    )
}

fn bad_value(field: &FieldDescriptor, value: &Value, limit: Option<&FieldLimit>) -> String {
    let label = &field.label;
    if field.constraints.readonly {
        return format!("{label}: can't be changed");
    }
    let how = || format!("{label}: {}", what_to_send(field, Some(value), limit));
    let Some((min, max)) = number_range(field, limit) else {
        return how();
    };
    let reason = limit.and_then(|l| l.reason.as_ref());
    // An agent may send the bare number.
    let given = value.get("value").unwrap_or(value);
    // A number past every type is past every maximum too.
    let given = given.as_i64().or(given.as_u64().map(|_| i64::MAX));
    if let Some(reason) = reason.filter(|_| min == max || given.is_some_and(|v| v > max)) {
        return format!("{label}: {reason}");
    }
    if given.is_some_and(|v| v < min || v > max) {
        return format!("{label}: must be {min} to {max}");
    }
    how()
}

/// The whole numbers this field takes, or `None` when it isn't a number.
/// The record's own limit replaces the field's. Neither goes past what the type holds.
fn number_range(field: &FieldDescriptor, limit: Option<&FieldLimit>) -> Option<(i64, i64)> {
    let (smallest, largest) = match field.field_type {
        FieldType::U8 => (0, u8::MAX.into()),
        FieldType::U16 => (0, u16::MAX.into()),
        FieldType::U32 => (0, u32::MAX.into()),
        FieldType::I8 => (i8::MIN.into(), i8::MAX.into()),
        FieldType::I16 => (i16::MIN.into(), i16::MAX.into()),
        _ => return None,
    };
    let bounds = &field.constraints;
    let (min, max) = limit.map_or((bounds.min, bounds.max), |l| (l.min, l.max));
    let within = |end: Option<i64>, or: i64| end.map_or(or, |end| end.clamp(smallest, largest));
    Some((within(min, smallest), within(max, largest)))
}

/// How to write this field's value. Only agents get this, since the app always sends the right kind.
/// The example is what was `sent`, when the field can hold it.
fn what_to_send(
    field: &FieldDescriptor,
    sent: Option<&Value>,
    limit: Option<&FieldLimit>,
) -> String {
    let number = number_range(field, limit).map_or(0, |(min, max)| 5.max(min).min(max));
    let (kind, plain) = match &field.field_type {
        FieldType::U8 => ("u8", json!(number)),
        FieldType::U16 => ("u16", json!(number)),
        FieldType::U32 => ("u32", json!(number)),
        FieldType::I8 => ("i8", json!(number)),
        FieldType::I16 => ("i16", json!(number)),
        FieldType::Bool => ("bool", json!(true)),
        FieldType::Text { .. } => ("text", json!("A")),
        FieldType::Pointer => ("pointer", json!(0)),
        FieldType::Enum { variants } => ("enum", json!(variants.first())),
        FieldType::Bytes { len } => ("bytes", json!(vec![0; *len])),
        FieldType::EntityRef { .. } => ("entity_ref", json!("1")),
    };
    let written = |value: &Value| json!({"kind": kind, "value": value});
    let can_hold = |value: &&Value| {
        let read = serde_json::from_value::<FieldValue>(written(value));
        read.is_ok_and(|read| match (&field.field_type, &read) {
            (FieldType::Text { max_len }, FieldValue::Text(v)) => v.chars().count() <= *max_len,
            (FieldType::Enum { variants }, FieldValue::Enum(v)) => variants.contains(v),
            (FieldType::Bytes { len }, FieldValue::Bytes(v)) => v.len() == *len,
            _ => in_range(field, limit, &read),
        })
    };
    // An agent may send the bare value.
    let sent = sent.map(|sent| sent.get("value").unwrap_or(sent));
    let example = written(sent.filter(can_hold).unwrap_or(&plain));
    let more = match &field.field_type {
        FieldType::Enum { variants } => format!(", one of: {}", variants.join(", ")),
        FieldType::Bytes { len } => format!(", always {len} bytes"),
        _ => String::new(),
    };
    format!("send {} as {example}{more}", field.name)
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
            let wanted = find(field).map(|f| what_to_send(f, None, None));
            let wanted = wanted.unwrap_or_else(|| "needs a different kind of value".into());
            format!("{}: {wanted}", label(field))
        }
        AdapterError::UnknownField { field, .. } => no_such_field(field),
        AdapterError::UnknownEntity { schema_id, id } => {
            format!("There is no {}", record_in(schemas, schema_id, id.as_str()))
        }
        AdapterError::UnknownSchema(id) => format!("This game has no kind of record called '{id}'"),
        AdapterError::OutOfBounds { .. } => "This goes past the end of the game file".into(),
        AdapterError::CodecError(message) => message.clone(),
        AdapterError::UnsupportedCapability { diagnostic, .. } => diagnostic.message.clone(),
        other => other.to_string(),
    }
}

/// The error for a whole request. An adapter's error for one record of several still says which.
/// `schema_id` is used only when the error names no record.
pub(super) fn refuse(
    error: AdapterError,
    schemas: &[EntitySchema],
    schema_id: &str,
) -> RuntimeError {
    let reason = plain_reason(&error, schemas, schema_id);
    match error {
        AdapterError::DowngradedToLayer1(_) => map_adapter_error(error),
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

/// What the record list calls each record, by kind and id.
pub(super) type Listed = BTreeMap<String, BTreeMap<EntityId, String>>;

/// A kind that can't be listed is left out, and so is a blank name.
pub(super) fn listed_names<'a>(
    adapter: &dyn GameAdapter,
    rom: &[u8],
    schema_ids: impl IntoIterator<Item = &'a str>,
) -> Listed {
    let kinds: BTreeSet<&str> = schema_ids.into_iter().collect();
    let list = |kind: &str| {
        let records = adapter.list_entities(rom, kind).ok()?.into_iter();
        let named = records.filter(|r| !r.label.trim().is_empty());
        Some((kind.to_owned(), named.map(|r| (r.id, r.label)).collect()))
    };
    kinds.into_iter().filter_map(list).collect()
}

/// What to call each of these records, given as (schema, id, view if it reads).
/// Two with the same name also get their numbers.
pub(super) fn record_names<'a>(
    schemas: &[EntitySchema],
    listed: &'a Listed,
    records: impl IntoIterator<Item = (&'a str, &'a str, Option<&'a RecordView>)>,
) -> Vec<String> {
    let records: Vec<(Option<&str>, String)> = records
        .into_iter()
        .map(|(schema_id, id, view)| {
            let listed = listed
                .get(schema_id)
                .and_then(|names| names.get(&id.into()));
            let title = || Some(view?.outcome.as_ref()?.main.title.text.trim());
            let name = listed.map(|name| name.trim()).or_else(title);
            let name = name.filter(|name| !name.is_empty());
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

/// What to call each edited record. Reads them all, so ask only once something is refused.
pub(super) fn edited_names(
    adapter: &dyn GameAdapter,
    rom: &[u8],
    edits: &[EntityEditItem],
) -> Vec<String> {
    let view = |edit: &EntityEditItem| {
        let id = EntityId::from(edit.entity_id.as_str());
        adapter.view_entity(rom, &edit.schema_id, &id).ok()
    };
    let views: Vec<_> = edits.iter().map(view).collect();
    let listed = listed_names(adapter, rom, edits.iter().map(|e| &*e.schema_id));
    let records = edits.iter().zip(&views);
    record_names(
        adapter.schemas(),
        &listed,
        records.map(|(e, view)| (&*e.schema_id, &*e.entity_id, view.as_ref())),
    )
}

/// Names the first two records that write the same place.
pub(super) fn overlap_reason(staged: &[Vec<BytePatch>], names: &[String]) -> Option<String> {
    let mut later = staged.iter().zip(names).enumerate();
    later.find_map(|(nth, (own, name))| {
        let mut earlier = staged.iter().zip(names).take(nth);
        let clashes =
            |other: &[BytePatch]| reject_overlapping_patches(&[other, own].concat()).is_err();
        let (_, other) = earlier.find(|(other, _)| clashes(other))?;
        Some(format!(
            "{other} and {name} change the same part of the game. Keep only one of them."
        ))
    })
}

fn no_such_field(field: &str) -> String {
    format!("This record has no value called '{field}'")
}

pub(super) fn find_field<'a>(
    schemas: &'a [EntitySchema],
    schema_id: &str,
    field: &str,
) -> Option<&'a FieldDescriptor> {
    let schema = schemas.iter().find(|s| s.id == schema_id)?;
    schema.fields.iter().find(|f| f.name == field)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sdk::{FieldConstraints, FieldDisplay};

    #[test]
    fn a_limit_past_what_the_value_can_hold_is_narrowed_to_it() {
        let crew = FieldDescriptor {
            name: "crew".into(),
            label: "Crew".into(),
            field_type: FieldType::U8,
            constraints: FieldConstraints::default(),
            display: FieldDisplay::default(),
        };
        let limit = |min, max| FieldLimit {
            min: Some(min),
            max: Some(max),
            reason: None,
        };
        let below = limit(-5, 10);
        for (given, limit, reason) in [
            (-3, &below, "Crew: must be 0 to 10"),
            (300, &limit(2, 900), "Crew: must be 2 to 255"),
        ] {
            let given = serde_json::json!({"kind": "u8", "value": given});
            assert_eq!(bad_value(&crew, &given, Some(limit)), reason);
        }
    }
}
