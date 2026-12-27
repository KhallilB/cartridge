use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::adapters::gen3_engine::{
    check_int_bounds, decode_gen3_text, encode_gen3_text, ProfileFieldKind, ProfileLoadError,
};
use crate::sdk::{
    AdapterError, BitFlagSpec, FieldConstraints, FieldType, FieldValue, IntStorage, ListFieldSpec,
    ScaledIntSpec, ScaledIntValue,
};

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileBitFlag {
    pub bit: u8,
    pub label: String,
    pub description: Option<String>,
}

/// Borrowed codec view shared by top-level `ProfileField` and repeating `MemberField`.
pub(crate) struct FieldSpecRef<'a> {
    pub(crate) name: &'a str,
    pub(crate) kind: ProfileFieldKind,
    pub(crate) length: usize,
    pub(crate) bits: Option<(u8, u8)>,
    pub(crate) min: Option<i64>,
    pub(crate) max: Option<i64>,
    pub(crate) readonly: bool,
    pub(crate) raw_max: Option<u32>,
    pub(crate) display_max: Option<u32>,
    pub(crate) flags: &'a [ProfileBitFlag],
    pub(crate) min_selected: Option<u8>,
    pub(crate) max_selected: Option<u8>,
    pub(crate) item_kind: Option<ProfileFieldKind>,
    pub(crate) item_length: Option<usize>,
    pub(crate) min_len: Option<usize>,
    pub(crate) max_len: Option<usize>,
    pub(crate) item_min: Option<i64>,
    pub(crate) item_max: Option<i64>,
    pub(crate) empty_value: Option<i64>,
    pub(crate) gapless: bool,
    pub(crate) unique: bool,
}

