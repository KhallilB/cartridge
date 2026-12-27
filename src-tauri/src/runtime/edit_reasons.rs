//! Why an edit can't be made, in words for the person making it. Previewing and saving share them.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use crate::runtime::entities::{map_adapter_error, reject_overlapping_patches, EntityEditItem};
use crate::runtime::registry::RuntimeError;
use crate::sdk::{
    AdapterError, BitFlagSpec, BytePatch, EntityId, EntitySchema, FieldAvailability,
    FieldConstraints, FieldDescriptor, FieldLimit, FieldType, FieldValue, GameAdapter,
    ListFieldSpec, RecordView, ScaledIntSpec, ScaledIntValue, StagedEdit,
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
        let enabled_in_edit = is_enabled_by_pending(before, field, &edit.fields);
        if !enabled_in_edit {
            if let Some(reason) = unavailable_reason(before, field) {
                return Err(
                    known.map_or_else(|| reason.to_owned(), |f| format!("{}: {reason}", f.label))
                );
            }
        }
        let held = before.and_then(|v| v.record.fields.get(field));
        let limit = before.and_then(|v| v.limits.get(field));
        let can_be = |read: &FieldValue| {
            if known.is_some_and(|f| has_nested_list_type(&f.field_type))
                || has_nested_list_value(read)
            {
                return false;
            }
            match (held, known) {
                // What the record already holds is never an error.
                (Some(held), _) if values_equivalent(known, held, read) => true,
                (_, Some(f)) if f.constraints.readonly => false,
                (Some(_), Some(f)) => fits_kind(&f.field_type, read) && in_range(f, limit, read),
                (None, Some(f)) if enabled_in_edit => {
                    fits_kind(&f.field_type, read) && in_range(f, limit, read)
                }
                // The adapter explains a value the record lacks.
                _ => true,
            }
        };
        let read = serde_json::from_value::<FieldValue>(value.clone()).ok();
        let Some(read) = read.filter(can_be) else {
            return Err(known.map_or_else(|| no_such_field(field), |f| bad_value(f, value, limit)));
        };
        changes.insert(field.clone(), read);
    }
    validate_member_order(edit, schemas, before, &changes)?;
    Ok(StagedEdit {
        schema_id: edit.schema_id.clone(),
        id: EntityId::from(edit.entity_id.as_str()),
        changes,
    })
}

fn validate_member_order(
    edit: &EntityEditItem,
    schemas: &[EntitySchema],
    before: Option<&RecordView>,
    changes: &BTreeMap<String, FieldValue>,
) -> Result<(), String> {
    let Some(schema) = schemas.iter().find(|s| s.id == edit.schema_id) else {
        return Ok(());
    };
    let Some(members) = schema.members.as_ref() else {
        return Ok(());
    };
    let Some(order_field) = members.order_field.as_deref() else {
        return Ok(());
    };
    let Some(order_val) = changes.get(order_field) else {
        return Ok(());
    };
    let label =
        find_field(schemas, &edit.schema_id, order_field).map_or(order_field, |f| f.label.as_str());
    if let Some(count_field) = members.count_field.as_deref() {
        if changes.contains_key(count_field) {
            return Err(format!(
                "{label}: can't change both {order_field} and {count_field} in the same edit"
            ));
        }
    }
    let FieldValue::List(items) = order_val else {
        return Err(format!("{label}: must be a list of member indices"));
    };
    let mut indices = Vec::with_capacity(items.len());
    for item in items {
        let FieldValue::U8(idx) = *item else {
            return Err(format!("{label}: must be a list of member indices"));
        };
        indices.push(idx);
    }
    let orig_size = before.and_then(|v| {
        members
            .count_field
            .as_deref()
            .and_then(|cf| v.record.fields.get(cf))
            .and_then(|val| match *val {
                FieldValue::U8(n) => Some(n),
                _ => None,
            })
            .or_else(|| match v.record.fields.get(order_field) {
                Some(FieldValue::List(list)) => u8::try_from(list.len()).ok(),
                _ => None,
            })
    });
    if orig_size == Some(0) && (members.count_field.is_some() || members.min_count > 0) {
        if indices.is_empty() {
            return Ok(());
        }
        return Err(format!(
            "{label}: there is no {} to change",
            members.label.to_lowercase()
        ));
    }
    if orig_size.is_some_and(|sz| {
        indices.len() == usize::from(sz)
            && indices
                .iter()
                .enumerate()
                .all(|(i, &idx)| usize::from(idx) == i)
    }) {
        return Ok(());
    }
    if indices.len() < usize::from(members.min_count) {
        return Err(format!("{label}: must have at least {}", members.min_count));
    }
    if indices.len() > usize::from(members.max_count) {
        return Err(format!("{label}: can have at most {}", members.max_count));
    }
    let sentinel = members.new_slot_sentinel.unwrap_or(u8::MAX);
    let mut seen = BTreeSet::new();
    let mut has_new = false;
    let mut last_existing: Option<u8> = None;
    let mut reordered = false;
    for &idx in &indices {
        if idx == sentinel {
            has_new = true;
            continue;
        }
        if orig_size.is_some_and(|sz| idx >= sz) {
            return Err(format!("{label}: member index {idx} is out of range"));
        }
        if !seen.insert(idx) {
            return Err(format!("{label}: duplicate member index {idx}"));
        }
        if last_existing.is_some_and(|prev| idx < prev) {
            reordered = true;
        }
        last_existing = Some(idx);
    }
    let caps = before.and_then(|v| v.member_capabilities.as_ref());
    let can_add = caps.map_or(members.can_add, |c| c.can_add);
    let can_remove = caps.map_or(members.can_remove, |c| c.can_remove);
    let can_reorder = caps.map_or(members.can_reorder, |c| c.can_reorder);
    let fallback_reason = caps
        .and_then(|c| c.resize_reason.as_deref())
        .or(members.resize_reason.as_deref());
    if has_new && !can_add {
        return Err(format!(
            "{label}: {}",
            fallback_reason.unwrap_or("can't add members")
        ));
    }
    if orig_size.is_some_and(|sz| seen.len() < usize::from(sz)) && !can_remove {
        return Err(format!(
            "{label}: {}",
            fallback_reason.unwrap_or("can't remove members")
        ));
    }
    if reordered && !can_reorder {
        return Err(format!(
            "{label}: {}",
            fallback_reason.unwrap_or("can't reorder members")
        ));
    }
    if let Some(limit) = members
        .count_field
        .as_deref()
        .and_then(|cf| before.and_then(|v| v.limits.get(cf)))
    {
        if let Some(min) = limit.min {
            if (indices.len() as i64) < min {
                return Err(format!("{label}: must have at least {min}"));
            }
        }
        if let Some(max) = limit.max {
            if (indices.len() as i64) > max {
                return Err(match limit.reason.as_deref() {
                    Some(reason) => format!("{label}: {reason}"),
                    None => format!("{label}: can have at most {max}"),
                });
            }
        }
    }
    Ok(())
}

