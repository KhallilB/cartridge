use std::collections::BTreeMap;

use serde::Deserialize;

use crate::adapters::gen3::field_codec::read_le_word;
use crate::adapters::gen3::names::{NameListConfig, NameReader};
use crate::adapters::gen3_engine::{
    check_int_bounds, decode_hex, read_profile_field, record_span, ProfileField, ProfileFieldKind,
    ProfileLoadError, SignatureCheck, TableDescriptor,
};
use crate::sdk::FieldValue;

/// Optional per-table ROM sanity check; failure disables only that table.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableShapeCheck {
    /// Require every record's field values to satisfy declared bounds, masks, and list rules.
    #[serde(default)]
    pub check_fields: bool,
    /// Name lists that must open cleanly on this ROM for this table to stay active.
    #[serde(default)]
    pub required_name_lists: Vec<String>,
    /// Fixed byte checks relative to ROM offsets.
    #[serde(default)]
    pub byte_checks: Vec<SignatureCheck>,
    /// Padding spans inside every record that must equal `value`.
    #[serde(default)]
    pub padding_checks: Vec<PaddingCheck>,
}

/// Byte span inside every table record expected to hold a constant padding byte.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaddingCheck {
    pub offset: usize,
    pub length: usize,
    pub value: u8,
}

pub(crate) fn validate_shape_check(
    tid: &str,
    table: &TableDescriptor,
    check: &TableShapeCheck,
    name_lists: &BTreeMap<String, NameListConfig>,
    rom_size: usize,
) -> Result<(), ProfileLoadError> {
    for list in &check.required_name_lists {
        if !name_lists.contains_key(list) {
            return Err(ProfileLoadError(format!(
                "table '{tid}' shape_check uses unknown name list '{list}'"
            )));
        }
    }
    for byte_check in &check.byte_checks {
        let expected = decode_hex(&byte_check.expected_hex)?;
        if expected.is_empty() {
            return Err(ProfileLoadError(format!(
                "table '{tid}' shape_check '{}' has empty hex",
                byte_check.name
            )));
        }
        let end = byte_check
            .offset
            .checked_add(expected.len())
            .ok_or_else(|| {
                ProfileLoadError(format!(
                    "table '{tid}' shape_check '{}' offset overflow",
                    byte_check.name
                ))
            })?;
        if end > rom_size {
            return Err(ProfileLoadError(format!(
                "table '{tid}' shape_check '{}' exceeds rom_size",
                byte_check.name
            )));
        }
    }
    for pad in &check.padding_checks {
        let end = pad.offset.checked_add(pad.length);
        if pad.length == 0 || end.is_none_or(|e| e > table.record_size) {
            return Err(ProfileLoadError(format!(
                "table '{tid}' shape_check padding span exceeds record_size"
            )));
        }
    }
    Ok(())
}

pub(crate) fn check_table_shape(
    rom: &[u8],
    table_id: &str,
    table: &TableDescriptor,
    check: &TableShapeCheck,
    name_lists: &BTreeMap<String, NameListConfig>,
) -> Result<(), String> {
    for byte_check in &check.byte_checks {
        let expected = decode_hex(&byte_check.expected_hex).map_err(|e| e.0)?;
        let end = byte_check
            .offset
            .checked_add(expected.len())
            .ok_or_else(|| format!("table '{table_id}' byte check overflow"))?;
        if rom.get(byte_check.offset..end) != Some(expected.as_slice()) {
            return Err(format!(
                "table '{table_id}' byte check '{}' failed",
                byte_check.name
            ));
        }
    }
    for list_id in &check.required_name_lists {
        let cfg = name_lists
            .get(list_id)
            .ok_or_else(|| format!("table '{table_id}' missing name list '{list_id}'"))?;
        NameReader::open_in(rom, cfg, name_lists)
            .map_err(|e| format!("table '{table_id}' name list '{list_id}': {e}"))?;
    }
    if !check.check_fields && check.padding_checks.is_empty() {
        return Ok(());
    }
    for idx in 0..table.count {
        let (start, end) = record_span(rom.len(), table, table_id, idx)
            .map_err(|e| format!("table '{table_id}' record {idx}: {e}"))?;
        let rec = rom
            .get(start..end)
            .ok_or_else(|| format!("table '{table_id}' record {idx} out of bounds"))?;
        for pad in &check.padding_checks {
            let pad_end = pad
                .offset
                .checked_add(pad.length)
                .ok_or_else(|| format!("table '{table_id}' padding overflow"))?;
            let slice = rec
                .get(pad.offset..pad_end)
                .ok_or_else(|| format!("table '{table_id}' padding out of bounds"))?;
            if slice.iter().any(|&b| b != pad.value) {
                return Err(format!(
                    "table '{table_id}' record {idx} has unexpected padding"
                ));
            }
        }
        if check.check_fields {
            for field in &table.fields {
                check_record_field(rec, field, rom.len(), start)
                    .map_err(|e| format!("table '{table_id}' record {idx}: {e}"))?;
            }
        }
    }
    Ok(())
}