impl FieldSpecRef<'_> {
    pub(crate) fn effective_length(&self) -> Option<usize> {
        if self.kind == ProfileFieldKind::List {
            let computed = self.max_len?.checked_mul(self.item_length?)?;
            if self.length != 0 && self.length != computed {
                return None;
            }
            return Some(computed);
        }
        Some(self.length)
    }

    pub(crate) fn uses_packed_word(&self) -> bool {
        self.bits.is_some() || self.kind == ProfileFieldKind::Bitset
    }

    pub(crate) fn validate(&self, context: &str) -> Result<usize, ProfileLoadError> {
        let err = |msg: &str| ProfileLoadError(format!("{context} field '{}' {msg}", self.name));
        if !is_integer_kind(self.kind) && (self.min.is_some() || self.max.is_some()) {
            return Err(err("sets min or max on a non-integer field"));
        }
        if self.kind != ProfileFieldKind::ScaledInt
            && (self.raw_max.is_some() || self.display_max.is_some())
        {
            return Err(err("sets scaled_int attributes on a non-scaled field"));
        }
        if self.kind != ProfileFieldKind::Bitset
            && (!self.flags.is_empty()
                || self.min_selected.is_some()
                || self.max_selected.is_some())
        {
            return Err(err("sets bitset attributes on a non-bitset field"));
        }
        if self.kind != ProfileFieldKind::List
            && (self.item_kind.is_some()
                || self.item_length.is_some()
                || self.min_len.is_some()
                || self.max_len.is_some()
                || self.item_min.is_some()
                || self.item_max.is_some()
                || self.empty_value.is_some()
                || self.gapless
                || self.unique)
        {
            return Err(err("sets list attributes on a non-list field"));
        }

        if let Some((first, width)) = self.bits {
            let word_bits = match self.length {
                1 => 8u8,
                2 => 16u8,
                4 => 32u8,
                _ => return Err(err("has invalid word length for bits")),
            };
            let kind_ok = match self.kind {
                ProfileFieldKind::Bool => width == 1,
                ProfileFieldKind::U8 => width <= 8,
                ProfileFieldKind::U16 => width <= 16,
                ProfileFieldKind::U32 => width <= 32,
                _ => false,
            };
            if !kind_ok || width == 0 || first.checked_add(width).is_none_or(|e| e > word_bits) {
                return Err(err("has invalid bits"));
            }
            return Ok(self.length);
        }

        match self.kind {
            ProfileFieldKind::ScaledInt => {
                let storage = int_storage_for(self.length)
                    .ok_or_else(|| err("has invalid scaled_int length"))?;
                let (Some(raw_max), Some(display_max)) = (self.raw_max, self.display_max) else {
                    return Err(err("scaled_int requires raw_max and display_max"));
                };
                let spec = ScaledIntSpec {
                    storage,
                    raw_max,
                    display_max,
                };
                if !spec.is_valid() {
                    return Err(err("has invalid scaled_int bounds"));
                }
                Ok(self.length)
            }
            ProfileFieldKind::Bitset => {
                let word_bits = match self.length {
                    1 => 8u8,
                    2 => 16u8,
                    4 => 32u8,
                    _ => return Err(err("has invalid bitset length")),
                };
                if self.flags.is_empty() {
                    return Err(err("bitset must declare at least one flag"));
                }
                let mut seen_bits = BTreeSet::new();
                for flag in self.flags {
                    if flag.label.trim().is_empty()
                        || flag.bit >= word_bits
                        || !seen_bits.insert(flag.bit)
                    {
                        return Err(err("has invalid or duplicate bitset flag"));
                    }
                }
                if self
                    .min_selected
                    .is_some_and(|m| usize::from(m) > self.flags.len())
                    || self
                        .max_selected
                        .is_some_and(|m| usize::from(m) > self.flags.len())
                    || matches!(
                        (self.min_selected, self.max_selected),
                        (Some(min), Some(max)) if min > max
                    )
                {
                    return Err(err("has invalid bitset selection bounds"));
                }
                Ok(self.length)
            }
            ProfileFieldKind::List => {
                let (Some(item_kind), Some(item_len), Some(max_len)) =
                    (self.item_kind, self.item_length, self.max_len)
                else {
                    return Err(err("list requires item_kind, item_length, and max_len"));
                };
                if matches!(
                    item_kind,
                    ProfileFieldKind::List | ProfileFieldKind::ScaledInt | ProfileFieldKind::Bitset
                ) {
                    return Err(err("has unsupported or nested list item_kind"));
                }
                if !scalar_length_ok(item_kind, item_len) {
                    return Err(err("has invalid list item_length"));
                }
                let min_len = self.min_len.unwrap_or(0);
                if max_len == 0 || min_len > max_len {
                    return Err(err("has invalid list length bounds"));
                }
                let byte_len = self
                    .effective_length()
                    .ok_or_else(|| err("has invalid or overflowing list byte length"))?;
                if min_len < max_len && self.empty_value.is_none() {
                    return Err(err("variable-length fixed list requires empty_value"));
                }
                if let Some(raw_empty) = self.empty_value {
                    typed_scalar_value(item_kind, raw_empty)
                        .ok_or_else(|| err("has out-of-range list empty_value"))?;
                }
                Ok(byte_len)
            }
            scalar => {
                if !scalar_length_ok(scalar, self.length) {
                    return Err(err("has invalid length"));
                }
                Ok(self.length)
            }
        }
    }

    pub(crate) fn bit_ranges(&self, offset: usize) -> Vec<(usize, usize)> {
        if self.kind == ProfileFieldKind::Bitset {
            let base = offset.saturating_mul(8);
            return self
                .flags
                .iter()
                .map(|flag| {
                    let start = base.saturating_add(usize::from(flag.bit));
                    (start, start.saturating_add(1))
                })
                .collect();
        }
        let len = self.effective_length().unwrap_or(self.length);
        vec![bit_range_for(offset, len, self.bits)]
    }

    pub(crate) fn field_type(&self) -> FieldType {
        match self.kind {
            ProfileFieldKind::U8 => FieldType::U8,
            ProfileFieldKind::U16 => FieldType::U16,
            ProfileFieldKind::U32 => FieldType::U32,
            ProfileFieldKind::I8 => FieldType::I8,
            ProfileFieldKind::I16 => FieldType::I16,
            ProfileFieldKind::I32 => FieldType::I32,
            ProfileFieldKind::Bool => FieldType::Bool,
            ProfileFieldKind::Gen3Text => FieldType::Text {
                max_len: self.length.saturating_sub(1),
            },
            ProfileFieldKind::GbaPtr => FieldType::Pointer,
            ProfileFieldKind::ScaledInt => FieldType::ScaledInt(self.scaled_spec()),
            ProfileFieldKind::Bitset => FieldType::Bitset {
                bits: self
                    .flags
                    .iter()
                    .map(|f| BitFlagSpec {
                        bit: f.bit,
                        label: f.label.clone(),
                        description: f.description.clone(),
                    })
                    .collect(),
                min_selected: self.min_selected,
                max_selected: self.max_selected,
            },
            ProfileFieldKind::List => {
                let item_kind = self.item_kind.unwrap_or(ProfileFieldKind::U16);
                let item_length = self.item_length.unwrap_or(2);
                let empty_value = self
                    .empty_value
                    .and_then(|v| typed_scalar_value(item_kind, v))
                    .map(Box::new);
                FieldType::List(ListFieldSpec {
                    item_type: Box::new(scalar_field_type(item_kind, item_length)),
                    item_constraints: FieldConstraints {
                        min: self.item_min,
                        max: self.item_max,
                        readonly: self.readonly,
                    },
                    min_len: self.min_len.unwrap_or(0),
                    max_len: self.max_len.unwrap_or(0),
                    empty_value,
                    gapless: self.gapless,
                    unique: self.unique,
                })
            }
        }
    }

    pub(crate) fn field_min(&self) -> Option<i64> {
        is_integer_kind(self.kind).then_some(self.min).flatten()
    }

    pub(crate) fn field_max(&self) -> Option<i64> {
        if !is_integer_kind(self.kind) {
            return None;
        }
        field_max_for(self.bits, self.max)
    }

    pub(crate) fn read(
        &self,
        buf: &[u8],
        rel_offset: usize,
        rom_len: usize,
        base_offset: usize,
    ) -> Result<FieldValue, AdapterError> {
        let len = self.effective_length().unwrap_or(self.length);
        let slice = rel_offset
            .checked_add(len)
            .and_then(|end| buf.get(rel_offset..end))
            .ok_or(AdapterError::OutOfBounds {
                offset: base_offset.saturating_add(rel_offset),
                len,
                rom_len,
            })?;

        if let Some((first, width)) = self.bits {
            let word = read_le_word(slice, self.name)?;
            let raw = (word >> first) & low_mask_u32(width);
            return Ok(match self.kind {
                ProfileFieldKind::Bool => FieldValue::Bool(raw != 0),
                ProfileFieldKind::U8 => FieldValue::U8(raw as u8),
                ProfileFieldKind::U16 => FieldValue::U16(raw as u16),
                ProfileFieldKind::U32 => FieldValue::U32(raw),
                _ => {
                    return Err(AdapterError::CodecError(format!(
                        "unsupported bitfield kind for '{}'",
                        self.name
                    )))
                }
            });
        }

        match self.kind {
            ProfileFieldKind::ScaledInt => {
                let raw = read_le_word(slice, self.name)?;
                let spec = self.scaled_spec();
                Ok(FieldValue::ScaledInt(ScaledIntValue {
                    display: spec.raw_to_display(raw),
                    raw: Some(raw),
                }))
            }
            ProfileFieldKind::Bitset => {
                let word = read_le_word(slice, self.name)?;
                Ok(FieldValue::Bitset(word & self.declared_bit_mask()))
            }
            ProfileFieldKind::List => {
                let item_kind = self.item_kind.ok_or_else(|| {
                    AdapterError::CodecError(format!("missing item_kind for '{}'", self.name))
                })?;
                let item_len = self.item_length.ok_or_else(|| {
                    AdapterError::CodecError(format!("missing item_length for '{}'", self.name))
                })?;
                let max_len = self.max_len.unwrap_or(0);
                let mut items = Vec::with_capacity(max_len);
                for idx in 0..max_len {
                    let start = idx.saturating_mul(item_len);
                    let end = start.saturating_add(item_len);
                    let item_slice = slice.get(start..end).ok_or(AdapterError::OutOfBounds {
                        offset: base_offset.saturating_add(rel_offset).saturating_add(start),
                        len: item_len,
                        rom_len,
                    })?;
                    items.push(read_scalar_slice(item_slice, self.name, item_kind)?);
                }
                if let Some(empty) = self.empty_field_value() {
                    // Strip trailing empty slots while preserving interior gaps.
                    while items.last() == Some(&empty) {
                        items.pop();
                    }
                }
                Ok(FieldValue::List(items))
            }
            scalar => read_scalar_slice(slice, self.name, scalar),
        }
    }

    pub(crate) fn stage_packed<'a>(
        &self,
        field_name: &'a str,
        abs_offset: usize,
        val: &FieldValue,
        rom: &[u8],
        packed: &mut BTreeMap<usize, (&'a str, u8)>,
    ) -> Result<(), AdapterError> {
        require_writable(field_name, self.readonly)?;
        let len = self.length;
        let end = abs_offset
            .checked_add(len)
            .ok_or(AdapterError::OutOfBounds {
                offset: abs_offset,
                len,
                rom_len: rom.len(),
            })?;
        if end > rom.len() {
            return Err(AdapterError::OutOfBounds {
                offset: abs_offset,
                len,
                rom_len: rom.len(),
            });
        }
        let mut cur_bytes = [0u8; 4];
        for (i, slot) in cur_bytes.iter_mut().take(len).enumerate() {
            let byte_off = abs_offset + i;
            *slot = match packed.get(&byte_off) {
                Some((_, b)) => *b,
                None => *rom.get(byte_off).ok_or(AdapterError::OutOfBounds {
                    offset: byte_off,
                    len: 1,
                    rom_len: rom.len(),
                })?,
            };
        }
        let current_word = u32::from_le_bytes(cur_bytes);
        let new_word = if self.kind == ProfileFieldKind::Bitset {
            let FieldValue::Bitset(mask) = *val else {
                return Err(AdapterError::TypeMismatch {
                    field: field_name.to_owned(),
                    expected: "bitset",
                });
            };
            let declared = self.declared_bit_mask();
            if mask & !declared != 0 {
                return Err(AdapterError::ConstraintViolation {
                    field: field_name.to_owned(),
                    message: "contains unknown flags".into(),
                });
            }
            let count = mask.count_ones();
            if let Some(min) = self.min_selected.filter(|&min| count < u32::from(min)) {
                return Err(AdapterError::ConstraintViolation {
                    field: field_name.to_owned(),
                    message: format!("select at least {min}"),
                });
            }
            if let Some(max) = self.max_selected.filter(|&max| count > u32::from(max)) {
                return Err(AdapterError::ConstraintViolation {
                    field: field_name.to_owned(),
                    message: format!("select at most {max}"),
                });
            }
            (current_word & !declared) | (mask & declared)
        } else {
            let Some((first, width)) = self.bits else {
                return Err(AdapterError::CodecError(format!(
                    "expected bitfield on '{field_name}'"
                )));
            };
            let bits_val: u32 = match (self.kind, val) {
                (ProfileFieldKind::Bool, FieldValue::Bool(b)) => u32::from(*b),
                (ProfileFieldKind::U8, FieldValue::U8(v)) => {
                    check_int_bounds(field_name, i64::from(*v), self.min, self.field_max())?;
                    u32::from(*v)
                }
                (ProfileFieldKind::U16, FieldValue::U16(v)) => {
                    check_int_bounds(field_name, i64::from(*v), self.min, self.field_max())?;
                    u32::from(*v)
                }
                (ProfileFieldKind::U32, FieldValue::U32(v)) => {
                    check_int_bounds(field_name, i64::from(*v), self.min, self.field_max())?;
                    *v
                }
                (kind, _) => {
                    return Err(AdapterError::TypeMismatch {
                        field: field_name.to_owned(),
                        expected: kind_expected_name(kind),
                    })
                }
            };
            let mask = low_mask_u32(width) << first;
            (current_word & !mask) | ((bits_val & low_mask_u32(width)) << first)
        };
        let new_bytes = new_word.to_le_bytes();
        for (i, (&new_byte, &cur_byte)) in new_bytes.iter().zip(&cur_bytes).take(len).enumerate() {
            let byte_off = abs_offset + i;
            if new_byte != cur_byte {
                packed.insert(byte_off, (field_name, new_byte));
            } else {
                packed.entry(byte_off).or_insert((field_name, new_byte));
            }
        }
        Ok(())
    }

    /// Returns `Ok(None)` when a `ScaledInt` edit is a display-only no-op.
    pub(crate) fn stage_direct(
        &self,
        field_name: &str,
        abs_offset: usize,
        val: &FieldValue,
        rom: &[u8],
    ) -> Result<Option<Vec<u8>>, AdapterError> {
        require_writable(field_name, self.readonly)?;
        match self.kind {
            ProfileFieldKind::ScaledInt => {
                let FieldValue::ScaledInt(req) = *val else {
                    return Err(AdapterError::TypeMismatch {
                        field: field_name.to_owned(),
                        expected: "scaled_int",
                    });
                };
                let slice = abs_offset
                    .checked_add(self.length)
                    .and_then(|end| rom.get(abs_offset..end))
                    .ok_or(AdapterError::OutOfBounds {
                        offset: abs_offset,
                        len: self.length,
                        rom_len: rom.len(),
                    })?;
                let current_raw = read_le_word(slice, field_name)?;
                let spec = self.scaled_spec();
                let current = ScaledIntValue {
                    display: spec.raw_to_display(current_raw),
                    raw: Some(current_raw),
                };
                if req.display.is_none() && req.raw.is_none() {
                    return Err(AdapterError::ConstraintViolation {
                        field: field_name.to_owned(),
                        message: format!(
                            "send {field_name} as {{\"kind\":\"scaled_int\",\"value\":{{\"display\":{}}}}}",
                            15.min(spec.display_max)
                        ),
                    });
                }
                if spec.values_equivalent(current, req) {
                    return Ok(None);
                }
                let new_raw = match (req.display, req.raw) {
                    (Some(d), None) => {
                        if d > spec.display_max {
                            return Err(AdapterError::ConstraintViolation {
                                field: field_name.to_owned(),
                                message: format!("must be 0 to {}", spec.display_max),
                            });
                        }
                        spec.display_to_raw(d).ok_or_else(|| {
                            AdapterError::CodecError(format!(
                                "scaled_int overflow for '{field_name}'"
                            ))
                        })?
                    }
                    (None, Some(r)) => {
                        if r > spec.raw_max {
                            return Err(AdapterError::ConstraintViolation {
                                field: field_name.to_owned(),
                                message: format!("raw must be 0 to {}", spec.raw_max),
                            });
                        }
                        r
                    }
                    (Some(d), Some(r)) => {
                        if d > spec.display_max {
                            return Err(AdapterError::ConstraintViolation {
                                field: field_name.to_owned(),
                                message: format!("must be 0 to {}", spec.display_max),
                            });
                        }
                        if r > spec.raw_max || spec.raw_to_display(r) != Some(d) {
                            return Err(AdapterError::ConstraintViolation {
                                field: field_name.to_owned(),
                                message: format!(
                                    "send {field_name} as {{\"kind\":\"scaled_int\",\"value\":{{\"display\":{d}}}}}"
                                ),
                            });
                        }
                        r
                    }
                    (None, None) => unreachable!(),
                };
                if new_raw == current_raw {
                    return Ok(None);
                }
                Ok(Some(write_le_word(new_raw, self.length)?))
            }
            ProfileFieldKind::List => {
                let FieldValue::List(items) = val else {
                    return Err(AdapterError::TypeMismatch {
                        field: field_name.to_owned(),
                        expected: "list",
                    });
                };
                if items.iter().any(|item| matches!(item, FieldValue::List(_))) {
                    return Err(AdapterError::ConstraintViolation {
                        field: field_name.to_owned(),
                        message: "nested lists are not supported".into(),
                    });
                }
                let min_len = self.min_len.unwrap_or(0);
                let max_len = self.max_len.unwrap_or(0);
                let empty = self.empty_field_value();
                let non_empty = match empty.as_ref() {
                    Some(empty_val) => items.iter().filter(|item| *item != empty_val).count(),
                    None => items.len(),
                };
                if non_empty < min_len {
                    return Err(AdapterError::ConstraintViolation {
                        field: field_name.to_owned(),
                        message: format!("must have at least {min_len}"),
                    });
                }
                if items.len() > max_len {
                    return Err(AdapterError::ConstraintViolation {
                        field: field_name.to_owned(),
                        message: format!("can have at most {max_len}"),
                    });
                }
                let item_kind = self.item_kind.ok_or_else(|| {
                    AdapterError::CodecError(format!("missing item_kind for '{field_name}'"))
                })?;
                let item_len = self.item_length.ok_or_else(|| {
                    AdapterError::CodecError(format!("missing item_length for '{field_name}'"))
                })?;
                if self.gapless {
                    if let Some(ref empty_val) = empty {
                        let mut seen_empty = false;
                        for item in items {
                            if item == empty_val {
                                seen_empty = true;
                            } else if seen_empty {
                                return Err(AdapterError::ConstraintViolation {
                                    field: field_name.to_owned(),
                                    message: "can't leave an empty slot before another entry"
                                        .into(),
                                });
                            }
                        }
                    }
                }
                if self.unique {
                    for (idx, a) in items.iter().enumerate() {
                        if empty.as_ref() == Some(a) {
                            continue;
                        }
                        if items.get(idx + 1..).is_some_and(|rest| rest.contains(a)) {
                            return Err(AdapterError::ConstraintViolation {
                                field: field_name.to_owned(),
                                message: "can't repeat entries".into(),
                            });
                        }
                    }
                }
                let mut bytes = Vec::with_capacity(max_len.saturating_mul(item_len));
                for item in items {
                    let allow_empty = !self.gapless && empty.as_ref() == Some(item);
                    let (lo, hi) = if allow_empty {
                        (None, None)
                    } else {
                        (self.item_min, self.item_max)
                    };
                    let encoded =
                        encode_scalar_bytes(field_name, item_kind, item_len, lo, hi, item)?;
                    bytes.extend_from_slice(&encoded);
                }
                if items.len() < max_len {
                    let pad_val = empty.as_ref().ok_or_else(|| {
                        AdapterError::CodecError(format!("missing empty_value for '{field_name}'"))
                    })?;
                    let pad_bytes =
                        encode_scalar_bytes(field_name, item_kind, item_len, None, None, pad_val)?;
                    for _ in items.len()..max_len {
                        bytes.extend_from_slice(&pad_bytes);
                    }
                }
                Ok(Some(bytes))
            }
            scalar => encode_scalar_bytes(field_name, scalar, self.length, self.min, self.max, val)
                .map(Some),
        }
    }

    fn scaled_spec(&self) -> ScaledIntSpec {
        ScaledIntSpec {
            storage: int_storage_for(self.length).unwrap_or(IntStorage::U8),
            raw_max: self.raw_max.unwrap_or(0),
            display_max: self.display_max.unwrap_or(0),
        }
    }

    pub(crate) fn declared_bit_mask(&self) -> u32 {
        self.flags
            .iter()
            .filter(|f| f.bit < 32)
            .fold(0u32, |acc, f| acc | (1u32 << f.bit))
    }

    pub(crate) fn empty_field_value(&self) -> Option<FieldValue> {
        typed_scalar_value(self.item_kind?, self.empty_value?)
    }
}