/// A limit the change brings also binds the values changed with it.
pub(super) fn check_limits_after(
    edit: &StagedEdit,
    before: Option<&RecordView>,
    after: &RecordView,
    schemas: &[EntitySchema],
) -> Result<(), String> {
    for (field, value) in &edit.changes {
        let known = find_field(schemas, &edit.schema_id, field);
        if let Some(reason) = unavailable_reason(Some(after), field) {
            return Err(
                known.map_or_else(|| reason.to_owned(), |f| format!("{}: {reason}", f.label))
            );
        }
        let held = before.and_then(|v| v.record.fields.get(field));
        let limit = after.limits.get(field);
        let unchanged = held.is_some_and(|h| values_equivalent(known, h, value));
        let nested = known.is_some_and(|f| has_nested_list_type(&f.field_type))
            || has_nested_list_value(value);
        let broken = known.filter(|f| nested || (!unchanged && !in_range(f, limit, value)));
        if let Some(broken) = broken {
            return Err(bad_value(broken, &json!(value), limit));
        }
    }
    Ok(())
}

fn is_enabled_by_pending(
    view: Option<&RecordView>,
    field: &str,
    pending: &BTreeMap<String, Value>,
) -> bool {
    let Some(FieldAvailability::CanBeStored {
        enable_action: Some(action),
        ..
    }) = view.and_then(|v| v.availability.get(field))
    else {
        return false;
    };
    pending
        .get(&action.field)
        .and_then(|raw| serde_json::from_value::<FieldValue>(raw.clone()).ok())
        .is_some_and(|val| val == action.value)
}

fn unavailable_reason<'a>(view: Option<&'a RecordView>, field: &str) -> Option<&'a str> {
    match view?.availability.get(field)? {
        FieldAvailability::Stored => None,
        FieldAvailability::CanBeStored { reason, .. } | FieldAvailability::NotStored { reason } => {
            Some(reason.as_str())
        }
    }
}

fn values_equivalent(
    field: Option<&FieldDescriptor>,
    held: &FieldValue,
    value: &FieldValue,
) -> bool {
    if held == value {
        return true;
    }
    if let (
        Some(FieldDescriptor {
            field_type: FieldType::ScaledInt(spec),
            ..
        }),
        FieldValue::ScaledInt(cur),
        FieldValue::ScaledInt(req),
    ) = (field, held, value)
    {
        return spec.values_equivalent(*cur, *req);
    }
    false
}

fn has_nested_list_type(field_type: &FieldType) -> bool {
    matches!(field_type, FieldType::List(spec) if matches!(*spec.item_type, FieldType::List(_)))
}

fn has_nested_list_value(value: &FieldValue) -> bool {
    matches!(value, FieldValue::List(items) if items.iter().any(|item| matches!(item, FieldValue::List(_))))
}

fn declared_bit_mask(bits: &[BitFlagSpec]) -> u32 {
    bits.iter()
        .filter(|flag| flag.bit < 32)
        .fold(0u32, |acc, flag| acc | (1u32 << flag.bit))
}

/// False when a value violates its type or record limits.
fn in_range(field: &FieldDescriptor, limit: Option<&FieldLimit>, value: &FieldValue) -> bool {
    value_in_range(&field.field_type, &field.constraints, limit, value)
}

fn value_in_range(
    field_type: &FieldType,
    constraints: &FieldConstraints,
    limit: Option<&FieldLimit>,
    value: &FieldValue,
) -> bool {
    match (field_type, value) {
        (
            FieldType::U8
            | FieldType::U16
            | FieldType::U32
            | FieldType::I8
            | FieldType::I16
            | FieldType::I32,
            _,
        ) => {
            let Some(number) = int_value(value) else {
                return false;
            };
            number_range_for(field_type, constraints, limit)
                .is_none_or(|(min, max)| (min..=max).contains(&number))
        }
        (FieldType::ScaledInt(spec), FieldValue::ScaledInt(val)) => scaled_in_range(*spec, *val),
        (
            FieldType::Bitset {
                bits,
                min_selected,
                max_selected,
            },
            FieldValue::Bitset(mask),
        ) => bitset_in_range(bits, *min_selected, *max_selected, *mask),
        (FieldType::List(spec), FieldValue::List(items)) => list_in_range(spec, items),
        _ => true,
    }
}

fn int_value(value: &FieldValue) -> Option<i64> {
    match *value {
        FieldValue::U8(v) => Some(v.into()),
        FieldValue::U16(v) => Some(v.into()),
        FieldValue::U32(v) => Some(v.into()),
        FieldValue::I8(v) => Some(v.into()),
        FieldValue::I16(v) => Some(v.into()),
        FieldValue::I32(v) => Some(v.into()),
        _ => None,
    }
}

fn scaled_in_range(spec: ScaledIntSpec, val: ScaledIntValue) -> bool {
    if !spec.is_valid() {
        return false;
    }
    match (val.display, val.raw) {
        (None, None) => false,
        (Some(d), None) => d <= spec.display_max,
        (None, Some(r)) => r <= spec.raw_max,
        (Some(d), Some(r)) => {
            d <= spec.display_max && r <= spec.raw_max && spec.raw_to_display(r) == Some(d)
        }
    }
}

fn bitset_in_range(
    bits: &[BitFlagSpec],
    min_selected: Option<u8>,
    max_selected: Option<u8>,
    mask: u32,
) -> bool {
    let declared = declared_bit_mask(bits);
    if mask & !declared != 0 {
        return false;
    }
    let count = mask.count_ones();
    min_selected.is_none_or(|min| count >= u32::from(min))
        && max_selected.is_none_or(|max| count <= u32::from(max))
}

fn has_gap(spec: &ListFieldSpec, items: &[FieldValue]) -> bool {
    if !spec.gapless {
        return false;
    }
    let Some(empty) = spec.empty_value.as_deref() else {
        return false;
    };
    let mut seen_empty = false;
    for item in items {
        if item == empty {
            seen_empty = true;
        } else if seen_empty {
            return true;
        }
    }
    false
}

fn has_duplicate(spec: &ListFieldSpec, items: &[FieldValue]) -> bool {
    if !spec.unique {
        return false;
    }
    for (idx, a) in items.iter().enumerate() {
        if spec.empty_value.as_deref() == Some(a) {
            continue;
        }
        if items.get(idx + 1..).is_some_and(|rest| rest.contains(a)) {
            return true;
        }
    }
    false
}