fn check_record_field(
    rec: &[u8],
    field: &ProfileField,
    rom_len: usize,
    rec_start: usize,
) -> Result<(), String> {
    let spec = field.spec();
    if field.kind == ProfileFieldKind::Bitset {
        let end = field
            .offset
            .checked_add(field.length)
            .ok_or_else(|| format!("field '{}' offset overflow", field.name))?;
        let slice = rec
            .get(field.offset..end)
            .ok_or_else(|| format!("field '{}' out of bounds", field.name))?;
        // Inspect the unmasked word so reserved bits fail the shape check.
        let raw = read_le_word(slice, &field.name).map_err(|e| e.to_string())?;
        let declared = spec.declared_bit_mask();
        if raw & !declared != 0 {
            return Err(format!("field '{}' has undeclared bits set", field.name));
        }
        let count = (raw & declared).count_ones();
        if field.min_selected.is_some_and(|min| count < u32::from(min)) {
            return Err(format!("field '{}' has too few bits selected", field.name));
        }
        if field.max_selected.is_some_and(|max| count > u32::from(max)) {
            return Err(format!("field '{}' has too many bits selected", field.name));
        }
        return Ok(());
    }
    let val = read_profile_field(rec, field, rom_len, rec_start).map_err(|e| e.to_string())?;
    match val {
        FieldValue::List(items) => check_list_field(field, &items),
        other => check_scalar_value(&field.name, &other, spec.field_min(), spec.field_max()),
    }
}

fn check_list_field(field: &ProfileField, items: &[FieldValue]) -> Result<(), String> {
    let spec = field.spec();
    let empty = spec.empty_field_value();
    let min_len = field.min_len.unwrap_or(0);
    let max_len = field.max_len.unwrap_or(0);
    let non_empty = match empty.as_ref() {
        Some(empty_val) => items.iter().filter(|item| *item != empty_val).count(),
        None => items.len(),
    };
    if non_empty < min_len || items.len() > max_len {
        return Err(format!("field '{}' list length out of range", field.name));
    }
    if field.gapless {
        if let Some(ref empty_val) = empty {
            let mut seen_empty = false;
            for item in items {
                if item == empty_val {
                    seen_empty = true;
                } else if seen_empty {
                    return Err(format!("field '{}' has a gap", field.name));
                }
            }
        }
    }
    if field.unique {
        for (idx, a) in items.iter().enumerate() {
            if empty.as_ref() == Some(a) {
                continue;
            }
            if items.get(idx + 1..).is_some_and(|rest| rest.contains(a)) {
                return Err(format!("field '{}' has duplicate entries", field.name));
            }
        }
    }
    for item in items {
        if !field.gapless && empty.as_ref() == Some(item) {
            continue;
        }
        check_scalar_value(&field.name, item, field.item_min, field.item_max)?;
    }
    Ok(())
}

fn check_scalar_value(
    name: &str,
    val: &FieldValue,
    min: Option<i64>,
    max: Option<i64>,
) -> Result<(), String> {
    let num = match *val {
        FieldValue::U8(v) => Some(i64::from(v)),
        FieldValue::U16(v) => Some(i64::from(v)),
        FieldValue::U32(v) => Some(i64::from(v)),
        FieldValue::I8(v) => Some(i64::from(v)),
        FieldValue::I16(v) => Some(i64::from(v)),
        FieldValue::I32(v) => Some(i64::from(v)),
        _ => None,
    };
    if let Some(num) = num {
        check_int_bounds(name, num, min, max).map_err(|e| e.to_string())?;
    }
    Ok(())
}