/// Validates that no two writable fields overlap in bits, and no writable plain field
/// overlaps the word container of a writable bitfield/bitset.
pub(crate) fn validate_writable_overlaps(
    context: &str,
    bit_ranges: &mut [(usize, usize)],
    plain_spans: &[(usize, usize)],
    packed_spans: &[(usize, usize)],
) -> Result<(), ProfileLoadError> {
    bit_ranges.sort_unstable();
    for pair in bit_ranges.windows(2) {
        if let [a, b] = pair {
            if a.1 > b.0 {
                return Err(ProfileLoadError(format!(
                    "{context} has overlapping fields"
                )));
            }
        }
    }
    for &(ps, pe) in plain_spans {
        for &(ks, ke) in packed_spans {
            if ps < ke && ks < pe {
                return Err(ProfileLoadError(format!(
                    "{context} has plain field overlapping packed word"
                )));
            }
        }
    }
    Ok(())
}

pub(crate) fn low_mask_u32(width: u8) -> u32 {
    if width >= 32 {
        u32::MAX
    } else {
        (1u32 << width) - 1
    }
}

/// First and one-past-last bit of a field within its record or member entry.
pub(crate) fn bit_range_for(
    offset: usize,
    length: usize,
    bits: Option<(u8, u8)>,
) -> (usize, usize) {
    let start = offset.saturating_mul(8);
    let (first, width) = match bits {
        Some((first, width)) => (usize::from(first), usize::from(width)),
        None => (0, length.saturating_mul(8)),
    };
    let first = start.saturating_add(first);
    (first, first.saturating_add(width))
}