fn non_empty_count(empty: Option<&FieldValue>, items: &[FieldValue]) -> usize {
    match empty {
        Some(empty) => items.iter().filter(|item| *item != empty).count(),
        None => items.len(),
    }
}

fn list_in_range(spec: &ListFieldSpec, items: &[FieldValue]) -> bool {
    if matches!(*spec.item_type, FieldType::List(_)) {
        return false;
    }
    if non_empty_count(spec.empty_value.as_deref(), items) < spec.min_len
        || items.len() > spec.max_len
    {
        return false;
    }
    if has_gap(spec, items) || has_duplicate(spec, items) {
        return false;
    }
    items.iter().all(|item| {
        if matches!(item, FieldValue::List(_)) {
            return false;
        }
        if !spec.gapless && spec.empty_value.as_deref() == Some(item) {
            return true;
        }
        fits_kind(&spec.item_type, item)
            && value_in_range(&spec.item_type, &spec.item_constraints, None, item)
    })
}

fn fits_kind(field_type: &FieldType, value: &FieldValue) -> bool {
    match (field_type, value) {
        (FieldType::U8, FieldValue::U8(_))
        | (FieldType::U16, FieldValue::U16(_))
        | (FieldType::U32, FieldValue::U32(_))
        | (FieldType::I8, FieldValue::I8(_))
        | (FieldType::I16, FieldValue::I16(_))
        | (FieldType::I32, FieldValue::I32(_))
        | (FieldType::Bool, FieldValue::Bool(_))
        | (FieldType::Text { .. }, FieldValue::Text(_))
        | (FieldType::Pointer, FieldValue::Pointer(_))
        | (FieldType::Enum { .. }, FieldValue::Enum(_))
        | (FieldType::Bytes { .. }, FieldValue::Bytes(_))
        | (FieldType::EntityRef { .. }, FieldValue::EntityRef(_))
        | (FieldType::ScaledInt(_), FieldValue::ScaledInt(_))
        | (FieldType::Bitset { .. }, FieldValue::Bitset(_)) => true,
        (FieldType::List(spec), FieldValue::List(items)) => {
            !matches!(*spec.item_type, FieldType::List(_))
                && items.iter().all(|item| {
                    !matches!(item, FieldValue::List(_)) && fits_kind(&spec.item_type, item)
                })
        }
        _ => false,
    }
}

fn bad_value(field: &FieldDescriptor, value: &Value, limit: Option<&FieldLimit>) -> String {
    let label = &field.label;
    if field.constraints.readonly {
        return format!("{label}: can't be changed");
    }
    let how = || format!("{label}: {}", what_to_send(field, Some(value), limit));
    match &field.field_type {
        FieldType::ScaledInt(spec) => {
            if let Ok(FieldValue::ScaledInt(v)) =
                serde_json::from_value::<FieldValue>(value.clone())
            {
                if v.display.is_some_and(|d| d > spec.display_max) {
                    return format!("{label}: must be 0 to {}", spec.display_max);
                }
                if let (Some(d), Some(r)) = (v.display, v.raw) {
                    if r > spec.raw_max || spec.raw_to_display(r) != Some(d) {
                        return how();
                    }
                }
                if v.raw.is_some_and(|r| r > spec.raw_max) {
                    return format!("{label}: raw must be 0 to {}", spec.raw_max);
                }
            }
            return how();
        }
        FieldType::Bitset {
            bits,
            min_selected,
            max_selected,
        } => {
            if let Ok(FieldValue::Bitset(mask)) =
                serde_json::from_value::<FieldValue>(value.clone())
            {
                let declared = declared_bit_mask(bits);
                if mask & !declared != 0 {
                    return format!("{label}: contains unknown flags");
                }
                let count = mask.count_ones();
                if let Some(min) = min_selected.filter(|&min| count < u32::from(min)) {
                    return format!("{label}: select at least {min}");
                }
                if let Some(max) = max_selected.filter(|&max| count > u32::from(max)) {
                    return format!("{label}: select at most {max}");
                }
            }
            return how();
        }
        FieldType::List(spec) => {
            if matches!(*spec.item_type, FieldType::List(_)) {
                return format!("{label}: nested lists are not supported");
            }
            if let Ok(FieldValue::List(items)) = serde_json::from_value::<FieldValue>(value.clone())
            {
                if items.iter().any(|item| matches!(item, FieldValue::List(_))) {
                    return format!("{label}: nested lists are not supported");
                }
                if !items.iter().all(|item| fits_kind(&spec.item_type, item)) {
                    return how();
                }
                if non_empty_count(spec.empty_value.as_deref(), &items) < spec.min_len {
                    return format!("{label}: must have at least {}", spec.min_len);
                }
                if items.len() > spec.max_len {
                    return format!("{label}: can have at most {}", spec.max_len);
                }
                if has_gap(spec, &items) {
                    return format!("{label}: can't leave an empty slot before another entry");
                }
                if has_duplicate(spec, &items) {
                    return format!("{label}: can't repeat entries");
                }
                if let Some((min, max)) =
                    number_range_for(&spec.item_type, &spec.item_constraints, None)
                {
                    return format!("{label}: entries must be {min} to {max}");
                }
            }
            return how();
        }
        _ => {}
    }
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
    number_range_for(&field.field_type, &field.constraints, limit)
}

fn number_range_for(
    field_type: &FieldType,
    bounds: &FieldConstraints,
    limit: Option<&FieldLimit>,
) -> Option<(i64, i64)> {
    let (smallest, largest) = match field_type {
        FieldType::U8 => (0, u8::MAX.into()),
        FieldType::U16 => (0, u16::MAX.into()),
        FieldType::U32 => (0, u32::MAX.into()),
        FieldType::I8 => (i8::MIN.into(), i8::MAX.into()),
        FieldType::I16 => (i16::MIN.into(), i16::MAX.into()),
        FieldType::I32 => (i32::MIN.into(), i32::MAX.into()),
        _ => return None,
    };
    let (min, max) = limit.map_or((bounds.min, bounds.max), |l| (l.min, l.max));
    let within = |end: Option<i64>, or: i64| end.map_or(or, |end| end.clamp(smallest, largest));
    Some((within(min, smallest), within(max, largest)))
}

fn example_scalar_at(
    field_type: &FieldType,
    bounds: &FieldConstraints,
    index: usize,
    count: usize,
) -> Value {
    let offset = i64::try_from(index).unwrap_or(i64::MAX);
    let span = i64::try_from(count.saturating_sub(1)).unwrap_or(i64::MAX);
    let number = number_range_for(field_type, bounds, None).map_or(offset, |(min, max)| {
        let start = 5.max(min).min(max.saturating_sub(span).max(min));
        start.saturating_add(offset).min(max)
    });
    match field_type {
        FieldType::U8 => json!({"kind": "u8", "value": number}),
        FieldType::U16 => json!({"kind": "u16", "value": number}),
        FieldType::U32 => json!({"kind": "u32", "value": number}),
        FieldType::I8 => json!({"kind": "i8", "value": number}),
        FieldType::I16 => json!({"kind": "i16", "value": number}),
        FieldType::I32 => json!({"kind": "i32", "value": number}),
        FieldType::Bool => json!({"kind": "bool", "value": index.is_multiple_of(2)}),
        FieldType::Text { max_len } => {
            let letter = char::from(b'A' + (index % 26) as u8);
            let text = if *max_len == 0 {
                String::new()
            } else {
                letter.to_string()
            };
            json!({"kind": "text", "value": text})
        }
        FieldType::Pointer => json!({"kind": "pointer", "value": index}),
        FieldType::Enum { variants } => {
            json!({"kind": "enum", "value": variants.get(index).or_else(|| variants.first())})
        }
        FieldType::Bytes { len } => json!({"kind": "bytes", "value": vec![index as u8; *len]}),
        FieldType::EntityRef { .. } => {
            json!({"kind": "entity_ref", "value": (index + 1).to_string()})
        }
        FieldType::ScaledInt(spec) => {
            let d = 15.min(spec.display_max).saturating_sub(index as u32);
            json!({"kind": "scaled_int", "value": {"display": d}})
        }
        FieldType::Bitset {
            bits, min_selected, ..
        } => {
            let take = usize::from(min_selected.unwrap_or(1));
            let mask = bits
                .iter()
                .filter(|f| f.bit < 32)
                .skip(index)
                .take(take)
                .fold(0u32, |acc, f| acc | (1u32 << f.bit));
            json!({"kind": "bitset", "value": mask})
        }
        FieldType::List(_) => json!({"kind": "list", "value": []}),
    }
}