/// The declared `max`, or for a bitfield the most its bits hold if that is less.
pub(crate) fn field_max_for(bits: Option<(u8, u8)>, max: Option<i64>) -> Option<i64> {
    match bits {
        Some((_, width)) => {
            let limit = i64::from(low_mask_u32(width));
            Some(max.map_or(limit, |max| max.min(limit)))
        }
        None => max,
    }
}

fn is_integer_kind(kind: ProfileFieldKind) -> bool {
    matches!(
        kind,
        ProfileFieldKind::U8
            | ProfileFieldKind::U16
            | ProfileFieldKind::U32
            | ProfileFieldKind::I8
            | ProfileFieldKind::I16
            | ProfileFieldKind::I32
    )
}

fn int_storage_for(length: usize) -> Option<IntStorage> {
    match length {
        1 => Some(IntStorage::U8),
        2 => Some(IntStorage::U16),
        4 => Some(IntStorage::U32),
        _ => None,
    }
}

fn scalar_length_ok(kind: ProfileFieldKind, length: usize) -> bool {
    match kind {
        ProfileFieldKind::U8 | ProfileFieldKind::I8 | ProfileFieldKind::Bool => length == 1,
        ProfileFieldKind::U16 | ProfileFieldKind::I16 => length == 2,
        ProfileFieldKind::U32 | ProfileFieldKind::I32 | ProfileFieldKind::GbaPtr => length == 4,
        ProfileFieldKind::Gen3Text => length >= 2,
        ProfileFieldKind::ScaledInt | ProfileFieldKind::Bitset | ProfileFieldKind::List => false,
    }
}

fn scalar_field_type(kind: ProfileFieldKind, length: usize) -> FieldType {
    match kind {
        ProfileFieldKind::U8 => FieldType::U8,
        ProfileFieldKind::U16 => FieldType::U16,
        ProfileFieldKind::U32 => FieldType::U32,
        ProfileFieldKind::I8 => FieldType::I8,
        ProfileFieldKind::I16 => FieldType::I16,
        ProfileFieldKind::I32 => FieldType::I32,
        ProfileFieldKind::Bool => FieldType::Bool,
        ProfileFieldKind::Gen3Text => FieldType::Text {
            max_len: length.saturating_sub(1),
        },
        ProfileFieldKind::GbaPtr => FieldType::Pointer,
        ProfileFieldKind::ScaledInt | ProfileFieldKind::Bitset | ProfileFieldKind::List => {
            FieldType::U8
        }
    }
}

fn typed_scalar_value(kind: ProfileFieldKind, value: i64) -> Option<FieldValue> {
    match kind {
        ProfileFieldKind::U8 => u8::try_from(value).ok().map(FieldValue::U8),
        ProfileFieldKind::U16 => u16::try_from(value).ok().map(FieldValue::U16),
        ProfileFieldKind::U32 => u32::try_from(value).ok().map(FieldValue::U32),
        ProfileFieldKind::I8 => i8::try_from(value).ok().map(FieldValue::I8),
        ProfileFieldKind::I16 => i16::try_from(value).ok().map(FieldValue::I16),
        ProfileFieldKind::I32 => i32::try_from(value).ok().map(FieldValue::I32),
        ProfileFieldKind::Bool => match value {
            0 => Some(FieldValue::Bool(false)),
            1 => Some(FieldValue::Bool(true)),
            _ => None,
        },
        ProfileFieldKind::GbaPtr => u32::try_from(value).ok().map(FieldValue::Pointer),
        _ => None,
    }
}