/// How to write this field's value. Only agents get this, since the app always sends the right kind.
/// The example is what was `sent`, when the field can hold it.
fn what_to_send(
    field: &FieldDescriptor,
    sent: Option<&Value>,
    limit: Option<&FieldLimit>,
) -> String {
    if let FieldType::ScaledInt(spec) = &field.field_type {
        let inner = sent.map(|sent| sent.get("value").unwrap_or(sent));
        let given_display = inner
            .and_then(|v| {
                v.get("display")
                    .and_then(Value::as_u64)
                    .or_else(|| v.as_u64())
            })
            .and_then(|d| u32::try_from(d).ok())
            .filter(|&d| d <= spec.display_max);
        let display = given_display.unwrap_or_else(|| 15.min(spec.display_max));
        let example = json!({"kind": "scaled_int", "value": {"display": display}});
        return format!("send {} as {example}", field.name);
    }
    let number = number_range(field, limit).map_or(0, |(min, max)| 5.max(min).min(max));
    let (kind, plain) = match &field.field_type {
        FieldType::U8 => ("u8", json!(number)),
        FieldType::U16 => ("u16", json!(number)),
        FieldType::U32 => ("u32", json!(number)),
        FieldType::I8 => ("i8", json!(number)),
        FieldType::I16 => ("i16", json!(number)),
        FieldType::I32 => ("i32", json!(number)),
        FieldType::Bool => ("bool", json!(true)),
        FieldType::Text { .. } => ("text", json!("A")),
        FieldType::Pointer => ("pointer", json!(0)),
        FieldType::Enum { variants } => ("enum", json!(variants.first())),
        FieldType::Bytes { len } => ("bytes", json!(vec![0; *len])),
        FieldType::EntityRef { .. } => ("entity_ref", json!("1")),
        FieldType::ScaledInt(_) => unreachable!(),
        FieldType::Bitset {
            bits, min_selected, ..
        } => {
            let take = usize::from(min_selected.unwrap_or(1));
            let mask = bits
                .iter()
                .filter(|f| f.bit < 32)
                .take(take)
                .fold(0u32, |acc, f| acc | (1u32 << f.bit));
            ("bitset", json!(mask))
        }
        FieldType::List(spec) => {
            let items = if matches!(*spec.item_type, FieldType::List(_)) || spec.max_len == 0 {
                Vec::new()
            } else {
                let count = spec.min_len.max(1).min(spec.max_len);
                (0..count)
                    .map(|i| {
                        let idx = if spec.unique { i } else { 0 };
                        example_scalar_at(&spec.item_type, &spec.item_constraints, idx, count)
                    })
                    .collect()
            };
            ("list", json!(items))
        }
    };
    let written = |value: &Value| json!({"kind": kind, "value": value});
    let can_hold = |value: &&Value| {
        let read = serde_json::from_value::<FieldValue>(written(value));
        read.is_ok_and(|read| match (&field.field_type, &read) {
            (FieldType::Text { max_len }, FieldValue::Text(v)) => v.chars().count() <= *max_len,
            (FieldType::Enum { variants }, FieldValue::Enum(v)) => variants.contains(v),
            (FieldType::Bytes { len }, FieldValue::Bytes(v)) => v.len() == *len,
            _ => fits_kind(&field.field_type, &read) && in_range(field, limit, &read),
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

    #[test]
    fn runtime_edit_reasons_refuses_nested_list_empty_scaled_int_and_matches_display_noop() {
        use crate::sdk::{
            BitFlagSpec, EntityRecord, IntStorage, ListFieldSpec, ScaledIntSpec, ScaledIntValue,
        };

        let scaled_spec = ScaledIntSpec {
            storage: IntStorage::U16,
            raw_max: 255,
            display_max: 31,
        };
        let schema = EntitySchema {
            id: "vessels".into(),
            label: "Vessels".into(),
            fields: vec![
                FieldDescriptor {
                    name: "balance".into(),
                    label: "Balance".into(),
                    field_type: FieldType::I32,
                    constraints: FieldConstraints {
                        min: Some(-500),
                        max: Some(500),
                        readonly: false,
                    },
                    display: FieldDisplay::default(),
                },
                FieldDescriptor {
                    name: "strength".into(),
                    label: "Strength".into(),
                    field_type: FieldType::ScaledInt(scaled_spec),
                    constraints: FieldConstraints::default(),
                    display: FieldDisplay::default(),
                },
                FieldDescriptor {
                    name: "flags".into(),
                    label: "Flags".into(),
                    field_type: FieldType::Bitset {
                        bits: vec![
                            BitFlagSpec {
                                bit: 0,
                                label: "Rig".into(),
                                description: None,
                            },
                            BitFlagSpec {
                                bit: 1,
                                label: "Signal".into(),
                                description: None,
                            },
                            BitFlagSpec {
                                bit: 2,
                                label: "Repair".into(),
                                description: None,
                            },
                        ],
                        min_selected: Some(1),
                        max_selected: Some(2),
                    },
                    constraints: FieldConstraints::default(),
                    display: FieldDisplay::default(),
                },
                FieldDescriptor {
                    name: "skills".into(),
                    label: "Skills".into(),
                    field_type: FieldType::List(ListFieldSpec {
                        item_type: Box::new(FieldType::U16),
                        item_constraints: FieldConstraints {
                            min: Some(1),
                            max: Some(300),
                            readonly: false,
                        },
                        min_len: 1,
                        max_len: 4,
                        empty_value: Some(Box::new(FieldValue::U16(0))),
                        gapless: true,
                        unique: true,
                    }),
                    constraints: FieldConstraints::default(),
                    display: FieldDisplay::default(),
                },
                FieldDescriptor {
                    name: "nested".into(),
                    label: "Nested".into(),
                    field_type: FieldType::List(ListFieldSpec {
                        item_type: Box::new(FieldType::List(ListFieldSpec {
                            item_type: Box::new(FieldType::U8),
                            item_constraints: FieldConstraints::default(),
                            min_len: 0,
                            max_len: 2,
                            empty_value: None,
                            gapless: false,
                            unique: false,
                        })),
                        item_constraints: FieldConstraints::default(),
                        min_len: 0,
                        max_len: 2,
                        empty_value: None,
                        gapless: false,
                        unique: false,
                    }),
                    constraints: FieldConstraints::default(),
                    display: FieldDisplay::default(),
                },
            ],
            operations: Vec::new(),
            creation_template: None,
            members: None,
        };
        let schemas = [schema];
        let before = RecordView {
            record: EntityRecord {
                schema_id: "vessels".into(),
                id: "0".into(),
                fields: BTreeMap::from([
                    ("balance".into(), FieldValue::I32(-10)),
                    (
                        "strength".into(),
                        FieldValue::ScaledInt(ScaledIntValue {
                            display: Some(12),
                            raw: Some(100),
                        }),
                    ),
                    ("flags".into(), FieldValue::Bitset(0b001)),
                    (
                        "skills".into(),
                        FieldValue::List(vec![FieldValue::U16(10), FieldValue::U16(20)]),
                    ),
                    ("nested".into(), FieldValue::List(Vec::new())),
                ]),
            },
            names: BTreeMap::new(),
            limits: BTreeMap::new(),
            outcome: None,
            shared: None,
            availability: BTreeMap::new(),
            derived: Vec::new(),
            member_capabilities: None,
        };
        let edit_one = |field: &str, value: Value| EntityEditItem {
            schema_id: "vessels".into(),
            entity_id: "0".into(),
            fields: BTreeMap::from([(field.into(), value)]),
        };

        // I32 accepts negative in-range and rejects out-of-range.
        assert!(read_values(
            &edit_one("balance", json!({"kind": "i32", "value": -250})),
            &schemas,
            Some(&before),
        )
        .is_ok());
        assert!(read_values(
            &edit_one("balance", json!({"kind": "i32", "value": -600})),
            &schemas,
            Some(&before),
        )
        .is_err());

        // ScaledInt display-only no-op matches existing held raw=100 (display=12) cleanly.
        let noop_edit = read_values(
            &edit_one(
                "strength",
                json!({"kind": "scaled_int", "value": {"display": 12}}),
            ),
            &schemas,
            Some(&before),
        )
        .expect("display-only no-op must succeed");
        assert!(check_limits_after(&noop_edit, Some(&before), &before, &schemas).is_ok());

        // ScaledInt refuses {}, unknown keys, new raw > raw_max, and disagreeing {display, raw}.
        let empty_err = read_values(
            &edit_one("strength", json!({"kind": "scaled_int", "value": {}})),
            &schemas,
            Some(&before),
        )
        .expect_err("empty scaled_int must fail");
        assert!(
            empty_err.contains(r#"{"kind":"scaled_int","value":{"display":15}}"#),
            "{empty_err}"
        );
        assert!(read_values(
            &edit_one(
                "strength",
                json!({"kind": "scaled_int", "value": {"display": 10, "extra": 1}}),
            ),
            &schemas,
            Some(&before),
        )
        .is_err());
        assert!(read_values(
            &edit_one(
                "strength",
                json!({"kind": "scaled_int", "value": {"raw": 256}})
            ),
            &schemas,
            Some(&before),
        )
        .is_err());
        let conflict_err = read_values(
            &edit_one(
                "strength",
                json!({"kind": "scaled_int", "value": {"display": 31, "raw": 10}}),
            ),
            &schemas,
            Some(&before),
        )
        .expect_err("disagreeing display and raw must fail");
        assert!(
            conflict_err.contains(r#"{"kind":"scaled_int","value":{"display":31}}"#),
            "{conflict_err}"
        );

        // Bitset enforces min_selected, max_selected, and rejects undeclared bits.
        assert!(read_values(
            &edit_one("flags", json!({"kind": "bitset", "value": 0b011})),
            &schemas,
            Some(&before),
        )
        .is_ok());
        assert!(read_values(
            &edit_one("flags", json!({"kind": "bitset", "value": 0})),
            &schemas,
            Some(&before),
        )
        .is_err());
        assert!(read_values(
            &edit_one("flags", json!({"kind": "bitset", "value": 0b111})),
            &schemas,
            Some(&before),
        )
        .is_err());
        assert!(read_values(
            &edit_one("flags", json!({"kind": "bitset", "value": 0b1001})),
            &schemas,
            Some(&before),
        )
        .is_err());

        // List enforces min_len, max_len, gapless, unique, item bounds, and max nesting depth 1.
        assert!(read_values(
            &edit_one(
                "skills",
                json!({"kind": "list", "value": [{"kind": "u16", "value": 5}, {"kind": "u16", "value": 9}]}),
            ),
            &schemas,
            Some(&before),
        )
        .is_ok());
        for bad_list in [
            json!({"kind": "list", "value": []}),
            json!({"kind": "list", "value": [
                {"kind": "u16", "value": 1}, {"kind": "u16", "value": 2},
                {"kind": "u16", "value": 3}, {"kind": "u16", "value": 4},
                {"kind": "u16", "value": 5}
            ]}),
            json!({"kind": "list", "value": [{"kind": "u16", "value": 0}, {"kind": "u16", "value": 5}]}),
            json!({"kind": "list", "value": [{"kind": "u16", "value": 5}, {"kind": "u16", "value": 5}]}),
            json!({"kind": "list", "value": [{"kind": "u16", "value": 301}]}),
        ] {
            assert!(
                read_values(
                    &edit_one("skills", bad_list.clone()),
                    &schemas,
                    Some(&before)
                )
                .is_err(),
                "{bad_list}"
            );
        }
        assert!(read_values(
            &edit_one("nested", json!({"kind": "list", "value": []})),
            &schemas,
            Some(&before),
        )
        .is_err());
        assert!(read_values(
            &edit_one(
                "skills",
                json!({"kind": "list", "value": [{"kind": "list", "value": []}]}),
            ),
            &schemas,
            Some(&before),
        )
        .is_err());

        // P1-2: wrong item kind inside List<U16> returns a what_to_send hint, not a range error.
        for wrong_items in [
            json!({"kind": "list", "value": [{"kind": "u8", "value": 5}]}),
            json!({"kind": "list", "value": [{"kind": "text", "value": "oops"}]}),
        ] {
            let err = read_values(&edit_one("skills", wrong_items), &schemas, Some(&before))
                .expect_err("wrong item kind must fail");
            assert!(
                err.contains(r#"send skills as {"kind":"list""#),
                "expected what_to_send hint, got: {err}"
            );
            assert!(
                !err.contains("entries must be"),
                "must not emit numeric range error for wrong item kind: {err}"
            );
        }

        // Trailing empty_value slots cannot satisfy min_len, and unique lists emit distinct samples.
        let extra_schema = EntitySchema {
            id: "lists".into(),
            label: "Lists".into(),
            fields: vec![
                FieldDescriptor {
                    name: "gapped".into(),
                    label: "Gapped".into(),
                    field_type: FieldType::List(ListFieldSpec {
                        item_type: Box::new(FieldType::U16),
                        item_constraints: FieldConstraints {
                            min: Some(1),
                            max: Some(300),
                            readonly: false,
                        },
                        min_len: 1,
                        max_len: 4,
                        empty_value: Some(Box::new(FieldValue::U16(0))),
                        gapless: false,
                        unique: false,
                    }),
                    constraints: FieldConstraints::default(),
                    display: FieldDisplay::default(),
                },
                FieldDescriptor {
                    name: "pair".into(),
                    label: "Pair".into(),
                    field_type: FieldType::List(ListFieldSpec {
                        item_type: Box::new(FieldType::U16),
                        item_constraints: FieldConstraints::default(),
                        min_len: 2,
                        max_len: 4,
                        empty_value: Some(Box::new(FieldValue::U16(0))),
                        gapless: true,
                        unique: true,
                    }),
                    constraints: FieldConstraints::default(),
                    display: FieldDisplay::default(),
                },
            ],
            operations: Vec::new(),
            creation_template: None,
            members: None,
        };
        let extra_before = RecordView {
            record: EntityRecord {
                schema_id: "lists".into(),
                id: "0".into(),
                fields: BTreeMap::from([
                    ("gapped".into(), FieldValue::List(vec![FieldValue::U16(1)])),
                    (
                        "pair".into(),
                        FieldValue::List(vec![FieldValue::U16(1), FieldValue::U16(2)]),
                    ),
                ]),
            },
            names: BTreeMap::new(),
            limits: BTreeMap::new(),
            outcome: None,
            shared: None,
            availability: BTreeMap::new(),
            derived: Vec::new(),
            member_capabilities: None,
        };
        let list_edit = |field: &str, value: Value| EntityEditItem {
            schema_id: "lists".into(),
            entity_id: "0".into(),
            fields: BTreeMap::from([(field.into(), value)]),
        };
        assert!(read_values(
            &list_edit(
                "gapped",
                json!({"kind": "list", "value": [{"kind": "u16", "value": 0}]})
            ),
            std::slice::from_ref(&extra_schema),
            Some(&extra_before),
        )
        .is_err());
        assert!(read_values(
            &list_edit(
                "pair",
                json!({"kind": "list", "value": [{"kind": "u16", "value": 5}, {"kind": "u16", "value": 0}]}),
            ),
            std::slice::from_ref(&extra_schema),
            Some(&extra_before),
        )
        .is_err());
        let pair_hint = what_to_send(&extra_schema.fields[1], None, None);
        assert!(
            pair_hint.contains(r#"[{"kind":"u16","value":5},{"kind":"u16","value":6}]"#),
            "unique list hint must emit distinct items: {pair_hint}"
        );

        // P2-2: sibling edit and echoing existing raw > raw_max on ScaledInt both succeed; new raw > raw_max fails.
        let mut over_max_before = before.clone();
        over_max_before.record.fields.insert(
            "strength".into(),
            FieldValue::ScaledInt(ScaledIntValue {
                display: None,
                raw: Some(300),
            }),
        );
        assert!(read_values(
            &EntityEditItem {
                schema_id: "vessels".into(),
                entity_id: "0".into(),
                fields: BTreeMap::from([
                    ("balance".into(), json!({"kind": "i32", "value": 42})),
                    (
                        "strength".into(),
                        json!({"kind": "scaled_int", "value": {"raw": 300}})
                    ),
                ]),
            },
            &schemas,
            Some(&over_max_before),
        )
        .is_ok());
        assert!(read_values(
            &edit_one(
                "strength",
                json!({"kind": "scaled_int", "value": {"raw": 301}})
            ),
            &schemas,
            Some(&over_max_before),
        )
        .is_err());
    }

    #[test]
    fn edit_reasons_refuses_can_be_stored_and_not_stored_fields_with_reason() {
        use crate::sdk::{EntityRecord, FieldAvailability};

        let schema = EntitySchema {
            id: "vessels".into(),
            label: "Vessels".into(),
            fields: vec![
                FieldDescriptor {
                    name: "crew_0_gear".into(),
                    label: "Crew 1 gear".into(),
                    field_type: FieldType::U16,
                    constraints: FieldConstraints::default(),
                    display: FieldDisplay::default(),
                },
                FieldDescriptor {
                    name: "crew_0_evs".into(),
                    label: "Crew 1 EVs".into(),
                    field_type: FieldType::U8,
                    constraints: FieldConstraints {
                        min: None,
                        max: None,
                        readonly: true,
                    },
                    display: FieldDisplay::default(),
                },
                FieldDescriptor {
                    name: "crew_0_lvl".into(),
                    label: "Crew 1 level".into(),
                    field_type: FieldType::U8,
                    constraints: FieldConstraints {
                        min: Some(1),
                        max: Some(100),
                        readonly: false,
                    },
                    display: FieldDisplay::default(),
                },
            ],
            operations: Vec::new(),
            creation_template: None,
            members: None,
        };
        let schemas = [schema];
        let before = RecordView {
            record: EntityRecord {
                schema_id: "vessels".into(),
                id: "0".into(),
                fields: BTreeMap::from([("crew_0_lvl".into(), FieldValue::U8(10))]),
            },
            names: BTreeMap::new(),
            limits: BTreeMap::new(),
            outcome: None,
            shared: None,
            availability: BTreeMap::from([
                (
                    "crew_0_gear".into(),
                    FieldAvailability::CanBeStored {
                        reason: "This layout does not store gear yet.".into(),
                        enable_action: None,
                    },
                ),
                (
                    "crew_0_evs".into(),
                    FieldAvailability::NotStored {
                        reason: "Always 0 on normal crews; changing them requires new code.".into(),
                    },
                ),
                ("crew_0_lvl".into(), FieldAvailability::Stored),
            ]),
            derived: Vec::new(),
            member_capabilities: None,
        };
        let edit_one = |field: &str, value: Value| EntityEditItem {
            schema_id: "vessels".into(),
            entity_id: "0".into(),
            fields: BTreeMap::from([(field.into(), value)]),
        };

        let gear_err = read_values(
            &edit_one("crew_0_gear", json!({"kind": "u16", "value": 5})),
            &schemas,
            Some(&before),
        )
        .expect_err("CanBeStored must be refused");
        assert_eq!(
            gear_err,
            "Crew 1 gear: This layout does not store gear yet."
        );

        let ev_err = read_values(
            &edit_one("crew_0_evs", json!({"kind": "u8", "value": 4})),
            &schemas,
            Some(&before),
        )
        .expect_err("NotStored must be refused with declared reason");
        assert_eq!(
            ev_err,
            "Crew 1 EVs: Always 0 on normal crews; changing them requires new code."
        );

        let stored_edit = read_values(
            &edit_one("crew_0_lvl", json!({"kind": "u8", "value": 12})),
            &schemas,
            Some(&before),
        )
        .expect("Stored field remains editable");
        assert!(check_limits_after(&stored_edit, Some(&before), &before, &schemas).is_ok());

        let mut after_locked = before.clone();
        after_locked.availability.insert(
            "crew_0_lvl".into(),
            FieldAvailability::CanBeStored {
                reason: "Layout no longer stores level.".into(),
                enable_action: None,
            },
        );
        let after_err = check_limits_after(&stored_edit, Some(&before), &after_locked, &schemas)
            .expect_err("after availability refusal must trigger");
        assert_eq!(after_err, "Crew 1 level: Layout no longer stores level.");
    }

    #[test]
    fn read_values_accepts_can_be_stored_field_when_enable_action_is_in_same_edit() {
        use crate::sdk::{EnableStorageAction, EntityRecord};

        let schema = EntitySchema {
            id: "vessels".into(),
            label: "Vessels".into(),
            fields: vec![
                FieldDescriptor {
                    name: "crew_has_gear".into(),
                    label: "Crew gear".into(),
                    field_type: FieldType::Bool,
                    constraints: FieldConstraints::default(),
                    display: FieldDisplay::default(),
                },
                FieldDescriptor {
                    name: "crew_0_gear".into(),
                    label: "Crew 1 gear".into(),
                    field_type: FieldType::U16,
                    constraints: FieldConstraints {
                        min: Some(0),
                        max: Some(50),
                        readonly: false,
                    },
                    display: FieldDisplay::default(),
                },
            ],
            operations: Vec::new(),
            creation_template: None,
            members: None,
        };
        let schemas = [schema];
        let before = RecordView {
            record: EntityRecord {
                schema_id: "vessels".into(),
                id: "0".into(),
                fields: BTreeMap::from([("crew_has_gear".into(), FieldValue::Bool(false))]),
            },
            names: BTreeMap::new(),
            limits: BTreeMap::new(),
            outcome: None,
            shared: None,
            availability: BTreeMap::from([(
                "crew_0_gear".into(),
                FieldAvailability::CanBeStored {
                    reason: "This layout does not store gear yet.".into(),
                    enable_action: Some(EnableStorageAction {
                        label: "Store gear".into(),
                        impact: "Upgrades in place.".into(),
                        field: "crew_has_gear".into(),
                        value: FieldValue::Bool(true),
                    }),
                },
            )]),
            derived: Vec::new(),
            member_capabilities: None,
        };

        // Without crew_has_gear=true, crew_0_gear is still refused.
        let alone = EntityEditItem {
            schema_id: "vessels".into(),
            entity_id: "0".into(),
            fields: BTreeMap::from([("crew_0_gear".into(), json!({"kind": "u16", "value": 10}))]),
        };
        assert!(read_values(&alone, &schemas, Some(&before)).is_err());

        // With crew_has_gear=true in the same edit, valid crew_0_gear passes and out-of-range fails.
        let together = EntityEditItem {
            schema_id: "vessels".into(),
            entity_id: "0".into(),
            fields: BTreeMap::from([
                (
                    "crew_has_gear".into(),
                    json!({"kind": "bool", "value": true}),
                ),
                ("crew_0_gear".into(), json!({"kind": "u16", "value": 10})),
            ]),
        };
        let staged = read_values(&together, &schemas, Some(&before))
            .expect("simultaneous enable_action + CanBeStored field should pass");
        assert_eq!(
            staged.changes.get("crew_0_gear"),
            Some(&FieldValue::U16(10))
        );

        let out_of_range = EntityEditItem {
            schema_id: "vessels".into(),
            entity_id: "0".into(),
            fields: BTreeMap::from([
                (
                    "crew_has_gear".into(),
                    json!({"kind": "bool", "value": true}),
                ),
                ("crew_0_gear".into(), json!({"kind": "u16", "value": 99})),
            ]),
        };
        assert_eq!(
            read_values(&out_of_range, &schemas, Some(&before))
                .expect_err("out-of-range newly enabled field must still fail"),
            "Crew 1 gear: must be 0 to 50"
        );
    }

    #[test]
    fn member_order_refuses_duplicates_out_of_range_conflicting_size_min_max_and_full_free_space() {
        use crate::sdk::{EntityRecord, ListFieldSpec, MemberSchema};

        let schema = EntitySchema {
            id: "vessels".into(),
            label: "Vessels".into(),
            fields: vec![
                FieldDescriptor {
                    name: "crew_size".into(),
                    label: "Crew size".into(),
                    field_type: FieldType::U8,
                    constraints: FieldConstraints {
                        min: Some(1),
                        max: Some(4),
                        readonly: false,
                    },
                    display: FieldDisplay::default(),
                },
                FieldDescriptor {
                    name: "crew_order".into(),
                    label: "Crew order".into(),
                    field_type: FieldType::List(ListFieldSpec {
                        item_type: Box::new(FieldType::U8),
                        item_constraints: FieldConstraints {
                            min: Some(0),
                            max: Some(255),
                            readonly: false,
                        },
                        min_len: 1,
                        max_len: 4,
                        empty_value: None,
                        gapless: false,
                        unique: false,
                    }),
                    constraints: FieldConstraints::default(),
                    display: FieldDisplay::default(),
                },
            ],
            operations: Vec::new(),
            creation_template: None,
            members: Some(MemberSchema {
                label: "Crew".into(),
                item_label: "Member".into(),
                min_count: 1,
                max_count: 4,
                count_field: Some("crew_size".into()),
                order_field: Some("crew_order".into()),
                new_slot_sentinel: Some(255),
                groups: Vec::new(),
                can_add: true,
                can_remove: true,
                can_reorder: true,
                resize_reason: None,
            }),
        };
        let schemas = [schema];
        let before = RecordView {
            record: EntityRecord {
                schema_id: "vessels".into(),
                id: "0".into(),
                fields: BTreeMap::from([
                    ("crew_size".into(), FieldValue::U8(2)),
                    (
                        "crew_order".into(),
                        FieldValue::List(vec![FieldValue::U8(0), FieldValue::U8(1)]),
                    ),
                ]),
            },
            names: BTreeMap::new(),
            limits: BTreeMap::from([(
                "crew_size".into(),
                FieldLimit {
                    min: Some(1),
                    max: Some(4),
                    reason: None,
                },
            )]),
            outcome: None,
            shared: None,
            availability: BTreeMap::new(),
            derived: Vec::new(),
            member_capabilities: None,
        };

        let list = |xs: &[u8]| {
            json!({
                "kind": "list",
                "value": xs.iter().map(|&v| json!({"kind": "u8", "value": v})).collect::<Vec<_>>()
            })
        };

        // Valid reorder, remove-middle, and multi-add with 255 sentinel pass.
        for valid in [&[1, 0][..], &[0][..], &[0, 1, 255, 255][..]] {
            let edit = EntityEditItem {
                schema_id: "vessels".into(),
                entity_id: "0".into(),
                fields: BTreeMap::from([("crew_order".into(), list(valid))]),
            };
            assert!(
                read_values(&edit, &schemas, Some(&before)).is_ok(),
                "expected valid order {valid:?} to pass"
            );
        }

        // Duplicate existing index.
        let dup = EntityEditItem {
            schema_id: "vessels".into(),
            entity_id: "0".into(),
            fields: BTreeMap::from([("crew_order".into(), list(&[0, 0]))]),
        };
        assert!(read_values(&dup, &schemas, Some(&before)).is_err());

        // Index >= orig_size (other than 255).
        let oob = EntityEditItem {
            schema_id: "vessels".into(),
            entity_id: "0".into(),
            fields: BTreeMap::from([("crew_order".into(), list(&[0, 2]))]),
        };
        assert!(read_values(&oob, &schemas, Some(&before)).is_err());

        // Conflicting order_field + count_field in same edit.
        let conflict = EntityEditItem {
            schema_id: "vessels".into(),
            entity_id: "0".into(),
            fields: BTreeMap::from([
                ("crew_order".into(), list(&[0])),
                ("crew_size".into(), json!({"kind": "u8", "value": 1})),
            ]),
        };
        assert!(read_values(&conflict, &schemas, Some(&before)).is_err());

        // Below min_count and above max_count.
        let too_few = EntityEditItem {
            schema_id: "vessels".into(),
            entity_id: "0".into(),
            fields: BTreeMap::from([("crew_order".into(), list(&[]))]),
        };
        assert!(read_values(&too_few, &schemas, Some(&before)).is_err());

        let too_many = EntityEditItem {
            schema_id: "vessels".into(),
            entity_id: "0".into(),
            fields: BTreeMap::from([("crew_order".into(), list(&[0, 1, 255, 255, 255]))]),
        };
        assert!(read_values(&too_many, &schemas, Some(&before)).is_err());

        // Growing when dynamic count limit is capped (e.g. free space full).
        let mut full_before = before.clone();
        full_before.limits.insert(
            "crew_size".into(),
            FieldLimit {
                min: Some(1),
                max: Some(2),
                reason: Some("Not enough free space left in this game file".into()),
            },
        );
        let grow = EntityEditItem {
            schema_id: "vessels".into(),
            entity_id: "0".into(),
            fields: BTreeMap::from([("crew_order".into(), list(&[0, 1, 255]))]),
        };
        let err = read_values(&grow, &schemas, Some(&full_before))
            .expect_err("growing past capped limit must be refused");
        assert!(
            err.contains("free space"),
            "expected dynamic limit reason, got {err}"
        );

        // Reorder still allowed when free space is full.
        let reorder = EntityEditItem {
            schema_id: "vessels".into(),
            entity_id: "0".into(),
            fields: BTreeMap::from([("crew_order".into(), list(&[1, 0]))]),
        };
        assert!(read_values(&reorder, &schemas, Some(&full_before)).is_ok());

        // Same-length replacement [0, 255] refused when can_remove is false.
        let mut no_remove_schemas = schemas.clone();
        no_remove_schemas[0].members.as_mut().unwrap().can_remove = false;
        let replace = EntityEditItem {
            schema_id: "vessels".into(),
            entity_id: "0".into(),
            fields: BTreeMap::from([("crew_order".into(), list(&[0, 255]))]),
        };
        assert!(
            read_values(&replace, &no_remove_schemas, Some(&before)).is_err(),
            "same-length replacement [0, 255] must be refused when can_remove is false"
        );

        // Per-record member_capabilities override disables reorder/remove with its plain reason.
        let mut shared_full = before.clone();
        shared_full.member_capabilities = Some(crate::sdk::MemberCapabilities {
            can_add: false,
            can_remove: false,
            can_reorder: false,
            resize_reason: Some(
                "Not enough free space left in this game file to copy this shared group.".into(),
            ),
        });
        let err_reorder = read_values(&reorder, &schemas, Some(&shared_full))
            .expect_err("reorder must be refused by member_capabilities");
        assert!(err_reorder.contains("copy this shared group"));
        let remove = EntityEditItem {
            schema_id: "vessels".into(),
            entity_id: "0".into(),
            fields: BTreeMap::from([("crew_order".into(), list(&[0]))]),
        };
        let err_remove = read_values(&remove, &schemas, Some(&shared_full))
            .expect_err("remove must be refused by member_capabilities");
        assert!(err_remove.contains("copy this shared group"));
    }
}