pub(crate) fn read_le_word(slice: &[u8], name: &str) -> Result<u32, AdapterError> {
    match slice {
        [b0] => Ok(u32::from(*b0)),
        [b0, b1] => Ok(u32::from(u16::from_le_bytes([*b0, *b1]))),
        [b0, b1, b2, b3] => Ok(u32::from_le_bytes([*b0, *b1, *b2, *b3])),
        _ => Err(AdapterError::CodecError(format!(
            "invalid word length for '{name}'"
        ))),
    }
}

fn write_le_word(val: u32, len: usize) -> Result<Vec<u8>, AdapterError> {
    match len {
        1 => Ok(vec![val as u8]),
        2 => Ok((val as u16).to_le_bytes().to_vec()),
        4 => Ok(val.to_le_bytes().to_vec()),
        _ => Err(AdapterError::CodecError(format!(
            "invalid word length {len}"
        ))),
    }
}

fn read_scalar_slice(
    slice: &[u8],
    name: &str,
    kind: ProfileFieldKind,
) -> Result<FieldValue, AdapterError> {
    match kind {
        ProfileFieldKind::U8 => {
            Ok(FieldValue::U8(*slice.first().ok_or_else(|| {
                AdapterError::CodecError(format!("invalid u8 field '{name}'"))
            })?))
        }
        ProfileFieldKind::U16 => {
            let arr: [u8; 2] = slice
                .try_into()
                .map_err(|_| AdapterError::CodecError(format!("invalid u16 field '{name}'")))?;
            Ok(FieldValue::U16(u16::from_le_bytes(arr)))
        }
        ProfileFieldKind::U32 => {
            let arr: [u8; 4] = slice
                .try_into()
                .map_err(|_| AdapterError::CodecError(format!("invalid u32 field '{name}'")))?;
            Ok(FieldValue::U32(u32::from_le_bytes(arr)))
        }
        ProfileFieldKind::I8 => Ok(FieldValue::I8(
            *slice
                .first()
                .ok_or_else(|| AdapterError::CodecError(format!("invalid i8 field '{name}'")))?
                as i8,
        )),
        ProfileFieldKind::I16 => {
            let arr: [u8; 2] = slice
                .try_into()
                .map_err(|_| AdapterError::CodecError(format!("invalid i16 field '{name}'")))?;
            Ok(FieldValue::I16(i16::from_le_bytes(arr)))
        }
        ProfileFieldKind::I32 => {
            let arr: [u8; 4] = slice
                .try_into()
                .map_err(|_| AdapterError::CodecError(format!("invalid i32 field '{name}'")))?;
            Ok(FieldValue::I32(i32::from_le_bytes(arr)))
        }
        ProfileFieldKind::Bool => Ok(FieldValue::Bool(
            *slice
                .first()
                .ok_or_else(|| AdapterError::CodecError(format!("invalid bool field '{name}'")))?
                != 0,
        )),
        ProfileFieldKind::Gen3Text => Ok(FieldValue::Text(decode_gen3_text(slice))),
        ProfileFieldKind::GbaPtr => {
            let arr: [u8; 4] = slice
                .try_into()
                .map_err(|_| AdapterError::CodecError(format!("invalid ptr field '{name}'")))?;
            Ok(FieldValue::Pointer(u32::from_le_bytes(arr)))
        }
        ProfileFieldKind::ScaledInt | ProfileFieldKind::Bitset | ProfileFieldKind::List => Err(
            AdapterError::CodecError(format!("non-scalar field '{name}'")),
        ),
    }
}

fn encode_scalar_bytes(
    name: &str,
    kind: ProfileFieldKind,
    length: usize,
    min: Option<i64>,
    max: Option<i64>,
    val: &FieldValue,
) -> Result<Vec<u8>, AdapterError> {
    match (kind, val) {
        (ProfileFieldKind::U8, FieldValue::U8(v)) => {
            check_int_bounds(name, i64::from(*v), min, max)?;
            Ok(vec![*v])
        }
        (ProfileFieldKind::U16, FieldValue::U16(v)) => {
            check_int_bounds(name, i64::from(*v), min, max)?;
            Ok(v.to_le_bytes().to_vec())
        }
        (ProfileFieldKind::U32, FieldValue::U32(v)) => {
            check_int_bounds(name, i64::from(*v), min, max)?;
            Ok(v.to_le_bytes().to_vec())
        }
        (ProfileFieldKind::I8, FieldValue::I8(v)) => {
            check_int_bounds(name, i64::from(*v), min, max)?;
            Ok(vec![v.cast_unsigned()])
        }
        (ProfileFieldKind::I16, FieldValue::I16(v)) => {
            check_int_bounds(name, i64::from(*v), min, max)?;
            Ok(v.to_le_bytes().to_vec())
        }
        (ProfileFieldKind::I32, FieldValue::I32(v)) => {
            check_int_bounds(name, i64::from(*v), min, max)?;
            Ok(v.to_le_bytes().to_vec())
        }
        (ProfileFieldKind::Bool, FieldValue::Bool(v)) => Ok(vec![u8::from(*v)]),
        (ProfileFieldKind::Gen3Text, FieldValue::Text(s)) => {
            encode_gen3_text(s, length).map_err(|e| match e {
                AdapterError::ConstraintViolation { message, .. } => {
                    AdapterError::ConstraintViolation {
                        field: name.to_owned(),
                        message,
                    }
                }
                other => other,
            })
        }
        (ProfileFieldKind::GbaPtr, FieldValue::Pointer(ptr)) => Ok(ptr.to_le_bytes().to_vec()),
        (kind, _) => Err(AdapterError::TypeMismatch {
            field: name.to_owned(),
            expected: kind_expected_name(kind),
        }),
    }
}

fn kind_expected_name(kind: ProfileFieldKind) -> &'static str {
    match kind {
        ProfileFieldKind::U8 => "u8",
        ProfileFieldKind::U16 => "u16",
        ProfileFieldKind::U32 => "u32",
        ProfileFieldKind::I8 => "i8",
        ProfileFieldKind::I16 => "i16",
        ProfileFieldKind::I32 => "i32",
        ProfileFieldKind::Bool => "bool",
        ProfileFieldKind::Gen3Text => "text",
        ProfileFieldKind::GbaPtr => "pointer",
        ProfileFieldKind::ScaledInt => "scaled_int",
        ProfileFieldKind::Bitset => "bitset",
        ProfileFieldKind::List => "list",
    }
}

fn require_writable(name: &str, readonly: bool) -> Result<(), AdapterError> {
    if readonly {
        return Err(AdapterError::ConstraintViolation {
            field: name.to_owned(),
            message: "can't be changed".into(),
        });
    }
    Ok(())
}
