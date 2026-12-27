use std::collections::{BTreeMap, BTreeSet};

use crate::adapters::gba_platform::{
    repoint_table, AllocationSession, FreeSpaceError, DEFAULT_FREE_SPACE_ALIGN,
};
use crate::adapters::gen3::derived::{compute_default_moves, declared_name_count, LearnsetsReader};
use crate::adapters::gen3::members::{
    MemberField, MemberLayout, MemberLayoutUpgrade, MembersConfig, ResolvedMembers,
    UpgradeDefaultFill, NEW_SLOT_SENTINEL,
};
use crate::adapters::gen3::names::NameListConfig;
use crate::adapters::gen3_engine::{find_field, ProfileFieldKind, TableDescriptor};
use crate::sdk::{AdapterError, BytePatch, FieldValue, StagedEdit};

/// Monotonic upgrade flags parsed from one `StagedEdit`.
pub(crate) struct ParsedUpgrade<'a> {
    pub(crate) new_flags: u8,
    pub(crate) newly_enabled: Vec<&'a MemberLayoutUpgrade>,
    pub(crate) blamed_field: Option<&'a str>,
}

impl ParsedUpgrade<'_> {
    pub(crate) fn is_upgrading(&self, orig_flags: u8) -> bool {
        self.new_flags != orig_flags
    }
}

/// Validates requested monotonic `Bool` upgrade fields against the record's current layout.
pub(crate) fn parse_upgrade_request<'a>(
    members: &'a MembersConfig,
    orig: &ResolvedMembers<'_>,
    edit: &StagedEdit,
) -> Result<ParsedUpgrade<'a>, AdapterError> {
    let mut new_flags = orig.flags;
    let mut newly_enabled = Vec::new();
    let mut blamed_field = None;
    for up in &members.upgrades {
        let Some(val) = edit.changes.get(&up.field) else {
            continue;
        };
        let FieldValue::Bool(requested) = *val else {
            return Err(AdapterError::TypeMismatch {
                field: up.field.clone(),
                expected: "bool",
            });
        };
        let bit_mask = 1u8 << up.bit;
        let current = (orig.flags & bit_mask) != 0;
        if current && !requested {
            return Err(AdapterError::ConstraintViolation {
                field: up.field.clone(),
                message: "Can't turn off a stored layout; use Undo instead".into(),
            });
        }
        if !current && requested {
            if orig.size == 0 {
                return Err(AdapterError::ConstraintViolation {
                    field: up.field.clone(),
                    message: format!("there is no {} to change", members.label.to_lowercase()),
                });
            }
            new_flags |= bit_mask;
            newly_enabled.push(up);
            blamed_field.get_or_insert(up.field.as_str());
        }
    }
    Ok(ParsedUpgrade {
        new_flags,
        newly_enabled,
        blamed_field,
    })
}

/// Validated member `order_field` mutation parsed from one `StagedEdit`.
pub(crate) struct ParsedOrder {
    pub(crate) field: String,
    pub(crate) indices: Vec<u8>,
}

impl ParsedOrder {
    pub(crate) fn is_changing(&self, orig_size: u8) -> bool {
        self.indices.len() != usize::from(orig_size)
            || self
                .indices
                .iter()
                .enumerate()
                .any(|(i, &idx)| usize::from(idx) != i)
    }

    pub(crate) fn new_size(&self) -> u8 {
        self.indices.len() as u8
    }
}

/// Validates requested `order_field` (`List<U8>` + sentinel 255) against the current member list.
pub(crate) fn parse_order_request(
    members: &MembersConfig,
    orig: &ResolvedMembers<'_>,
    edit: &StagedEdit,
) -> Result<Option<ParsedOrder>, AdapterError> {
    let field = members.order_field_name();
    let Some(val) = edit.changes.get(&field) else {
        return Ok(None);
    };
    if let Some(size_field) = members.size_field.as_deref() {
        if edit.changes.contains_key(size_field) {
            return Err(AdapterError::ConstraintViolation {
                field: field.clone(),
                message: format!("Can't change both {field} and {size_field} in the same edit"),
            });
        }
    }
    let FieldValue::List(items) = val else {
        return Err(AdapterError::TypeMismatch {
            field,
            expected: "list",
        });
    };
    let mut indices = Vec::with_capacity(items.len());
    for item in items {
        let FieldValue::U8(idx) = *item else {
            return Err(AdapterError::TypeMismatch {
                field,
                expected: "list of u8",
            });
        };
        indices.push(idx);
    }
    if orig.size == 0 && members.terminator_u16.is_none() {
        if indices.is_empty() {
            return Ok(Some(ParsedOrder { field, indices }));
        }
        return Err(AdapterError::ConstraintViolation {
            field,
            message: format!("there is no {} to change", members.label.to_lowercase()),
        });
    }
    if indices.len() == usize::from(orig.size)
        && indices
            .iter()
            .enumerate()
            .all(|(i, &idx)| usize::from(idx) == i)
    {
        return Ok(Some(ParsedOrder { field, indices }));
    }
    if indices.len() < usize::from(members.min_count) {
        return Err(AdapterError::ConstraintViolation {
            field,
            message: format!("must have at least {}", members.min_count),
        });
    }
    if indices.len() > usize::from(members.max_count) {
        return Err(AdapterError::ConstraintViolation {
            field,
            message: format!("can have at most {}", members.max_count),
        });
    }
    let mut seen = BTreeSet::new();
    for &idx in &indices {
        if idx == NEW_SLOT_SENTINEL {
            continue;
        }
        if idx >= orig.size {
            return Err(AdapterError::ConstraintViolation {
                field,
                message: format!(
                    "member index {idx} is out of range (current count is {})",
                    orig.size
                ),
            });
        }
        if !seen.insert(idx) {
            return Err(AdapterError::ConstraintViolation {
                field,
                message: format!("duplicate member index {idx}"),
            });
        }
    }
    Ok(Some(ParsedOrder { field, indices }))
}

/// Builds the full rewritten member buffer for upgrades, reorders, removals, and additions.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_member_buffer(
    rom: &[u8],
    table: &TableDescriptor,
    members: &MembersConfig,
    orig: &ResolvedMembers<'_>,
    new_layout: &MemberLayout,
    order: &[u8],
    newly_enabled: &[&MemberLayoutUpgrade],
    member_edits: &[(&str, u8, &MemberField, &FieldValue)],
    name_lists: &BTreeMap<String, NameListConfig>,
) -> Result<Vec<u8>, AdapterError> {
    let effective_size = u8::try_from(order.len()).map_err(|_| AdapterError::OutOfBounds {
        offset: orig.offset,
        len: new_layout.stride,
        rom_len: rom.len(),
    })?;
    let total_bytes = usize::from(effective_size)
        .checked_mul(new_layout.stride)
        .ok_or(AdapterError::OutOfBounds {
            offset: orig.offset,
            len: new_layout.stride,
            rom_len: rom.len(),
        })?;
    let mut new_buf = vec![0u8; total_bytes];
    let same_layout = new_layout.flags_value == orig.layout.flags_value;

    // Step 1: Copy existing slots (verbatim if same layout) or default-initialize new slots.
    for (dst_idx, &src_slot) in order.iter().enumerate() {
        let new_start =
            dst_idx
                .checked_mul(new_layout.stride)
                .ok_or(AdapterError::OutOfBounds {
                    offset: orig.offset,
                    len: new_layout.stride,
                    rom_len: rom.len(),
                })?;
        let new_end =
            new_start
                .checked_add(new_layout.stride)
                .ok_or(AdapterError::OutOfBounds {
                    offset: orig.offset,
                    len: new_layout.stride,
                    rom_len: rom.len(),
                })?;
        let new_entry = new_buf
            .get_mut(new_start..new_end)
            .ok_or(AdapterError::OutOfBounds {
                offset: orig.offset,
                len: new_layout.stride,
                rom_len: rom.len(),
            })?;
        if src_slot == NEW_SLOT_SENTINEL {
            init_default_new_member(members, new_layout, new_entry)?;
            continue;
        }
        let old_start = usize::from(src_slot)
            .checked_mul(orig.layout.stride)
            .and_then(|off| orig.offset.checked_add(off))
            .ok_or(AdapterError::OutOfBounds {
                offset: orig.offset,
                len: orig.layout.stride,
                rom_len: rom.len(),
            })?;
        let old_end =
            old_start
                .checked_add(orig.layout.stride)
                .ok_or(AdapterError::OutOfBounds {
                    offset: old_start,
                    len: orig.layout.stride,
                    rom_len: rom.len(),
                })?;
        let old_entry = rom
            .get(old_start..old_end)
            .ok_or(AdapterError::OutOfBounds {
                offset: old_start,
                len: orig.layout.stride,
                rom_len: rom.len(),
            })?;
        if same_layout {
            new_entry.copy_from_slice(old_entry);
            continue;
        }
        for (name, &new_rel) in &new_layout.fields {
            let Some(&old_rel) = orig.layout.fields.get(name) else {
                continue;
            };
            let Some(mf) = members.fields.iter().find(|f| f.name == *name) else {
                continue;
            };
            let len = mf.effective_length();
            let src = old_rel
                .checked_add(len)
                .and_then(|end| old_entry.get(old_rel..end))
                .ok_or(AdapterError::OutOfBounds {
                    offset: old_start.saturating_add(old_rel),
                    len,
                    rom_len: rom.len(),
                })?;
            let dst = new_rel
                .checked_add(len)
                .and_then(|end| new_entry.get_mut(new_rel..end))
                .ok_or(AdapterError::OutOfBounds {
                    offset: orig.offset,
                    len,
                    rom_len: rom.len(),
                })?;
            if mf.spec().uses_packed_word() {
                copy_packed_bits(mf, src, dst);
            } else {
                dst.copy_from_slice(src);
            }
        }
    }

    // Step 2: Apply explicit edits needed before computing default fills (e.g. species & level).
    apply_member_edits_subset(
        &mut new_buf,
        members,
        new_layout,
        effective_size,
        member_edits,
        |slot, mf| {
            let is_new = order.get(usize::from(slot)).copied() == Some(NEW_SLOT_SENTINEL);
            if is_new {
                mf.kind != ProfileFieldKind::List
            } else {
                orig.layout.fields.contains_key(&mf.name)
            }
        },
    )?;

    // Step 3: Fill newly enabled defaults on existing slots and valid list defaults on new slots.
    fill_member_defaults(
        rom,
        table,
        members,
        new_layout,
        order,
        newly_enabled,
        name_lists,
        &mut new_buf,
    )?;

    // Step 4: Apply remaining explicit edits on top of default fills.
    apply_member_edits_subset(
        &mut new_buf,
        members,
        new_layout,
        effective_size,
        member_edits,
        |slot, mf| {
            let is_new = order.get(usize::from(slot)).copied() == Some(NEW_SLOT_SENTINEL);
            if is_new {
                mf.kind == ProfileFieldKind::List
            } else {
                !orig.layout.fields.contains_key(&mf.name)
            }
        },
    )?;

    if let Some(terminator) = members.terminator_u16 {
        for (slot, &chunk) in new_buf.as_chunks::<2>().0.iter().enumerate() {
            if u16::from_le_bytes(chunk) == terminator {
                return Err(AdapterError::ConstraintViolation {
                    field: format!("{}_{slot}", members.prefix),
                    message: format!("entry matches end marker 0x{terminator:04X}"),
                });
            }
        }
        new_buf.extend_from_slice(&terminator.to_le_bytes());
    }

    Ok(new_buf)
}

fn default_int(min: Option<i64>, max: Option<i64>) -> i64 {
    if let Some(min) = min.filter(|&m| m > 0) {
        min
    } else {
        max.filter(|&m| m < 0).unwrap_or_default()
    }
}

fn init_default_new_member(
    members: &MembersConfig,
    layout: &MemberLayout,
    entry: &mut [u8],
) -> Result<(), AdapterError> {
    let mut packed: BTreeMap<usize, (&str, u8)> = BTreeMap::new();
    for (field_name, &rel_off) in &layout.fields {
        let Some(mf) = members.fields.iter().find(|f| f.name == *field_name) else {
            continue;
        };
        if mf.readonly {
            continue;
        }
        let default_val = match mf.kind {
            ProfileFieldKind::U8 => {
                FieldValue::U8(default_int(mf.min, mf.max).clamp(0, i64::from(u8::MAX)) as u8)
            }
            ProfileFieldKind::U16 => {
                FieldValue::U16(default_int(mf.min, mf.max).clamp(0, i64::from(u16::MAX)) as u16)
            }
            ProfileFieldKind::U32 => {
                FieldValue::U32(default_int(mf.min, mf.max).clamp(0, i64::from(u32::MAX)) as u32)
            }
            ProfileFieldKind::I8 => FieldValue::I8(
                default_int(mf.min, mf.max).clamp(i64::from(i8::MIN), i64::from(i8::MAX)) as i8,
            ),
            ProfileFieldKind::I16 => FieldValue::I16(
                default_int(mf.min, mf.max).clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16,
            ),
            ProfileFieldKind::I32 => FieldValue::I32(
                default_int(mf.min, mf.max).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            ),
            ProfileFieldKind::Bitset => {
                let take = usize::from(mf.min_selected.unwrap_or(0));
                if take == 0 {
                    continue;
                }
                let mask = mf
                    .flags
                    .iter()
                    .filter(|f| f.bit < 32)
                    .take(take)
                    .fold(0u32, |acc, f| acc | (1u32 << f.bit));
                FieldValue::Bitset(mask)
            }
            _ => continue,
        };
        let spec = mf.spec();
        if spec.uses_packed_word() {
            spec.stage_packed(&mf.name, rel_off, &default_val, entry, &mut packed)?;
        } else if let Some(bytes) = spec.stage_direct(&mf.name, rel_off, &default_val, entry)? {
            if let Some(dst) = rel_off
                .checked_add(bytes.len())
                .and_then(|end| entry.get_mut(rel_off..end))
            {
                dst.copy_from_slice(&bytes);
            }
        }
    }
    for (offset, (_, byte)) in packed {
        if let Some(slot) = entry.get_mut(offset) {
            *slot = byte;
        }
    }
    Ok(())
}

fn apply_member_edits_subset(
    buf: &mut [u8],
    members: &MembersConfig,
    layout: &MemberLayout,
    effective_size: u8,
    member_edits: &[(&str, u8, &MemberField, &FieldValue)],
    include: impl Fn(u8, &MemberField) -> bool,
) -> Result<(), AdapterError> {
    let mut packed: BTreeMap<usize, (&str, u8)> = BTreeMap::new();
    for &(field_name, slot, mf, value) in member_edits {
        if !include(slot, mf) {
            continue;
        }
        if slot >= effective_size {
            return Err(AdapterError::ConstraintViolation {
                field: field_name.to_owned(),
                message: match effective_size {
                    0 => format!("there is no {} to change", members.label.to_lowercase()),
                    size => format!("the {} has only {size}", members.label.to_lowercase()),
                },
            });
        }
        let Some(&rel_off) = layout.fields.get(&mf.name) else {
            return Err(AdapterError::ConstraintViolation {
                field: field_name.to_owned(),
                message: mf.missing_reason_text(),
            });
        };
        let entry_off =
            usize::from(slot)
                .checked_mul(layout.stride)
                .ok_or(AdapterError::OutOfBounds {
                    offset: 0,
                    len: layout.stride,
                    rom_len: buf.len(),
                })?;
        let offset = entry_off
            .checked_add(rel_off)
            .ok_or(AdapterError::OutOfBounds {
                offset: entry_off,
                len: mf.effective_length(),
                rom_len: buf.len(),
            })?;
        let spec = mf.spec();
        if spec.uses_packed_word() {
            spec.stage_packed(field_name, offset, value, buf, &mut packed)?;
            continue;
        }
        let Some(bytes) = spec.stage_direct(field_name, offset, value, buf)? else {
            continue;
        };
        let buf_len = buf.len();
        let end = offset
            .checked_add(bytes.len())
            .ok_or(AdapterError::OutOfBounds {
                offset,
                len: bytes.len(),
                rom_len: buf_len,
            })?;
        let dst = buf.get_mut(offset..end).ok_or(AdapterError::OutOfBounds {
            offset,
            len: bytes.len(),
            rom_len: buf_len,
        })?;
        dst.copy_from_slice(&bytes);
    }
    for (offset, (_, byte)) in packed {
        if let Some(slot) = buf.get_mut(offset) {
            *slot = byte;
        }
    }
    Ok(())
}

fn copy_packed_bits(mf: &MemberField, src: &[u8], dst: &mut [u8]) {
    let mask: u32 = if let Some((first, width)) = mf.bits {
        if width >= 32 {
            u32::MAX
        } else {
            ((1u32 << width) - 1) << first
        }
    } else {
        mf.flags.iter().fold(0u32, |acc, f| acc | (1u32 << f.bit))
    };
    let mut src_bytes = [0u8; 4];
    let mut dst_bytes = [0u8; 4];
    let n = src.len().min(dst.len()).min(4);
    src_bytes[..n].copy_from_slice(&src[..n]);
    dst_bytes[..n].copy_from_slice(&dst[..n]);
    let merged = (u32::from_le_bytes(dst_bytes) & !mask) | (u32::from_le_bytes(src_bytes) & mask);
    dst[..n].copy_from_slice(&merged.to_le_bytes()[..n]);
}

fn list_item_bounds(mf: &MemberField) -> Result<(i64, i64), AdapterError> {
    let (type_min, type_max): (i64, i64) = match mf.item_kind {
        Some(ProfileFieldKind::I8) => (i64::from(i8::MIN), i64::from(i8::MAX)),
        Some(ProfileFieldKind::I16) => (i64::from(i16::MIN), i64::from(i16::MAX)),
        Some(ProfileFieldKind::I32) => (i64::from(i32::MIN), i64::from(i32::MAX)),
        _ => match mf.item_length.unwrap_or(2) {
            1 => (0, i64::from(u8::MAX)),
            2 => (0, i64::from(u16::MAX)),
            4 => (0, i64::from(u32::MAX)),
            other => {
                return Err(AdapterError::CodecError(format!(
                    "unsupported list item length {other}"
                )));
            }
        },
    };
    let min_v = mf.item_min.unwrap_or(type_min).max(type_min);
    let max_v = mf.item_max.unwrap_or(type_max).min(type_max);
    if min_v > max_v {
        return Err(AdapterError::ConstraintViolation {
            field: mf.name.clone(),
            message: "no valid default value fits this list's item bounds".into(),
        });
    }
    Ok((min_v, max_v))
}

fn build_default_list_items(
    mf: &MemberField,
    learned: Option<&[u16]>,
    min_len: usize,
    max_len: usize,
) -> Result<Vec<u32>, AdapterError> {
    let target_min = min_len.min(max_len);
    let (min_v, max_v) = list_item_bounds(mf)?;
    let is_empty = |v: i64| mf.empty_value == Some(v);
    let mut items = Vec::with_capacity(target_min);
    if let Some(ms) = learned {
        for &m in ms {
            let v_i64 = i64::from(m);
            if v_i64 < min_v || v_i64 > max_v || is_empty(v_i64) {
                continue;
            }
            let v = u32::from(m);
            if mf.unique && items.contains(&v) {
                continue;
            }
            items.push(v);
            if items.len() == max_len {
                break;
            }
        }
    }
    if items.len() < target_min {
        if mf.unique {
            let mut candidate = min_v;
            while items.len() < target_min {
                while candidate <= max_v
                    && (is_empty(candidate) || items.contains(&(candidate as u32)))
                {
                    candidate += 1;
                }
                if candidate > max_v {
                    return Err(AdapterError::ConstraintViolation {
                        field: mf.name.clone(),
                        message: "not enough distinct values fit this list's item bounds".into(),
                    });
                }
                items.push(candidate as u32);
                candidate += 1;
            }
        } else {
            let mut chosen = min_v;
            if is_empty(chosen) && chosen < max_v {
                chosen += 1;
            }
            if is_empty(chosen) {
                return Err(AdapterError::ConstraintViolation {
                    field: mf.name.clone(),
                    message: "no valid default value fits this list's item bounds".into(),
                });
            }
            items.resize(target_min, chosen as u32);
        }
    }
    Ok(items)
}

#[cfg(test)]
fn fallback_list_items(mf: &MemberField, count: usize) -> Result<Vec<u32>, AdapterError> {
    build_default_list_items(mf, None, count, count)
}

fn write_list_items(
    buf: &mut [u8],
    base_off: usize,
    item_len: usize,
    max_len: usize,
    empty_val: u32,
    items: &[u32],
) -> Result<(), AdapterError> {
    let buf_len = buf.len();
    for i in 0..max_len {
        let val = items.get(i).copied().unwrap_or(empty_val);
        let item_off = base_off.saturating_add(i.saturating_mul(item_len));
        let Some(dst) = item_off
            .checked_add(item_len)
            .and_then(|end| buf.get_mut(item_off..end))
        else {
            return Err(AdapterError::OutOfBounds {
                offset: item_off,
                len: item_len,
                rom_len: buf_len,
            });
        };
        match item_len {
            4 => dst.copy_from_slice(&val.to_le_bytes()),
            2 => dst.copy_from_slice(&(val as u16).to_le_bytes()),
            1 => dst.copy_from_slice(&[(val & 0xFF) as u8]),
            _ => {
                return Err(AdapterError::CodecError(format!(
                    "unsupported list item length {item_len}"
                )));
            }
        }
    }
    Ok(())
}

fn non_list_needs_default(mf: &MemberField) -> bool {
    if mf.readonly || mf.kind == ProfileFieldKind::List {
        return false;
    }
    match mf.kind {
        ProfileFieldKind::U8
        | ProfileFieldKind::U16
        | ProfileFieldKind::U32
        | ProfileFieldKind::I8
        | ProfileFieldKind::I16
        | ProfileFieldKind::I32 => mf.min.is_some_and(|m| m > 0) || mf.max.is_some_and(|m| m < 0),
        ProfileFieldKind::Bitset => mf.min_selected.unwrap_or(0) > 0,
        _ => false,
    }
}

fn write_non_list_default(
    mf: &MemberField,
    buf: &mut [u8],
    base_off: usize,
) -> Result<(), AdapterError> {
    let val = match mf.kind {
        ProfileFieldKind::U8 => FieldValue::U8(mf.min.unwrap_or(0) as u8),
        ProfileFieldKind::U16 => FieldValue::U16(mf.min.unwrap_or(0) as u16),
        ProfileFieldKind::U32 => FieldValue::U32(mf.min.unwrap_or(0) as u32),
        ProfileFieldKind::I8 => FieldValue::I8(mf.min.or(mf.max).unwrap_or(0) as i8),
        ProfileFieldKind::I16 => FieldValue::I16(mf.min.or(mf.max).unwrap_or(0) as i16),
        ProfileFieldKind::I32 => FieldValue::I32(mf.min.or(mf.max).unwrap_or(0) as i32),
        ProfileFieldKind::Bitset => {
            let need = usize::from(mf.min_selected.unwrap_or(0));
            if mf.flags.len() < need {
                return Err(AdapterError::ConstraintViolation {
                    field: mf.name.clone(),
                    message: "not enough flags to satisfy min_selected".into(),
                });
            }
            let mask = mf
                .flags
                .iter()
                .take(need)
                .fold(0u32, |acc, f| acc | (1u32 << f.bit));
            FieldValue::Bitset(mask)
        }
        _ => return Ok(()),
    };
    let spec = mf.spec();
    if spec.uses_packed_word() {
        let mut packed = BTreeMap::new();
        spec.stage_packed(&mf.name, base_off, &val, buf, &mut packed)?;
        for (off, (_, byte)) in packed {
            if let Some(slot) = buf.get_mut(off) {
                *slot = byte;
            }
        }
        return Ok(());
    }
    let Some(bytes) = spec.stage_direct(&mf.name, base_off, &val, buf)? else {
        return Ok(());
    };
    let buf_len = buf.len();
    let end = base_off
        .checked_add(bytes.len())
        .ok_or(AdapterError::OutOfBounds {
            offset: base_off,
            len: bytes.len(),
            rom_len: buf_len,
        })?;
    let dst = buf
        .get_mut(base_off..end)
        .ok_or(AdapterError::OutOfBounds {
            offset: base_off,
            len: bytes.len(),
            rom_len: buf_len,
        })?;
    dst.copy_from_slice(&bytes);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn fill_member_defaults(
    rom: &[u8],
    table: &TableDescriptor,
    members: &MembersConfig,
    new_layout: &MemberLayout,
    order: &[u8],
    newly_enabled: &[&MemberLayoutUpgrade],
    name_lists: &BTreeMap<String, NameListConfig>,
    new_buf: &mut [u8],
) -> Result<(), AdapterError> {
    let has_new_slots = order.contains(&NEW_SLOT_SENTINEL);
    let needs_upgrade_fill = newly_enabled.iter().any(|u| {
        u.default_fill == UpgradeDefaultFill::DefaultMoves
            || u.enables.iter().any(|name| {
                members.fields.iter().any(|mf| {
                    mf.name == *name
                        && ((mf.kind == ProfileFieldKind::List
                            && (mf.min_len.unwrap_or(0) > 0
                                || mf.empty_value.is_some_and(|e| e != 0)))
                            || non_list_needs_default(mf))
                })
            })
    });
    if !has_new_slots && !needs_upgrade_fill {
        return Ok(());
    }
    let learnsets = table.derived.as_ref().and_then(|derived| {
        LearnsetsReader::open(
            rom,
            &derived.learnsets,
            declared_name_count(name_lists, &derived.move_names),
        )
    });
    let species_level_fields = table.derived.as_ref().and_then(|derived| {
        let species_mf = members
            .fields
            .iter()
            .find(|f| f.name == derived.species_field)?;
        let &species_rel = new_layout.fields.get(&derived.species_field)?;
        let level_mf = members
            .fields
            .iter()
            .find(|f| f.name == derived.level_field)?;
        let &level_rel = new_layout.fields.get(&derived.level_field)?;
        Some((species_mf, species_rel, level_mf, level_rel))
    });

    for (slot_idx, &src_slot) in order.iter().enumerate() {
        let is_new = src_slot == NEW_SLOT_SENTINEL;
        if !is_new && !needs_upgrade_fill {
            continue;
        }
        let entry_start =
            slot_idx
                .checked_mul(new_layout.stride)
                .ok_or(AdapterError::OutOfBounds {
                    offset: 0,
                    len: new_layout.stride,
                    rom_len: new_buf.len(),
                })?;
        let entry_end =
            entry_start
                .checked_add(new_layout.stride)
                .ok_or(AdapterError::OutOfBounds {
                    offset: entry_start,
                    len: new_layout.stride,
                    rom_len: new_buf.len(),
                })?;
        let default_moves = match (&learnsets, species_level_fields) {
            (Some(ls), Some((species_mf, species_rel, level_mf, level_rel))) => {
                let entry =
                    new_buf
                        .get(entry_start..entry_end)
                        .ok_or(AdapterError::OutOfBounds {
                            offset: entry_start,
                            len: new_layout.stride,
                            rom_len: new_buf.len(),
                        })?;
                let species =
                    match species_mf
                        .spec()
                        .read(entry, species_rel, new_buf.len(), entry_start)?
                    {
                        FieldValue::U16(v) => Some(v),
                        FieldValue::U8(v) => Some(u16::from(v)),
                        _ => None,
                    };
                let level =
                    match level_mf
                        .spec()
                        .read(entry, level_rel, new_buf.len(), entry_start)?
                    {
                        FieldValue::U8(v) => Some(v),
                        _ => None,
                    };
                species.zip(level).and_then(|(sp, lv)| {
                    ls.entries(sp)
                        .map(|entries| compute_default_moves(&entries, lv))
                })
            }
            _ => None,
        };

        if is_new {
            for (field_name, &rel_off) in &new_layout.fields {
                let Some(mf) = members.fields.iter().find(|f| f.name == *field_name) else {
                    continue;
                };
                if mf.kind != ProfileFieldKind::List || mf.readonly {
                    continue;
                }
                let min_len = mf.min_len.unwrap_or(0);
                let max_len = mf.max_len.unwrap_or(0);
                if max_len == 0 {
                    continue;
                }
                let item_len = mf.item_length.unwrap_or(2);
                let empty_val = mf.empty_value.unwrap_or(0) as u32;
                let base_off = entry_start.saturating_add(rel_off);
                if min_len == 0 {
                    if empty_val != 0 {
                        write_list_items(new_buf, base_off, item_len, max_len, empty_val, &[])?;
                    }
                    continue;
                }
                let is_moves_field = table
                    .derived
                    .as_ref()
                    .and_then(|d| d.custom_moves_field.as_deref())
                    == Some(field_name.as_str());
                let learned = if is_moves_field {
                    default_moves.as_deref()
                } else {
                    None
                };
                let items = build_default_list_items(mf, learned, min_len, max_len)?;
                write_list_items(new_buf, base_off, item_len, max_len, empty_val, &items)?;
            }
            continue;
        }

        for up in newly_enabled {
            for enabled_name in &up.enables {
                let Some(mf) = members.fields.iter().find(|f| f.name == *enabled_name) else {
                    continue;
                };
                let Some(&rel_off) = new_layout.fields.get(enabled_name) else {
                    continue;
                };
                if mf.kind != ProfileFieldKind::List {
                    if non_list_needs_default(mf) {
                        let base_off = entry_start.saturating_add(rel_off);
                        write_non_list_default(mf, new_buf, base_off)?;
                    }
                    continue;
                }
                let max_len = mf.max_len.unwrap_or(0);
                if max_len == 0 {
                    continue;
                }
                let item_len = mf.item_length.unwrap_or(2);
                let empty_val = mf.empty_value.unwrap_or(0) as u32;
                let base_off = entry_start.saturating_add(rel_off);
                let learned = if up.default_fill == UpgradeDefaultFill::DefaultMoves {
                    default_moves.as_deref()
                } else {
                    None
                };
                let min_len = mf.min_len.unwrap_or(0);
                let items = build_default_list_items(mf, learned, min_len, max_len)?;
                if !items.is_empty() || empty_val != 0 {
                    write_list_items(new_buf, base_off, item_len, max_len, empty_val, &items)?;
                }
            }
        }
    }
    Ok(())
}

/// Emits atomic in-place or repointed patches for a rewritten member buffer.
#[allow(clippy::too_many_arguments)]
pub(crate) fn finalize_member_buffer(
    rom: &[u8],
    rec_start: usize,
    table: &TableDescriptor,
    members: &MembersConfig,
    orig: &ResolvedMembers<'_>,
    new_flags: u8,
    new_size: u8,
    update_size: bool,
    new_buf: Vec<u8>,
    blamed_field: &str,
    ptr_is_shared: bool,
    session: Option<&mut AllocationSession<'_>>,
    check_sig: impl Fn(&str, usize, &[u8]) -> Result<(), AdapterError>,
    patches: &mut Vec<BytePatch>,
) -> Result<(), AdapterError> {
    let flags_patch = match members.flags_field.as_deref() {
        Some(flags_name) if new_flags != orig.flags => {
            let flags_f = find_field(table, flags_name)?;
            let flags_offset =
                rec_start
                    .checked_add(flags_f.offset)
                    .ok_or(AdapterError::OutOfBounds {
                        offset: rec_start,
                        len: 1,
                        rom_len: rom.len(),
                    })?;
            check_sig(blamed_field, flags_offset, &[new_flags])?;
            Some(BytePatch {
                offset: flags_offset,
                bytes: vec![new_flags],
            })
        }
        _ => None,
    };

    let size_patch = match members.size_field.as_deref() {
        Some(size_name) if update_size && new_size != orig.size => {
            let size_f = find_field(table, size_name)?;
            let size_offset =
                rec_start
                    .checked_add(size_f.offset)
                    .ok_or(AdapterError::OutOfBounds {
                        offset: rec_start,
                        len: 1,
                        rom_len: rom.len(),
                    })?;
            check_sig(blamed_field, size_offset, &[new_size])?;
            Some(BytePatch {
                offset: size_offset,
                bytes: vec![new_size],
            })
        }
        _ => None,
    };

    let orig_bytes = orig.total_bytes(members).unwrap_or(0);
    let needs_repoint = ptr_is_shared || new_buf.len() > orig_bytes;
    if !needs_repoint {
        if !new_buf.is_empty() {
            check_sig(blamed_field, orig.offset, &new_buf)?;
            patches.push(BytePatch {
                offset: orig.offset,
                bytes: new_buf,
            });
        }
        if let Some(patch) = flags_patch {
            patches.push(patch);
        }
        if let Some(patch) = size_patch {
            patches.push(patch);
        }
        return Ok(());
    }

    let Some(alloc_session) = session else {
        return Err(AdapterError::ConstraintViolation {
            field: blamed_field.to_owned(),
            message: "Making room in free space needs the original game file to check empty space"
                .into(),
        });
    };
    let ptr_f = find_field(table, &members.ptr_field)?;
    let ptr_site = rec_start
        .checked_add(ptr_f.offset)
        .ok_or(AdapterError::OutOfBounds {
            offset: rec_start,
            len: 4,
            rom_len: rom.len(),
        })?;
    let plan = repoint_table(
        alloc_session,
        &[ptr_site],
        orig.offset,
        &new_buf,
        DEFAULT_FREE_SPACE_ALIGN,
    )
    .map_err(|err| map_free_space_error(blamed_field, err))?;
    for patch in &plan.patches {
        check_sig(blamed_field, patch.offset, &patch.bytes)?;
    }
    patches.extend(plan.into_patches());
    if let Some(patch) = flags_patch {
        patches.push(patch);
    }
    if let Some(patch) = size_patch {
        patches.push(patch);
    }
    Ok(())
}

fn map_free_space_error(field: &str, err: FreeSpaceError) -> AdapterError {
    let message = match err {
        FreeSpaceError::Unconfigured => {
            "This profile has no declared free space to make room in".into()
        }
        FreeSpaceError::Exhausted { .. } => {
            "Not enough free space left in the game file to make room".into()
        }
        other => other.to_string(),
    };
    AdapterError::ConstraintViolation {
        field: field.to_owned(),
        message,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;

    use crate::adapters::gba_platform::{
        FreeSpaceRange, GbaPlatformAdapter, DEFAULT_FREE_SPACE_GUARD_BYTES,
    };
    use crate::adapters::gen3::derived::tests::derived_practice_fixture;
    use crate::adapters::gen3::members::{MemberLayoutUpgrade, UpgradeDefaultFill};
    use crate::adapters::gen3_engine::{encode_gen3_text, Gen3Adapter, GBA_ROM_BASE_ADDR};
    use crate::homebrew_fixture::compute_header_checksum;
    use crate::sdk::{
        AdapterError, BaseProvenance, BytePatch, EnableStorageAction, EntityId, FieldAvailability,
        FieldValue, GameAdapter, PlatformAdapter, ScaledIntValue, StagedEdit,
    };

    pub(crate) const FREE_START: usize = 0x1000;
    pub(crate) const FREE_END: usize = 0x1400;

    pub(crate) fn apply_patches(rom: &[u8], patches: &[BytePatch]) -> Vec<u8> {
        let mut out = rom.to_vec();
        for patch in patches {
            out[patch.offset..patch.offset + patch.bytes.len()].copy_from_slice(&patch.bytes);
        }
        out
    }

    fn base_prov<'a>(rom: &'a [u8], sha: &'a str) -> BaseProvenance<'a> {
        BaseProvenance { sha256: sha, rom }
    }

    fn default_upgrades() -> Vec<MemberLayoutUpgrade> {
        vec![
            MemberLayoutUpgrade {
                field: "party_has_moves".into(),
                label: "Custom moves".into(),
                action_label: "Store custom moves".into(),
                bit: 0,
                enables: vec!["moves".into()],
                default_fill: UpgradeDefaultFill::DefaultMoves,
            },
            MemberLayoutUpgrade {
                field: "party_has_items".into(),
                label: "Held items".into(),
                action_label: "Store held items".into(),
                bit: 1,
                enables: vec!["held_item".into()],
                default_fill: UpgradeDefaultFill::Zero,
            },
        ]
    }

    /// Clean-room 6-trainer ROM with learnsets and optional `[[free_space]]` at `0x1000..0x1400`.
    /// T0: sentinel, T1: flags=0 (2 slots, 0x0800), T2: flags=3 (1 slot, 0x0900),
    /// T3: flags=1 (2 slots, 0x0940), T4: flags=0 (2 slots, 0x0980), T5: flags=2 (2 slots, 0x09A0).
    pub(crate) fn upgrade_fixture(
        free_space: Vec<FreeSpaceRange>,
    ) -> (Vec<u8>, String, Gen3Adapter) {
        let (mut rom, base_adapter) = derived_practice_fixture();
        let mut profile = base_adapter.profile().clone();
        rom.resize(FREE_END, 0xFF);

        // Trainer 1 (flags=0, 0x0800): put out-of-scale raw IV=300 on slot 0 and non-zero old padding at +6..+8.
        rom[0x0800..0x0802].copy_from_slice(&300u16.to_le_bytes());
        rom[0x0806..0x0808].copy_from_slice(&0xABCDu16.to_le_bytes());
        rom[0x0808..0x080A].copy_from_slice(&100u16.to_le_bytes());
        rom[0x080E..0x0810].copy_from_slice(&0xBEEFu16.to_le_bytes());

        // Trainer 3 ("KORA", flags=1, stride=16, 2 slots at 0x0940).
        let t3 = 0x0400 + 3 * 40;
        rom[t3] = 1;
        rom[t3 + 1] = 1;
        rom[t3 + 4..t3 + 16].copy_from_slice(&encode_gen3_text("KORA", 12).expect("KORA"));
        rom[t3 + 32] = 2;
        rom[t3 + 36..t3 + 40].copy_from_slice(&(GBA_ROM_BASE_ADDR + 0x0940).to_le_bytes());
        // Slot 0: raw IV=300, lvl=14, species=1, moves=[1, 2, 3, 0] at +6..+14.
        rom[0x0940..0x0942].copy_from_slice(&300u16.to_le_bytes());
        rom[0x0942] = 14;
        rom[0x0944..0x0946].copy_from_slice(&1u16.to_le_bytes());
        rom[0x0946..0x0948].copy_from_slice(&1u16.to_le_bytes());
        rom[0x0948..0x094A].copy_from_slice(&2u16.to_le_bytes());
        rom[0x094A..0x094C].copy_from_slice(&3u16.to_le_bytes());
        rom[0x094C..0x094E].copy_from_slice(&0u16.to_le_bytes());
        // Slot 1: raw IV=120, lvl=16, species=2, moves=[4, 5, 0, 0] at +6..+14.
        rom[0x0950..0x0952].copy_from_slice(&120u16.to_le_bytes());
        rom[0x0952] = 16;
        rom[0x0954..0x0956].copy_from_slice(&2u16.to_le_bytes());
        rom[0x0956..0x0958].copy_from_slice(&4u16.to_le_bytes());
        rom[0x0958..0x095A].copy_from_slice(&5u16.to_le_bytes());

        // Trainer 4 ("NIRA", flags=0, stride=8, 2 slots at 0x0980).
        let t4 = 0x0400 + 4 * 40;
        rom[t4] = 0;
        rom[t4 + 1] = 1;
        rom[t4 + 4..t4 + 16].copy_from_slice(&encode_gen3_text("NIRA", 12).expect("NIRA"));
        rom[t4 + 32] = 2;
        rom[t4 + 36..t4 + 40].copy_from_slice(&(GBA_ROM_BASE_ADDR + 0x0980).to_le_bytes());
        rom[0x0980 + 2] = 15;
        rom[0x0980 + 4..0x0980 + 6].copy_from_slice(&1u16.to_le_bytes());
        rom[0x0988 + 2] = 17;
        rom[0x0988 + 4..0x0988 + 6].copy_from_slice(&2u16.to_le_bytes());

        // Trainer 5 ("ORIN", flags=2, stride=8, 2 slots at 0x09A0 with held items 13 and 19).
        let t5 = 0x0400 + 5 * 40;
        rom[t5] = 2;
        rom[t5 + 1] = 1;
        rom[t5 + 4..t5 + 16].copy_from_slice(&encode_gen3_text("ORIN", 12).expect("ORIN"));
        rom[t5 + 32] = 2;
        rom[t5 + 36..t5 + 40].copy_from_slice(&(GBA_ROM_BASE_ADDR + 0x09A0).to_le_bytes());
        rom[0x09A0..0x09A2].copy_from_slice(&280u16.to_le_bytes());
        rom[0x09A2] = 15;
        rom[0x09A4..0x09A6].copy_from_slice(&1u16.to_le_bytes());
        rom[0x09A6..0x09A8].copy_from_slice(&13u16.to_le_bytes());
        rom[0x09A8..0x09AA].copy_from_slice(&90u16.to_le_bytes());
        rom[0x09AA] = 17;
        rom[0x09AC..0x09AE].copy_from_slice(&2u16.to_le_bytes());
        rom[0x09AE..0x09B0].copy_from_slice(&19u16.to_le_bytes());

        rom[0xBD] = compute_header_checksum(&rom);
        let header = GbaPlatformAdapter::new().probe_header(&rom).expect("probe");
        profile.base_sha256 = header.sha256.clone();
        profile.signatures.rom_size = rom.len();
        profile.free_space = free_space;
        let trainers = profile
            .tables
            .records
            .get_mut("trainers")
            .expect("trainers");
        trainers.count = 6;
        trainers.members.as_mut().expect("members").upgrades = default_upgrades();

        let adapter = Gen3Adapter::from_profile(profile).expect("build upgrade adapter");
        (rom, header.sha256, adapter)
    }

    pub(crate) fn default_free_space() -> Vec<FreeSpaceRange> {
        vec![FreeSpaceRange {
            start: FREE_START,
            end: FREE_END,
            fill_byte: 0xFF,
            guard_bytes: DEFAULT_FREE_SPACE_GUARD_BYTES,
        }]
    }

    #[test]
    fn in_place_items_upgrade_8_byte_uses_padding_and_zeroes_other_members() {
        // Works in place even with no [[free_space]] declared!
        let (rom, sha, adapter) = upgrade_fixture(Vec::new());
        let orig_ptr = GBA_ROM_BASE_ADDR + 0x0800;
        let t1_ptr_off = 0x0400 + 40 + 36;

        let edit = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([
                ("party_has_items".into(), FieldValue::Bool(true)),
                ("party_0_held_item".into(), FieldValue::U16(13)),
            ]),
        };
        let patches = adapter
            .stage_edit_with_base(&rom, &edit, Some(base_prov(&rom, &sha)))
            .expect("stage 0->2 in place");
        // Pointer must NOT be patched.
        assert!(
            patches
                .iter()
                .all(|p| p.offset + p.bytes.len() <= t1_ptr_off || p.offset >= t1_ptr_off + 4),
            "in-place 0->2 must not move party_ptr: {patches:?}"
        );

        let after_rom = apply_patches(&rom, &patches);
        let after = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("1"))
            .expect("read upgraded trainer 1");
        assert_eq!(after.fields.get("party_flags"), Some(&FieldValue::U8(2)));
        assert_eq!(
            after.fields.get("party_ptr"),
            Some(&FieldValue::Pointer(orig_ptr))
        );
        assert_eq!(
            after.fields.get("party_has_items"),
            Some(&FieldValue::Bool(true))
        );
        assert_eq!(
            after.fields.get("party_has_moves"),
            Some(&FieldValue::Bool(false))
        );
        // Slot 0 gets explicit item 13; untouched slot 1 gets 0 (old 0xBEEF padding zeroed).
        assert_eq!(
            after.fields.get("party_0_held_item"),
            Some(&FieldValue::U16(13))
        );
        assert_eq!(
            after.fields.get("party_1_held_item"),
            Some(&FieldValue::U16(0))
        );
        // Raw IVs (including out-of-scale 300), levels, and species preserved verbatim.
        assert_eq!(
            after.fields.get("party_0_iv"),
            Some(&FieldValue::ScaledInt(ScaledIntValue {
                display: None,
                raw: Some(300),
            }))
        );
        assert_eq!(after.fields.get("party_0_lvl"), Some(&FieldValue::U8(15)));
        assert_eq!(
            after.fields.get("party_0_species"),
            Some(&FieldValue::U16(1))
        );
        assert_eq!(
            after.fields.get("party_1_iv"),
            Some(&FieldValue::ScaledInt(ScaledIntValue {
                display: Some(12),
                raw: Some(100),
            }))
        );
        assert_eq!(after.fields.get("party_1_lvl"), Some(&FieldValue::U8(17)));
        assert_eq!(
            after.fields.get("party_1_species"),
            Some(&FieldValue::U16(2))
        );
    }

    #[test]
    fn in_place_items_upgrade_16_byte_shifts_moves_by_two_bytes_and_zeroes_items() {
        let (rom, sha, adapter) = upgrade_fixture(Vec::new());
        let orig_ptr = GBA_ROM_BASE_ADDR + 0x0940;
        let t3_ptr_off = 0x0400 + 3 * 40 + 36;

        let edit = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("3"),
            changes: BTreeMap::from([("party_has_items".into(), FieldValue::Bool(true))]),
        };
        let patches = adapter
            .stage_edit_with_base(&rom, &edit, Some(base_prov(&rom, &sha)))
            .expect("stage 1->3 in place");
        assert!(
            patches
                .iter()
                .all(|p| p.offset + p.bytes.len() <= t3_ptr_off || p.offset >= t3_ptr_off + 4),
            "in-place 1->3 must not move party_ptr: {patches:?}"
        );

        let after_rom = apply_patches(&rom, &patches);
        let after = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("3"))
            .expect("read upgraded trainer 3");
        assert_eq!(after.fields.get("party_flags"), Some(&FieldValue::U8(3)));
        assert_eq!(
            after.fields.get("party_ptr"),
            Some(&FieldValue::Pointer(orig_ptr))
        );
        // Items at +6..+8 zeroed; moves shifted from +6..+14 to +8..+16.
        assert_eq!(
            after.fields.get("party_0_held_item"),
            Some(&FieldValue::U16(0))
        );
        assert_eq!(
            after.fields.get("party_1_held_item"),
            Some(&FieldValue::U16(0))
        );
        assert_eq!(
            after.fields.get("party_0_moves"),
            Some(&FieldValue::List(vec![
                FieldValue::U16(1),
                FieldValue::U16(2),
                FieldValue::U16(3),
            ]))
        );
        assert_eq!(
            after.fields.get("party_1_moves"),
            Some(&FieldValue::List(vec![
                FieldValue::U16(4),
                FieldValue::U16(5),
            ]))
        );
        assert_eq!(
            after.fields.get("party_0_iv"),
            Some(&FieldValue::ScaledInt(ScaledIntValue {
                display: None,
                raw: Some(300),
            }))
        );
        assert_eq!(&after_rom[0x0946..0x0950], &[0, 0, 1, 0, 2, 0, 3, 0, 0, 0]);
        assert_eq!(&after_rom[0x0956..0x0960], &[0, 0, 4, 0, 5, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn repoint_moves_upgrade_allocates_in_free_space_fills_default_moves_and_preserves_raw_ivs() {
        let (rom, sha, adapter) = upgrade_fixture(default_free_space());

        // 1) Flags 0 -> 1 with simultaneous explicit edit on slot 0 moves; slot 1 gets default moves.
        let edit = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([
                ("party_has_moves".into(), FieldValue::Bool(true)),
                (
                    "party_0_moves".into(),
                    FieldValue::List(vec![FieldValue::U16(6)]),
                ),
            ]),
        };
        let patches = adapter
            .stage_edit_with_base(&rom, &edit, Some(base_prov(&rom, &sha)))
            .expect("stage 0->1 repoint");
        let after_rom = apply_patches(&rom, &patches);
        let after = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("1"))
            .expect("read repointed trainer 1");
        assert_eq!(after.fields.get("party_flags"), Some(&FieldValue::U8(1)));
        let Some(&FieldValue::Pointer(new_ptr)) = after.fields.get("party_ptr") else {
            panic!("missing party_ptr");
        };
        let new_off = (new_ptr - GBA_ROM_BASE_ADDR) as usize;
        assert_eq!(new_off % 4, 0);
        assert!(
            new_off >= FREE_START + DEFAULT_FREE_SPACE_GUARD_BYTES
                && new_off + 32 + DEFAULT_FREE_SPACE_GUARD_BYTES <= FREE_END,
            "new_off 0x{new_off:X} outside guarded free space"
        );
        // Out-of-scale raw IV=300 preserved verbatim.
        assert_eq!(
            after.fields.get("party_0_iv"),
            Some(&FieldValue::ScaledInt(ScaledIntValue {
                display: None,
                raw: Some(300),
            }))
        );
        assert_eq!(
            after.fields.get("party_0_moves"),
            Some(&FieldValue::List(vec![FieldValue::U16(6)]))
        );
        // Slot 1 (species 2 lvl 17) received derived default moves [3, 5].
        assert_eq!(
            after.fields.get("party_1_moves"),
            Some(&FieldValue::List(vec![
                FieldValue::U16(3),
                FieldValue::U16(5),
            ]))
        );

        // 2) Flags 2 -> 3 (pure upgrade, no explicit move edits): preserves held items and fills both slots' default moves.
        let edit_t5 = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("5"),
            changes: BTreeMap::from([("party_has_moves".into(), FieldValue::Bool(true))]),
        };
        let patches_t5 = adapter
            .stage_edit_with_base(&rom, &edit_t5, Some(base_prov(&rom, &sha)))
            .expect("stage 2->3 repoint");
        let after_t5_rom = apply_patches(&rom, &patches_t5);
        let after_t5 = adapter
            .read_entity(&after_t5_rom, "trainers", &EntityId::from("5"))
            .expect("read repointed trainer 5");
        assert_eq!(after_t5.fields.get("party_flags"), Some(&FieldValue::U8(3)));
        assert_eq!(
            after_t5.fields.get("party_0_held_item"),
            Some(&FieldValue::U16(13))
        );
        assert_eq!(
            after_t5.fields.get("party_1_held_item"),
            Some(&FieldValue::U16(19))
        );
        assert_eq!(
            after_t5.fields.get("party_0_iv"),
            Some(&FieldValue::ScaledInt(ScaledIntValue {
                display: None,
                raw: Some(280),
            }))
        );
        // Slot 0 (species 1 lvl 15) default moves: [2, 3, 4, 5].
        assert_eq!(
            after_t5.fields.get("party_0_moves"),
            Some(&FieldValue::List(vec![
                FieldValue::U16(2),
                FieldValue::U16(3),
                FieldValue::U16(4),
                FieldValue::U16(5),
            ]))
        );
        assert_eq!(
            after_t5.fields.get("party_1_moves"),
            Some(&FieldValue::List(vec![
                FieldValue::U16(3),
                FieldValue::U16(5),
            ]))
        );

        // locate_fields cleanly maps repointed member bytes without panicking.
        let hits = adapter
            .locate_fields(&after_rom, std::slice::from_ref(&(new_off..new_off + 32)))
            .expect("locate repointed fields");
        assert!(hits
            .iter()
            .any(|h| h.id.as_str() == "1" && h.field == "party_0_moves"));
        assert!(hits
            .iter()
            .any(|h| h.id.as_str() == "1" && h.field == "party_1_moves"));
    }

    #[test]
    fn batch_repoint_threads_one_allocation_session_without_overlap() {
        let (rom, sha, adapter) = upgrade_fixture(default_free_space());
        let edits = vec![
            StagedEdit {
                schema_id: "trainers".into(),
                id: EntityId::from("1"),
                changes: BTreeMap::from([("party_has_moves".into(), FieldValue::Bool(true))]),
            },
            StagedEdit {
                schema_id: "trainers".into(),
                id: EntityId::from("4"),
                changes: BTreeMap::from([("party_has_moves".into(), FieldValue::Bool(true))]),
            },
        ];
        let results = adapter
            .stage_each_with_base(&rom, &edits, Some(base_prov(&rom, &sha)))
            .expect("verified rom");
        assert_eq!(results.len(), 2);
        let p1 = results[0].as_ref().expect("trainer 1 staged");
        let p4 = results[1].as_ref().expect("trainer 4 staged");

        let mut all = p1.clone();
        all.extend(p4.clone());
        let after_rom = apply_patches(&rom, &all);

        let r1 = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("1"))
            .expect("read trainer 1");
        let r4 = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("4"))
            .expect("read trainer 4");
        let Some(&FieldValue::Pointer(ptr1)) = r1.fields.get("party_ptr") else {
            panic!("missing ptr1");
        };
        let Some(&FieldValue::Pointer(ptr4)) = r4.fields.get("party_ptr") else {
            panic!("missing ptr4");
        };
        let off1 = (ptr1 - GBA_ROM_BASE_ADDR) as usize;
        let off4 = (ptr4 - GBA_ROM_BASE_ADDR) as usize;
        assert_ne!(off1, off4);
        let (lo, hi) = if off1 < off4 {
            (off1, off4)
        } else {
            (off4, off1)
        };
        // Strictly disjoint with at least guard_bytes margin between the two 32-byte allocations.
        assert!(
            lo + 32 + DEFAULT_FREE_SPACE_GUARD_BYTES <= hi,
            "batch allocations collided or violated guard_bytes: 0x{lo:X} vs 0x{hi:X}"
        );
    }

    #[test]
    fn shared_pointer_upgrade_copies_only_edited_record_and_emits_warning_note() {
        let (mut rom, _sha, adapter) = upgrade_fixture(default_free_space());
        let mut profile = adapter.profile().clone();
        // Make Trainer 4 share Trainer 1's rev-0 party pointer (0x0800, flags=0, 8-byte stride).
        let t4 = 0x0400 + 4 * 40;
        let shared_ptr = GBA_ROM_BASE_ADDR + 0x0800;
        rom[t4 + 36..t4 + 40].copy_from_slice(&shared_ptr.to_le_bytes());
        rom[0xBD] = compute_header_checksum(&rom);
        let sha = GbaPlatformAdapter::new()
            .probe_header(&rom)
            .expect("probe")
            .sha256;
        profile.base_sha256 = sha.clone();
        let adapter = Gen3Adapter::from_profile(profile).expect("rebuild shared adapter");
        let base = base_prov(&rom, &sha);

        // view_entity_with_base warns in impact that upgrading a shared buffer copies only this record.
        let before_view = adapter
            .view_entity_with_base(&rom, "trainers", &EntityId::from("1"), Some(base))
            .expect("view trainer 1");
        let Some(FieldAvailability::CanBeStored {
            enable_action: Some(action),
            ..
        }) = before_view.availability.get("party_0_held_item")
        else {
            panic!(
                "expected enable_action on shared trainer 1, got {:?}",
                before_view.availability.get("party_0_held_item")
            );
        };
        assert_eq!(action.field, "party_has_items");
        assert_eq!(action.value, FieldValue::Bool(true));
        assert!(
            action.impact.to_lowercase().contains("copy")
                || action.impact.to_lowercase().contains("copies"),
            "expected shared-copy warning in impact, got: {}",
            action.impact
        );

        // Even 0 -> 2 MUST copy-on-move to free space when shared (NEVER mutate 0x0800 in place!).
        let orig_shared_bytes = rom[0x0800..0x0810].to_vec();
        let edit = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([
                ("party_has_items".into(), FieldValue::Bool(true)),
                ("party_0_held_item".into(), FieldValue::U16(13)),
            ]),
        };
        let patches = adapter
            .stage_edit_with_base(&rom, &edit, Some(base))
            .expect("stage shared 0->2 copy-on-move");
        let after_rom = apply_patches(&rom, &patches);

        // Original buffer and peer trainer 4 stay completely untouched.
        assert_eq!(&after_rom[0x0800..0x0810], orig_shared_bytes.as_slice());
        let peer = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("4"))
            .expect("read untouched peer");
        assert_eq!(peer.fields.get("party_flags"), Some(&FieldValue::U8(0)));
        assert_eq!(
            peer.fields.get("party_ptr"),
            Some(&FieldValue::Pointer(shared_ptr))
        );

        let after_rec = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("1"))
            .expect("read upgraded trainer 1");
        assert_eq!(
            after_rec.fields.get("party_flags"),
            Some(&FieldValue::U8(2))
        );
        assert_ne!(
            after_rec.fields.get("party_ptr"),
            Some(&FieldValue::Pointer(shared_ptr))
        );
        assert_eq!(
            after_rec.fields.get("party_0_held_item"),
            Some(&FieldValue::U16(13))
        );
        assert_eq!(
            after_rec.fields.get("party_1_held_item"),
            Some(&FieldValue::U16(0))
        );

        // Warning note emitted before saving via `notes`.
        let notes = adapter.notes(&after_rom, &before_view.record, &after_rec);
        assert!(
            notes.iter().any(|n| n.text.to_lowercase().contains("copy")
                || n.text.to_lowercase().contains("copies")),
            "expected shared-pointer copy-on-move warning note, got: {notes:?}"
        );
    }

    #[test]
    fn missing_or_full_free_space_keeps_can_be_stored_without_enable_action_and_refuses_downgrade()
    {
        // 1) Missing [[free_space]]: repoint field has enable_action=None, in-place field STILL has Some!
        let (rom_no_fs, sha_no_fs, adapter_no_fs) = upgrade_fixture(Vec::new());
        let view_no_fs = adapter_no_fs
            .view_entity_with_base(
                &rom_no_fs,
                "trainers",
                &EntityId::from("1"),
                Some(base_prov(&rom_no_fs, &sha_no_fs)),
            )
            .expect("view without free_space");
        assert!(matches!(
            view_no_fs.availability.get("party_0_moves"),
            Some(FieldAvailability::CanBeStored {
                enable_action: None,
                reason,
            }) if !reason.is_empty()
        ));
        assert!(matches!(
            view_no_fs.availability.get("party_0_held_item"),
            Some(FieldAvailability::CanBeStored {
                enable_action: Some(EnableStorageAction {
                    field,
                    value: FieldValue::Bool(true),
                    ..
                }),
                ..
            }) if field == "party_has_items"
        ));
        // Repointing fails closed; ordinary editing still works.
        assert!(matches!(
            adapter_no_fs.stage_edit_with_base(
                &rom_no_fs,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("1"),
                    changes: BTreeMap::from([("party_has_moves".into(), FieldValue::Bool(true))]),
                },
                Some(base_prov(&rom_no_fs, &sha_no_fs)),
            ),
            Err(AdapterError::ConstraintViolation { .. })
        ));
        assert!(adapter_no_fs
            .stage_edit_with_base(
                &rom_no_fs,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("1"),
                    changes: BTreeMap::from([("party_0_lvl".into(), FieldValue::U8(20))]),
                },
                Some(base_prov(&rom_no_fs, &sha_no_fs)),
            )
            .is_ok());

        // 2) Full [[free_space]] (tiny range that cannot hold 32 bytes + 2 * 16 guard bytes).
        let (rom_full, sha_full, adapter_full) = upgrade_fixture(vec![FreeSpaceRange {
            start: FREE_START,
            end: FREE_START + 48,
            fill_byte: 0xFF,
            guard_bytes: DEFAULT_FREE_SPACE_GUARD_BYTES,
        }]);
        let view_full = adapter_full
            .view_entity_with_base(
                &rom_full,
                "trainers",
                &EntityId::from("1"),
                Some(base_prov(&rom_full, &sha_full)),
            )
            .expect("view with full free_space");
        assert!(matches!(
            view_full.availability.get("party_0_moves"),
            Some(FieldAvailability::CanBeStored {
                enable_action: None,
                ..
            })
        ));
        assert!(matches!(
            adapter_full.stage_edit_with_base(
                &rom_full,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("1"),
                    changes: BTreeMap::from([("party_has_moves".into(), FieldValue::Bool(true))]),
                },
                Some(base_prov(&rom_full, &sha_full)),
            ),
            Err(AdapterError::ConstraintViolation { .. })
        ));

        // 3) base == None refuses repointing and omits repoint enable_action.
        let (rom, sha, adapter) = upgrade_fixture(default_free_space());
        let view_no_base = adapter
            .view_entity_with_base(&rom, "trainers", &EntityId::from("1"), None)
            .expect("view without base");
        assert!(matches!(
            view_no_base.availability.get("party_0_moves"),
            Some(FieldAvailability::CanBeStored {
                enable_action: None,
                ..
            })
        ));
        assert!(matches!(
            adapter.stage_edit_with_base(
                &rom,
                &StagedEdit {
                    schema_id: "trainers".into(),
                    id: EntityId::from("1"),
                    changes: BTreeMap::from([("party_has_moves".into(), FieldValue::Bool(true))]),
                },
                None,
            ),
            Err(AdapterError::ConstraintViolation { .. })
        ));

        // 4) Downgrades (true -> false) are strictly refused for both party_has_moves and party_has_items.
        let base = base_prov(&rom, &sha);
        for (id, field) in [("3", "party_has_moves"), ("5", "party_has_items")] {
            let err = adapter
                .stage_edit_with_base(
                    &rom,
                    &StagedEdit {
                        schema_id: "trainers".into(),
                        id: EntityId::from(id),
                        changes: BTreeMap::from([(field.into(), FieldValue::Bool(false))]),
                    },
                    Some(base),
                )
                .expect_err("downgrade must be refused");
            assert!(
                matches!(err, AdapterError::ConstraintViolation { field: ref f, ref message } if f == field && message.to_lowercase().contains("undo")),
                "expected Undo refusal for {field}, got {err:?}"
            );
        }
    }

    #[test]
    fn profile_rejects_overlapping_or_out_of_bounds_free_space() {
        let (_, _, adapter) = upgrade_fixture(Vec::new());
        let mut base_profile = adapter.profile().clone();

        // Overlaps trainer fixed table at 0x0400..0x04F0.
        base_profile.free_space = vec![FreeSpaceRange {
            start: 0x0420,
            end: 0x0500,
            fill_byte: 0xFF,
            guard_bytes: 16,
        }];
        assert!(Gen3Adapter::from_profile(base_profile.clone()).is_err());

        // Overlaps signature check at 0xAC..0xB0.
        base_profile.free_space = vec![FreeSpaceRange {
            start: 0x00A0,
            end: 0x00C0,
            fill_byte: 0xFF,
            guard_bytes: 16,
        }];
        assert!(Gen3Adapter::from_profile(base_profile.clone()).is_err());

        // Pairwise overlapping free_space ranges.
        base_profile.free_space = vec![
            FreeSpaceRange {
                start: FREE_START,
                end: FREE_START + 0x100,
                fill_byte: 0xFF,
                guard_bytes: 16,
            },
            FreeSpaceRange {
                start: FREE_START + 0x80,
                end: FREE_START + 0x180,
                fill_byte: 0xFF,
                guard_bytes: 16,
            },
        ];
        assert!(Gen3Adapter::from_profile(base_profile.clone()).is_err());

        // Exceeds ROM size.
        base_profile.free_space = vec![FreeSpaceRange {
            start: FREE_START,
            end: FREE_END + 0x100,
            fill_byte: 0xFF,
            guard_bytes: 16,
        }];
        assert!(Gen3Adapter::from_profile(base_profile).is_err());
    }

    #[test]
    fn simultaneous_upgrades_and_failed_batch_item_keep_session_clean() {
        let (rom, sha, adapter) = upgrade_fixture(default_free_space());
        let base = base_prov(&rom, &sha);

        // Edit 0 fails validation without consuming space; edit 1 upgrades moves + items and sets lvl.
        let edits = vec![
            StagedEdit {
                schema_id: "trainers".into(),
                id: EntityId::from("1"),
                changes: BTreeMap::from([
                    ("party_has_moves".into(), FieldValue::Bool(true)),
                    ("party_0_moves".into(), FieldValue::List(vec![])),
                ]),
            },
            StagedEdit {
                schema_id: "trainers".into(),
                id: EntityId::from("4"),
                changes: BTreeMap::from([
                    ("party_has_moves".into(), FieldValue::Bool(true)),
                    ("party_has_items".into(), FieldValue::Bool(true)),
                    ("party_0_lvl".into(), FieldValue::U8(5)),
                    ("party_0_held_item".into(), FieldValue::U16(13)),
                ]),
            },
        ];
        let results = adapter
            .stage_each_with_base(&rom, &edits, Some(base))
            .expect("verified");
        assert!(results[0].is_err());
        let p4 = results[1].as_ref().expect("trainer 4 staged cleanly");
        let after_rom = apply_patches(&rom, p4);
        let r4 = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("4"))
            .expect("read trainer 4");
        assert_eq!(r4.fields.get("party_flags"), Some(&FieldValue::U8(3)));
        // Allocated at the very first guarded slot because failed edit 0 did not consume space.
        let expected_first_ptr =
            GBA_ROM_BASE_ADDR + (FREE_START + DEFAULT_FREE_SPACE_GUARD_BYTES) as u32;
        assert_eq!(
            r4.fields.get("party_ptr"),
            Some(&FieldValue::Pointer(expected_first_ptr))
        );
        // Slot 0 level became 5 -> default moves are only level<=5 learnset entries: [1, 2].
        assert_eq!(
            r4.fields.get("party_0_moves"),
            Some(&FieldValue::List(vec![
                FieldValue::U16(1),
                FieldValue::U16(2),
            ]))
        );
        assert_eq!(
            r4.fields.get("party_0_held_item"),
            Some(&FieldValue::U16(13))
        );
        assert_eq!(
            r4.fields.get("party_1_held_item"),
            Some(&FieldValue::U16(0))
        );
    }

    #[test]
    fn shared_pointer_with_missing_or_full_free_space_omits_enable_action_and_refuses_in_place_mutation(
    ) {
        let cases: [(&str, Vec<FreeSpaceRange>); 2] = [
            ("missing", Vec::new()),
            (
                "full",
                vec![FreeSpaceRange {
                    start: FREE_START,
                    end: FREE_START + 32,
                    fill_byte: 0xFF,
                    guard_bytes: DEFAULT_FREE_SPACE_GUARD_BYTES,
                }],
            ),
        ];

        for (label, free_space) in cases {
            let (mut rom, _sha, adapter) = upgrade_fixture(free_space);
            let mut profile = adapter.profile().clone();
            let t4 = 0x0400 + 4 * 40;
            let shared_ptr = GBA_ROM_BASE_ADDR + 0x0800;
            rom[t4 + 36..t4 + 40].copy_from_slice(&shared_ptr.to_le_bytes());
            rom[0xBD] = compute_header_checksum(&rom);
            let sha = GbaPlatformAdapter::new()
                .probe_header(&rom)
                .expect("probe")
                .sha256;
            profile.base_sha256 = sha.clone();
            let adapter = Gen3Adapter::from_profile(profile).expect("rebuild shared adapter");
            let base = base_prov(&rom, &sha);

            let view = adapter
                .view_entity_with_base(&rom, "trainers", &EntityId::from("1"), Some(base))
                .expect("view shared trainer 1");
            for field in ["party_0_held_item", "party_0_moves"] {
                assert!(
                    matches!(
                        view.availability.get(field),
                        Some(FieldAvailability::CanBeStored {
                            enable_action: None,
                            ..
                        })
                    ),
                    "{label}: expected enable_action=None on shared {field}, got {:?}",
                    view.availability.get(field)
                );
            }

            let orig_shared_bytes = rom[0x0800..0x0810].to_vec();
            for upgrade_field in ["party_has_items", "party_has_moves"] {
                let err = adapter
                    .stage_edit_with_base(
                        &rom,
                        &StagedEdit {
                            schema_id: "trainers".into(),
                            id: EntityId::from("1"),
                            changes: BTreeMap::from([(
                                upgrade_field.into(),
                                FieldValue::Bool(true),
                            )]),
                        },
                        Some(base),
                    )
                    .expect_err("shared upgrade without free space must refuse");
                assert!(
                    matches!(err, AdapterError::ConstraintViolation { .. }),
                    "{label}: expected ConstraintViolation for {upgrade_field}, got {err:?}"
                );
            }
            assert_eq!(&rom[0x0800..0x0810], orig_shared_bytes.as_slice());
        }
    }

    #[test]
    fn member_order_reorder_copies_raw_bytes_preserving_out_of_scale_raw_iv_and_padding() {
        let (rom, sha, adapter) = upgrade_fixture(default_free_space());
        let base = base_prov(&rom, &sha);

        let schema = adapter
            .schemas()
            .iter()
            .find(|s| s.id == "trainers")
            .expect("trainers schema");
        let ms = schema.members.as_ref().expect("member schema");
        assert_eq!(ms.order_field.as_deref(), Some("party_order"));
        assert_eq!(ms.new_slot_sentinel, Some(255));
        assert!(ms.can_add && ms.can_remove && ms.can_reorder);

        let before = adapter
            .read_entity(&rom, "trainers", &EntityId::from("1"))
            .expect("read trainer 1");
        assert_eq!(
            before.fields.get("party_order"),
            Some(&FieldValue::List(vec![
                FieldValue::U8(0),
                FieldValue::U8(1)
            ]))
        );

        let orig_slot0 = rom[0x0800..0x0808].to_vec();
        let orig_slot1 = rom[0x0808..0x0810].to_vec();
        let t1_ptr_off = 0x0400 + 40 + 36;
        let t1_size_off = 0x0400 + 40 + 32;

        let edit = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([(
                "party_order".into(),
                FieldValue::List(vec![FieldValue::U8(1), FieldValue::U8(0)]),
            )]),
        };
        let patches = adapter
            .stage_edit_with_base(&rom, &edit, Some(base))
            .expect("stage reorder");
        // In-place reorder must not move pointer or change size.
        assert!(patches
            .iter()
            .all(|p| p.offset + p.bytes.len() <= t1_ptr_off || p.offset >= t1_ptr_off + 4));
        assert!(patches
            .iter()
            .all(|p| p.offset + p.bytes.len() <= t1_size_off || p.offset > t1_size_off));

        let after_rom = apply_patches(&rom, &patches);
        assert_eq!(&after_rom[0x0800..0x0808], orig_slot1.as_slice());
        assert_eq!(&after_rom[0x0808..0x0810], orig_slot0.as_slice());

        let after = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("1"))
            .expect("read reordered trainer 1");
        assert_eq!(
            after.fields.get("party_1_iv"),
            Some(&FieldValue::ScaledInt(ScaledIntValue {
                display: None,
                raw: Some(300),
            }))
        );
        assert_eq!(
            after.fields.get("party_order"),
            Some(&FieldValue::List(vec![
                FieldValue::U8(0),
                FieldValue::U8(1)
            ]))
        );
        let header = GbaPlatformAdapter::new()
            .probe_header(&after_rom)
            .expect("probe");
        assert!(matches!(
            adapter.match_rom_with_base(&header, &after_rom, Some(base)),
            crate::sdk::ProfileMatch::Matched { .. }
        ));
    }

    #[test]
    fn member_order_remove_middle_slot_updates_bytes_and_size_atomically() {
        let (mut rom, _sha, base_adapter) = upgrade_fixture(default_free_space());
        let mut profile = base_adapter.profile().clone();
        // Expand trainer 1 in rev-0 to 3 slots at 0x0800..0x0818 with distinct padding & raw IVs.
        let t1 = 0x0400 + 40;
        rom[t1 + 32] = 3;
        rom[0x0810..0x0812].copy_from_slice(&350u16.to_le_bytes());
        rom[0x0812] = 22;
        rom[0x0814..0x0816].copy_from_slice(&3u16.to_le_bytes());
        rom[0x0816..0x0818].copy_from_slice(&0xCAFEu16.to_le_bytes());
        rom[0xBD] = compute_header_checksum(&rom);
        let sha = GbaPlatformAdapter::new()
            .probe_header(&rom)
            .expect("probe")
            .sha256;
        profile.base_sha256 = sha.clone();
        let adapter = Gen3Adapter::from_profile(profile).expect("rebuild 3-slot adapter");
        let base = base_prov(&rom, &sha);

        let orig_slot0 = rom[0x0800..0x0808].to_vec();
        let orig_slot2 = rom[0x0810..0x0818].to_vec();

        let edit = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([(
                "party_order".into(),
                FieldValue::List(vec![FieldValue::U8(0), FieldValue::U8(2)]),
            )]),
        };
        let patches = adapter
            .stage_edit_with_base(&rom, &edit, Some(base))
            .expect("stage remove middle");
        let after_rom = apply_patches(&rom, &patches);
        assert_eq!(&after_rom[0x0800..0x0808], orig_slot0.as_slice());
        assert_eq!(&after_rom[0x0808..0x0810], orig_slot2.as_slice());

        let after = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("1"))
            .expect("read shortened trainer 1");
        assert_eq!(after.fields.get("party_size"), Some(&FieldValue::U8(2)));
        assert_eq!(
            after.fields.get("party_order"),
            Some(&FieldValue::List(vec![
                FieldValue::U8(0),
                FieldValue::U8(1)
            ]))
        );
        assert_eq!(
            after.fields.get("party_1_iv"),
            Some(&FieldValue::ScaledInt(ScaledIntValue {
                display: None,
                raw: Some(350),
            }))
        );
        assert_eq!(
            after.fields.get("party_1_species"),
            Some(&FieldValue::U16(3))
        );
        let header = GbaPlatformAdapter::new()
            .probe_header(&after_rom)
            .expect("probe");
        assert!(matches!(
            adapter.match_rom_with_base(&header, &after_rom, Some(base)),
            crate::sdk::ProfileMatch::Matched { .. }
        ));
    }

    #[test]
    fn member_order_add_repoints_into_free_space_and_applies_same_edit_slot_fields() {
        let (rom, sha, adapter) = upgrade_fixture(default_free_space());
        let base = base_prov(&rom, &sha);

        // 1. Add a 3rd member to trainer 1 with explicit party_2_* edits in the same StagedEdit.
        let edit = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([
                (
                    "party_order".into(),
                    FieldValue::List(vec![
                        FieldValue::U8(0),
                        FieldValue::U8(1),
                        FieldValue::U8(255),
                    ]),
                ),
                ("party_2_species".into(), FieldValue::U16(2)),
                ("party_2_lvl".into(), FieldValue::U8(20)),
            ]),
        };
        let patches = adapter
            .stage_edit_with_base(&rom, &edit, Some(base))
            .expect("stage add with explicit fields");
        let after_rom = apply_patches(&rom, &patches);
        let after = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("1"))
            .expect("read grown trainer 1");
        assert_eq!(after.fields.get("party_size"), Some(&FieldValue::U8(3)));
        assert_eq!(
            after.fields.get("party_2_species"),
            Some(&FieldValue::U16(2))
        );
        assert_eq!(after.fields.get("party_2_lvl"), Some(&FieldValue::U8(20)));
        assert_eq!(
            after.fields.get("party_0_iv"),
            Some(&FieldValue::ScaledInt(ScaledIntValue {
                display: None,
                raw: Some(300),
            }))
        );
        let Some(&FieldValue::Pointer(new_ptr)) = after.fields.get("party_ptr") else {
            panic!("missing party_ptr");
        };
        let new_off = (new_ptr - GBA_ROM_BASE_ADDR) as usize;
        assert!((FREE_START + DEFAULT_FREE_SPACE_GUARD_BYTES..FREE_END).contains(&new_off));
        let header = GbaPlatformAdapter::new()
            .probe_header(&after_rom)
            .expect("probe");
        assert!(matches!(
            adapter.match_rom_with_base(&header, &after_rom, Some(base)),
            crate::sdk::ProfileMatch::Matched { .. }
        ));

        // 2. Add a default-initialized member on trainer 2 (flags=3, custom moves + items).
        let edit_t2 = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("2"),
            changes: BTreeMap::from([(
                "party_order".into(),
                FieldValue::List(vec![FieldValue::U8(0), FieldValue::U8(255)]),
            )]),
        };
        let patches_t2 = adapter
            .stage_edit_with_base(&rom, &edit_t2, Some(base))
            .expect("stage default add on flags=3");
        let after_t2_rom = apply_patches(&rom, &patches_t2);
        let after_t2 = adapter
            .read_entity(&after_t2_rom, "trainers", &EntityId::from("2"))
            .expect("read grown trainer 2");
        assert_eq!(after_t2.fields.get("party_size"), Some(&FieldValue::U8(2)));
        assert_eq!(
            after_t2.fields.get("party_1_species"),
            Some(&FieldValue::U16(1))
        );
        assert_eq!(after_t2.fields.get("party_1_lvl"), Some(&FieldValue::U8(1)));
        let Some(FieldValue::List(moves)) = after_t2.fields.get("party_1_moves") else {
            panic!("missing default moves on new slot");
        };
        assert!(
            !moves.is_empty(),
            "new slot must have at least 1 valid move"
        );
        assert!(moves.iter().all(|m| !matches!(m, FieldValue::U16(0))));
        let header_t2 = GbaPlatformAdapter::new()
            .probe_header(&after_t2_rom)
            .expect("probe");
        assert!(matches!(
            adapter.match_rom_with_base(&header_t2, &after_t2_rom, Some(base)),
            crate::sdk::ProfileMatch::Matched { .. }
        ));

        // 3. Simultaneous layout upgrade + order_field (reorder + add) in one StagedEdit.
        let edit_combo = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("4"),
            changes: BTreeMap::from([
                ("party_has_moves".into(), FieldValue::Bool(true)),
                (
                    "party_order".into(),
                    FieldValue::List(vec![
                        FieldValue::U8(1),
                        FieldValue::U8(0),
                        FieldValue::U8(255),
                    ]),
                ),
                ("party_2_species".into(), FieldValue::U16(1)),
                ("party_2_lvl".into(), FieldValue::U8(10)),
            ]),
        };
        let patches_combo = adapter
            .stage_edit_with_base(&rom, &edit_combo, Some(base))
            .expect("stage simultaneous upgrade + order_field");
        let after_combo_rom = apply_patches(&rom, &patches_combo);
        let after_combo = adapter
            .read_entity(&after_combo_rom, "trainers", &EntityId::from("4"))
            .expect("read upgraded + grown trainer 4");
        assert_eq!(
            after_combo.fields.get("party_flags"),
            Some(&FieldValue::U8(1))
        );
        assert_eq!(
            after_combo.fields.get("party_size"),
            Some(&FieldValue::U8(3))
        );
        assert_eq!(
            after_combo.fields.get("party_0_species"),
            Some(&FieldValue::U16(2))
        );
        assert_eq!(
            after_combo.fields.get("party_1_species"),
            Some(&FieldValue::U16(1))
        );
        assert_eq!(
            after_combo.fields.get("party_2_species"),
            Some(&FieldValue::U16(1))
        );
        assert_eq!(
            after_combo.fields.get("party_2_lvl"),
            Some(&FieldValue::U8(10))
        );
        for field in ["party_0_moves", "party_1_moves", "party_2_moves"] {
            let Some(FieldValue::List(ms)) = after_combo.fields.get(field) else {
                panic!("missing {field} after simultaneous upgrade + order_field");
            };
            assert!(!ms.is_empty(), "{field} must be non-empty");
            assert!(ms.iter().all(|m| !matches!(m, FieldValue::U16(0))));
        }
        let header_combo = GbaPlatformAdapter::new()
            .probe_header(&after_combo_rom)
            .expect("probe");
        assert!(matches!(
            adapter.match_rom_with_base(&header_combo, &after_combo_rom, Some(base)),
            crate::sdk::ProfileMatch::Matched { .. }
        ));

        // 4. Simultaneous upgrade + add with default species/lvl and explicit moves override.
        let edit_default_combo = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("4"),
            changes: BTreeMap::from([
                ("party_has_moves".into(), FieldValue::Bool(true)),
                (
                    "party_order".into(),
                    FieldValue::List(vec![FieldValue::U8(0), FieldValue::U8(255)]),
                ),
            ]),
        };
        let patches_def = adapter
            .stage_edit_with_base(&rom, &edit_default_combo, Some(base))
            .expect("stage simultaneous upgrade + default add");
        let after_def_rom = apply_patches(&rom, &patches_def);
        let after_def = adapter
            .read_entity(&after_def_rom, "trainers", &EntityId::from("4"))
            .expect("read upgraded + default-added trainer 4");
        let Some(FieldValue::List(def_moves)) = after_def.fields.get("party_1_moves") else {
            panic!("missing party_1_moves on default add");
        };
        assert!(!def_moves.is_empty());
        assert!(def_moves.iter().all(|m| !matches!(m, FieldValue::U16(0))));

        let edit_override = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("4"),
            changes: BTreeMap::from([
                ("party_has_moves".into(), FieldValue::Bool(true)),
                (
                    "party_order".into(),
                    FieldValue::List(vec![FieldValue::U8(0), FieldValue::U8(255)]),
                ),
                (
                    "party_1_moves".into(),
                    FieldValue::List(vec![FieldValue::U16(5)]),
                ),
            ]),
        };
        let patches_ovr = adapter
            .stage_edit_with_base(&rom, &edit_override, Some(base))
            .expect("stage simultaneous upgrade + explicit moves override");
        let after_ovr_rom = apply_patches(&rom, &patches_ovr);
        let after_ovr = adapter
            .read_entity(&after_ovr_rom, "trainers", &EntityId::from("4"))
            .expect("read upgraded + overridden trainer 4");
        assert_eq!(
            after_ovr.fields.get("party_1_moves"),
            Some(&FieldValue::List(vec![FieldValue::U16(5)]))
        );
    }

    #[test]
    fn member_order_refuses_duplicates_out_of_range_conflicting_size_min_max_and_full_free_space() {
        let (rom, sha, adapter) = upgrade_fixture(default_free_space());
        let base = base_prov(&rom, &sha);

        let bad_cases = [
            // Duplicate existing index.
            BTreeMap::from([(
                "party_order".into(),
                FieldValue::List(vec![FieldValue::U8(0), FieldValue::U8(0)]),
            )]),
            // Index >= orig_size (other than sentinel 255).
            BTreeMap::from([(
                "party_order".into(),
                FieldValue::List(vec![FieldValue::U8(0), FieldValue::U8(2)]),
            )]),
            // Conflicting order_field + size_field in same edit.
            BTreeMap::from([
                (
                    "party_order".into(),
                    FieldValue::List(vec![FieldValue::U8(0)]),
                ),
                ("party_size".into(), FieldValue::U8(1)),
            ]),
            // Removing below min_count.
            BTreeMap::from([("party_order".into(), FieldValue::List(vec![]))]),
            // Exceeding max_count (7 > 6).
            BTreeMap::from([(
                "party_order".into(),
                FieldValue::List(vec![
                    FieldValue::U8(0),
                    FieldValue::U8(1),
                    FieldValue::U8(255),
                    FieldValue::U8(255),
                    FieldValue::U8(255),
                    FieldValue::U8(255),
                    FieldValue::U8(255),
                ]),
            )]),
        ];
        for changes in bad_cases {
            let edit = StagedEdit {
                schema_id: "trainers".into(),
                id: EntityId::from("1"),
                changes,
            };
            let err = adapter
                .stage_edit_with_base(&rom, &edit, Some(base))
                .expect_err("invalid order_field must be refused");
            assert!(
                matches!(err, AdapterError::ConstraintViolation { .. }),
                "expected ConstraintViolation, got {err:?}"
            );
        }

        // Growing with base == None must fail closed.
        let grow = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([(
                "party_order".into(),
                FieldValue::List(vec![
                    FieldValue::U8(0),
                    FieldValue::U8(1),
                    FieldValue::U8(255),
                ]),
            )]),
        };
        assert!(matches!(
            adapter.stage_edit_with_base(&rom, &grow, None),
            Err(AdapterError::ConstraintViolation { .. })
        ));

        // Growing when free_space is exhausted must fail closed.
        let tiny_free = vec![FreeSpaceRange {
            start: FREE_START,
            end: FREE_START + 32,
            fill_byte: 0xFF,
            guard_bytes: DEFAULT_FREE_SPACE_GUARD_BYTES,
        }];
        let (rom2, sha2, adapter2) = upgrade_fixture(tiny_free);
        let err = adapter2
            .stage_edit_with_base(&rom2, &grow, Some(base_prov(&rom2, &sha2)))
            .expect_err("growing without enough free space must fail");
        assert!(matches!(err, AdapterError::ConstraintViolation { .. }));

        // Direct party_size growth on a free-space profile directs callers to party_order.
        let direct_grow = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([("party_size".into(), FieldValue::U8(3))]),
        };
        let err = adapter
            .stage_edit_with_base(&rom, &direct_grow, Some(base))
            .expect_err("direct size_field grow must be refused");
        match err {
            AdapterError::ConstraintViolation { message, .. } => {
                assert!(
                    message.contains("party_order"),
                    "expected message directing to party_order, got: {message}"
                );
                assert!(!message.contains("yet"), "stale wording: {message}");
            }
            other => panic!("expected ConstraintViolation, got {other:?}"),
        }

        // Direct party_size shrinking without order_field stays backward-compatible.
        let shrink = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([("party_size".into(), FieldValue::U8(1))]),
        };
        let shrink_patches = adapter
            .stage_edit_with_base(&rom, &shrink, Some(base))
            .expect("direct size_field shrink remains valid");
        let shrunk_rom = apply_patches(&rom, &shrink_patches);
        let shrunk = adapter
            .read_entity(&shrunk_rom, "trainers", &EntityId::from("1"))
            .expect("read shrunk trainer 1");
        assert_eq!(shrunk.fields.get("party_size"), Some(&FieldValue::U8(1)));
    }

    #[test]
    fn member_order_shared_pointer_copies_only_edited_record_and_emits_warning_note() {
        let (mut rom, _sha, adapter) = upgrade_fixture(default_free_space());
        let mut profile = adapter.profile().clone();
        let t4 = 0x0400 + 4 * 40;
        let shared_ptr = GBA_ROM_BASE_ADDR + 0x0800;
        rom[t4 + 36..t4 + 40].copy_from_slice(&shared_ptr.to_le_bytes());
        rom[0xBD] = compute_header_checksum(&rom);
        let sha = GbaPlatformAdapter::new()
            .probe_header(&rom)
            .expect("probe")
            .sha256;
        profile.base_sha256 = sha.clone();
        let adapter = Gen3Adapter::from_profile(profile).expect("rebuild shared adapter");
        let base = base_prov(&rom, &sha);

        let orig_shared_bytes = rom[0x0800..0x0810].to_vec();
        let before = adapter
            .read_entity(&rom, "trainers", &EntityId::from("1"))
            .expect("before");

        let edit = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([(
                "party_order".into(),
                FieldValue::List(vec![FieldValue::U8(1), FieldValue::U8(0)]),
            )]),
        };
        let patches = adapter
            .stage_edit_with_base(&rom, &edit, Some(base))
            .expect("stage shared reorder");
        let after_rom = apply_patches(&rom, &patches);

        // Peer trainer 4 keeps orig_ptr and untouched bytes.
        assert_eq!(&after_rom[0x0800..0x0810], orig_shared_bytes.as_slice());
        let peer = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("4"))
            .expect("peer trainer 4");
        assert_eq!(
            peer.fields.get("party_ptr"),
            Some(&FieldValue::Pointer(shared_ptr))
        );

        // Edited trainer 1 repointed into free space and reordered.
        let after = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("1"))
            .expect("after trainer 1");
        assert_ne!(
            after.fields.get("party_ptr"),
            Some(&FieldValue::Pointer(shared_ptr))
        );
        assert_eq!(
            after.fields.get("party_0_species"),
            Some(&FieldValue::U16(2))
        );
        assert_eq!(
            after.fields.get("party_1_species"),
            Some(&FieldValue::U16(1))
        );

        let notes = adapter.notes(&after_rom, &before, &after);
        assert!(
            notes
                .iter()
                .any(|n| n.text.contains("shares") && n.text.contains("free space")),
            "expected shared-pointer warning note, got {notes:?}"
        );

        let header = GbaPlatformAdapter::new()
            .probe_header(&after_rom)
            .expect("probe");
        assert!(matches!(
            adapter.match_rom_with_base(&header, &after_rom, Some(base)),
            crate::sdk::ProfileMatch::Matched { .. }
        ));
    }

    #[test]
    fn view_entity_with_base_caps_count_limit_when_free_space_missing_or_full() {
        // 1. Plenty of free space -> max = 6, reason = None.
        let (rom, sha, adapter) = upgrade_fixture(default_free_space());
        let base = base_prov(&rom, &sha);
        let view_ok = adapter
            .view_entity_with_base(&rom, "trainers", &EntityId::from("1"), Some(base))
            .expect("view with free space");
        let limit_ok = view_ok.limits.get("party_size").expect("party_size limit");
        assert_eq!(limit_ok.min, Some(1));
        assert_eq!(limit_ok.max, Some(6));
        assert_eq!(limit_ok.reason, None);

        // 2. Without base -> capped to current size with reason.
        let view_no_base = adapter
            .view_entity_with_base(&rom, "trainers", &EntityId::from("1"), None)
            .expect("view without base");
        let limit_no_base = view_no_base
            .limits
            .get("party_size")
            .expect("party_size limit without base");
        assert_eq!(limit_no_base.max, Some(2));
        assert!(limit_no_base.reason.is_some());

        // 3. Free space missing -> capped to current size with reason.
        let (rom_none, sha_none, adapter_none) = upgrade_fixture(Vec::new());
        let view_none = adapter_none
            .view_entity_with_base(
                &rom_none,
                "trainers",
                &EntityId::from("1"),
                Some(base_prov(&rom_none, &sha_none)),
            )
            .expect("view missing free space");
        let limit_none = view_none
            .limits
            .get("party_size")
            .expect("party_size limit missing free space");
        assert_eq!(limit_none.max, Some(2));
        assert!(limit_none.reason.is_some());

        // 4. Free space full (too small for 3 * 8 = 24 bytes + 2 * 16 guard = 56 bytes) -> capped to 2 with reason.
        let tiny_free = vec![FreeSpaceRange {
            start: FREE_START,
            end: FREE_START + 40,
            fill_byte: 0xFF,
            guard_bytes: DEFAULT_FREE_SPACE_GUARD_BYTES,
        }];
        let (rom_full, sha_full, adapter_full) = upgrade_fixture(tiny_free);
        let view_full = adapter_full
            .view_entity_with_base(
                &rom_full,
                "trainers",
                &EntityId::from("1"),
                Some(base_prov(&rom_full, &sha_full)),
            )
            .expect("view full free space");
        let limit_full = view_full
            .limits
            .get("party_size")
            .expect("party_size limit full free space");
        assert_eq!(limit_full.min, Some(1));
        assert_eq!(limit_full.max, Some(2));
        assert!(
            limit_full
                .reason
                .as_deref()
                .is_some_and(|r| r.to_lowercase().contains("free space")),
            "expected free space reason, got {:?}",
            limit_full.reason
        );
    }

    #[test]
    fn member_order_rejected_as_unknown_field_when_free_space_missing() {
        let (rom, sha, adapter) = upgrade_fixture(Vec::new());
        let base = base_prov(&rom, &sha);

        for order in [
            vec![FieldValue::U8(1), FieldValue::U8(0)],
            vec![FieldValue::U8(0)],
            vec![FieldValue::U8(0), FieldValue::U8(1), FieldValue::U8(255)],
        ] {
            let edit = StagedEdit {
                schema_id: "trainers".into(),
                id: EntityId::from("1"),
                changes: BTreeMap::from([("party_order".into(), FieldValue::List(order))]),
            };
            let err = adapter
                .stage_edit_with_base(&rom, &edit, Some(base))
                .expect_err("party_order must be rejected when free_space is empty");
            assert!(
                matches!(
                    err,
                    AdapterError::UnknownField { ref field, .. } if field == "party_order"
                ),
                "expected UnknownField(party_order), got {err:?}"
            );
        }
    }

    #[test]
    fn member_order_fallback_list_defaults_handle_u32_unique_and_item_max() {
        use crate::adapters::gen3::members::MemberField;
        use crate::adapters::gen3_engine::ProfileFieldKind;

        let (rom, sha, base_adapter) = upgrade_fixture(default_free_space());
        let mut profile = base_adapter.profile().clone();
        let trainers = profile
            .tables
            .records
            .get_mut("trainers")
            .expect("trainers");
        let members = trainers.members.as_mut().expect("members");
        // Add u32 unique (min=2,max=2) and u8 zero-max (min=1,item_max=0) lists on layout 1.
        members.fields.push(MemberField {
            name: "tags".into(),
            label: "Party {slot} tags".into(),
            kind: ProfileFieldKind::List,
            length: 0,
            bits: None,
            min: None,
            max: None,
            readonly: false,
            short_label: Some("Tags".into()),
            member_group: None,
            names: None,
            picture: None,
            link_schema: None,
            technical: false,
            raw_max: None,
            display_max: None,
            flags: Vec::new(),
            min_selected: None,
            max_selected: None,
            item_kind: Some(ProfileFieldKind::U32),
            item_length: Some(4),
            min_len: Some(2),
            max_len: Some(2),
            item_min: Some(1),
            item_max: Some(100),
            empty_value: Some(0),
            gapless: true,
            unique: true,
            missing_state: None,
            missing_reason: None,
        });
        members.fields.push(MemberField {
            name: "zeros".into(),
            label: "Party {slot} zeros".into(),
            kind: ProfileFieldKind::List,
            length: 0,
            bits: None,
            min: None,
            max: None,
            readonly: false,
            short_label: Some("Zeros".into()),
            member_group: None,
            names: None,
            picture: None,
            link_schema: None,
            technical: false,
            raw_max: None,
            display_max: None,
            flags: Vec::new(),
            min_selected: None,
            max_selected: None,
            item_kind: Some(ProfileFieldKind::U8),
            item_length: Some(1),
            min_len: Some(1),
            max_len: Some(1),
            item_min: Some(0),
            item_max: Some(0),
            empty_value: None,
            gapless: false,
            unique: false,
            missing_state: None,
            missing_reason: None,
        });
        members.upgrades.clear();
        let layout1 = members
            .layouts
            .iter_mut()
            .find(|l| l.flags_value == 1)
            .expect("layout 1");
        layout1.fields.remove("moves");
        layout1.fields.insert("tags".into(), 6);
        layout1.fields.insert("zeros".into(), 14);

        let adapter = Gen3Adapter::from_profile(profile).expect("rebuild generic list adapter");
        let base = base_prov(&rom, &sha);
        let edit = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("3"),
            changes: BTreeMap::from([(
                "party_order".into(),
                FieldValue::List(vec![
                    FieldValue::U8(0),
                    FieldValue::U8(1),
                    FieldValue::U8(255),
                ]),
            )]),
        };
        let patches = adapter
            .stage_edit_with_base(&rom, &edit, Some(base))
            .expect("stage add with generic u32 unique and zero-max lists");
        let after_rom = apply_patches(&rom, &patches);
        let after = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("3"))
            .expect("read trainer 3");
        assert_eq!(
            after.fields.get("party_2_tags"),
            Some(&FieldValue::List(vec![
                FieldValue::U32(1),
                FieldValue::U32(2)
            ]))
        );
        assert_eq!(
            after.fields.get("party_2_zeros"),
            Some(&FieldValue::List(vec![FieldValue::U8(0)]))
        );
    }

    #[test]
    fn profile_rejects_member_min_count_zero() {
        let (_rom, _sha, base_adapter) = upgrade_fixture(default_free_space());
        let mut profile = base_adapter.profile().clone();
        profile
            .tables
            .records
            .get_mut("trainers")
            .expect("trainers")
            .members
            .as_mut()
            .expect("members")
            .min_count = 0;
        let err = Gen3Adapter::from_profile(profile)
            .err()
            .expect("min_count=0 must be rejected");
        assert!(
            err.0.contains("invalid member count bounds"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn consecutive_repoints_reserve_live_spans_when_trailing_bytes_match_fill_byte() {
        for guard_bytes in [0usize, 16usize] {
            let fs = vec![FreeSpaceRange {
                start: FREE_START,
                end: FREE_END,
                fill_byte: 0x00,
                guard_bytes,
            }];
            let (mut rom, _sha, base_adapter) = upgrade_fixture(fs);
            rom[FREE_START..FREE_END].fill(0x00);
            let sha = crate::persistence::blobs::sha256_hex(&rom);
            let mut profile = base_adapter.profile().clone();
            profile.base_sha256 = sha.clone();
            let adapter = Gen3Adapter::from_profile(profile).expect("adapter");
            let base = base_prov(&rom, &sha);

            // Rev 1: repoint trainer 1 with trailing 0x00 move padding (stride 16 * 2 = 32 bytes).
            let edit1 = StagedEdit {
                schema_id: "trainers".into(),
                id: EntityId::from("1"),
                changes: BTreeMap::from([
                    ("party_has_moves".into(), FieldValue::Bool(true)),
                    (
                        "party_1_moves".into(),
                        FieldValue::List(vec![FieldValue::U16(1)]),
                    ),
                ]),
            };
            let p1 = adapter
                .stage_edit_with_base(&rom, &edit1, Some(base))
                .expect("rev 1 repoint");
            let rom1 = apply_patches(&rom, &p1);
            let t1_after1 = adapter
                .read_entity(&rom1, "trainers", &EntityId::from("1"))
                .expect("read t1 after rev1");
            let Some(&FieldValue::Pointer(ptr1)) = t1_after1.fields.get("party_ptr") else {
                panic!("expected t1 pointer");
            };
            let off1 = (ptr1 - GBA_ROM_BASE_ADDR) as usize;

            // Rev 2: repoint trainer 4; must not overlap t1's 32-byte span or violate guard_bytes.
            let edit2 = StagedEdit {
                schema_id: "trainers".into(),
                id: EntityId::from("4"),
                changes: BTreeMap::from([("party_has_moves".into(), FieldValue::Bool(true))]),
            };
            let p2 = adapter
                .stage_edit_with_base(&rom1, &edit2, Some(base))
                .expect("rev 2 repoint");
            let rom2 = apply_patches(&rom1, &p2);
            let t4_after2 = adapter
                .read_entity(&rom2, "trainers", &EntityId::from("4"))
                .expect("read t4 after rev2");
            let Some(&FieldValue::Pointer(ptr4)) = t4_after2.fields.get("party_ptr") else {
                panic!("expected t4 pointer");
            };
            let off4 = (ptr4 - GBA_ROM_BASE_ADDR) as usize;
            assert!(
                off4 >= off1 + 32 + guard_bytes,
                "guard_bytes={guard_bytes}: rev2 offset 0x{off4:X} violated rev1 span 0x{off1:X}..0x{:X}",
                off1 + 32
            );
            let header = GbaPlatformAdapter::new()
                .probe_header(&rom2)
                .expect("probe");
            assert!(matches!(
                adapter.match_rom_with_base(&header, &rom2, Some(base)),
                crate::sdk::ProfileMatch::Matched { .. }
            ));
        }
    }

    #[test]
    fn shared_pointer_direct_size_shrink_with_member_edit_copies_on_move() {
        let (mut rom, _sha, base_adapter) = upgrade_fixture(default_free_space());
        let shared_ptr = GBA_ROM_BASE_ADDR + 0x0800;
        let t4_off = 0x0400 + 4 * 40;
        rom[t4_off] = 0;
        rom[t4_off + 32] = 2;
        rom[t4_off + 36..t4_off + 40].copy_from_slice(&shared_ptr.to_le_bytes());
        rom[0xBD] = compute_header_checksum(&rom);
        let sha = crate::persistence::blobs::sha256_hex(&rom);
        let mut profile = base_adapter.profile().clone();
        profile.base_sha256 = sha.clone();
        let adapter = Gen3Adapter::from_profile(profile).expect("adapter");
        let base = base_prov(&rom, &sha);
        let orig_shared_bytes = rom[0x0800..0x0810].to_vec();

        let before = adapter
            .read_entity(&rom, "trainers", &EntityId::from("1"))
            .expect("before");
        let edit = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([
                ("party_size".into(), FieldValue::U8(1)),
                ("party_0_lvl".into(), FieldValue::U8(99)),
            ]),
        };
        let patches = adapter
            .stage_edit_with_base(&rom, &edit, Some(base))
            .expect("stage shared shrink + member edit");
        let after_rom = apply_patches(&rom, &patches);

        // Shared rev-0 buffer and peer trainer 4 remain untouched.
        assert_eq!(&after_rom[0x0800..0x0810], orig_shared_bytes.as_slice());
        let peer = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("4"))
            .expect("peer");
        assert_eq!(peer.fields.get("party_0_lvl"), Some(&FieldValue::U8(15)));

        let after = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("1"))
            .expect("after");
        assert_eq!(after.fields.get("party_size"), Some(&FieldValue::U8(1)));
        assert_eq!(after.fields.get("party_0_lvl"), Some(&FieldValue::U8(99)));
        assert_ne!(
            after.fields.get("party_ptr"),
            Some(&FieldValue::Pointer(shared_ptr))
        );
        let notes = adapter.notes(&after_rom, &before, &after);
        assert!(
            notes.iter().any(|n| n.text.contains("free space")),
            "expected shared-pointer repoint note, got {notes:?}"
        );
    }

    #[test]
    fn profile_rejects_writable_member_ptr_or_flags_field() {
        let (_rom, _sha, base_adapter) = upgrade_fixture(default_free_space());
        for field_name in ["party_ptr", "party_flags"] {
            let mut profile = base_adapter.profile().clone();
            let field = profile
                .tables
                .records
                .get_mut("trainers")
                .expect("trainers")
                .fields
                .iter_mut()
                .find(|f| f.name == field_name)
                .expect("control field");
            field.readonly = false;
            let err = Gen3Adapter::from_profile(profile)
                .err()
                .unwrap_or_else(|| panic!("writable {field_name} must be rejected"));
            assert!(
                err.0.contains("readonly"),
                "unexpected error for {field_name}: {err}"
            );
        }
    }

    #[test]
    fn shared_pointer_repoint_note_attaches_to_order_field_even_when_size_is_technical() {
        let (mut rom, _sha, base_adapter) = upgrade_fixture(default_free_space());
        let shared_ptr = GBA_ROM_BASE_ADDR + 0x0800;
        let t4_off = 0x0400 + 4 * 40;
        rom[t4_off] = 0;
        rom[t4_off + 32] = 2;
        rom[t4_off + 36..t4_off + 40].copy_from_slice(&shared_ptr.to_le_bytes());
        rom[0xBD] = compute_header_checksum(&rom);
        let sha = crate::persistence::blobs::sha256_hex(&rom);
        let mut profile = base_adapter.profile().clone();
        profile.base_sha256 = sha.clone();
        profile
            .tables
            .records
            .get_mut("trainers")
            .expect("trainers")
            .fields
            .iter_mut()
            .find(|f| f.name == "party_size")
            .expect("party_size")
            .technical = true;
        let adapter = Gen3Adapter::from_profile(profile).expect("adapter");
        let base = base_prov(&rom, &sha);

        let before = adapter
            .read_entity(&rom, "trainers", &EntityId::from("1"))
            .expect("before");
        let edit = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([("party_has_items".into(), FieldValue::Bool(true))]),
        };
        let patches = adapter
            .stage_edit_with_base(&rom, &edit, Some(base))
            .expect("stage");
        let after_rom = apply_patches(&rom, &patches);
        let after = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("1"))
            .expect("after");

        let notes = adapter.notes(&after_rom, &before, &after);
        let shared_note = notes
            .iter()
            .find(|n| n.text.contains("shares") && n.text.contains("free space"))
            .expect("expected shared-pointer repoint note");
        assert_eq!(shared_note.field, "party_order");
    }

    #[test]
    fn upgrade_default_moves_falls_back_when_derived_is_absent_or_empty() {
        let (rom, sha, base_adapter) = upgrade_fixture(default_free_space());
        let mut profile = base_adapter.profile().clone();
        profile
            .tables
            .records
            .get_mut("trainers")
            .expect("trainers")
            .derived = None;
        let adapter = Gen3Adapter::from_profile(profile).expect("adapter without derived");
        let base = base_prov(&rom, &sha);

        let edit = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([("party_has_moves".into(), FieldValue::Bool(true))]),
        };
        let patches = adapter
            .stage_edit_with_base(&rom, &edit, Some(base))
            .expect("stage moves upgrade without derived");
        let after_rom = apply_patches(&rom, &patches);
        let after = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("1"))
            .expect("after");
        assert_eq!(
            after.fields.get("party_0_moves"),
            Some(&FieldValue::List(vec![FieldValue::U16(1)]))
        );
        assert_eq!(
            after.fields.get("party_1_moves"),
            Some(&FieldValue::List(vec![FieldValue::U16(1)]))
        );
    }

    #[test]
    fn cross_layout_copy_masks_packed_bitfields() {
        let (mut rom, _sha, base_adapter) = upgrade_fixture(default_free_space());
        // Byte at 0x0800+3 is unused padding in all layouts; set both nibbles (0xD5 = high 0xD, low 0x5).
        rom[0x0800 + 3] = 0xD5;
        rom[0xBD] = compute_header_checksum(&rom);
        let sha = crate::persistence::blobs::sha256_hex(&rom);
        let mut profile = base_adapter.profile().clone();
        profile.base_sha256 = sha.clone();
        let members = profile
            .tables
            .records
            .get_mut("trainers")
            .expect("trainers")
            .members
            .as_mut()
            .expect("members");
        let make_nibble = |name: &str, first: u8| super::MemberField {
            name: name.into(),
            label: format!("Party {{slot}} {name}"),
            kind: super::ProfileFieldKind::U8,
            length: 1,
            bits: Some((first, 4)),
            min: None,
            max: None,
            readonly: false,
            technical: false,
            short_label: None,
            member_group: None,
            names: None,
            picture: None,
            link_schema: None,
            missing_state: None,
            missing_reason: None,
            raw_max: None,
            display_max: None,
            flags: Vec::new(),
            min_selected: None,
            max_selected: None,
            item_kind: None,
            item_length: None,
            min_len: None,
            max_len: None,
            item_min: None,
            item_max: None,
            empty_value: None,
            gapless: false,
            unique: false,
        };
        members.fields.push(make_nibble("tag_a", 0));
        members.fields.push(make_nibble("tag_b", 4));
        for layout in &mut members.layouts {
            layout.fields.insert("tag_a".into(), 3);
            if layout.flags_value == 2 {
                layout.fields.insert("tag_b".into(), 3);
            }
        }
        let adapter = Gen3Adapter::from_profile(profile).expect("packed adapter");
        let base = base_prov(&rom, &sha);

        let edit = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([("party_has_items".into(), FieldValue::Bool(true))]),
        };
        let patches = adapter
            .stage_edit_with_base(&rom, &edit, Some(base))
            .expect("stage packed cross-layout upgrade");
        let after_rom = apply_patches(&rom, &patches);
        let after = adapter
            .read_entity(&after_rom, "trainers", &EntityId::from("1"))
            .expect("after");
        assert_eq!(after.fields.get("party_0_tag_a"), Some(&FieldValue::U8(5)));
        assert_eq!(after.fields.get("party_0_tag_b"), Some(&FieldValue::U8(0)));
    }

    #[test]
    fn identity_order_edit_allowed_below_min_count_and_write_list_items_rejects_short_slice() {
        let (rom, _sha, base_adapter) = upgrade_fixture(default_free_space());
        let mut profile = base_adapter.profile().clone();
        let table = profile
            .tables
            .records
            .get_mut("trainers")
            .expect("trainers");
        table.members.as_mut().expect("members").min_count = 3;
        let members = table.members.as_ref().expect("members");
        let rec_start = 0x0400 + 40;
        let rec = &rom[rec_start..rec_start + 40];
        let orig =
            crate::adapters::gen3::members::resolve_members(&rom, rec, table, members, rec_start)
                .expect("resolve trainer 1");
        assert_eq!(orig.size, 2);

        // Trainer 1 has size=2 < min_count=3; unchanged identity order [0, 1] must succeed as no-op.
        let edit = StagedEdit {
            schema_id: "trainers".into(),
            id: EntityId::from("1"),
            changes: BTreeMap::from([(
                "party_order".into(),
                FieldValue::List(vec![FieldValue::U8(0), FieldValue::U8(1)]),
            )]),
        };
        let parsed = super::parse_order_request(members, &orig, &edit)
            .expect("identity order edit below min_count must succeed")
            .expect("parsed order");
        assert!(!parsed.is_changing(orig.size));

        let mut tiny = [0u8; 2];
        assert!(matches!(
            super::write_list_items(&mut tiny, 0, 2, 2, 0, &[1, 2]),
            Err(AdapterError::OutOfBounds { .. })
        ));
    }

    #[test]
    fn shared_pointer_with_exhausted_free_space_disables_reorder_and_remove_with_reason() {
        let tiny_fs = vec![FreeSpaceRange {
            start: FREE_START,
            end: FREE_START + 8,
            fill_byte: 0xFF,
            guard_bytes: 0,
        }];
        let (mut rom, _sha, base_adapter) = upgrade_fixture(tiny_fs);
        let shared_ptr = GBA_ROM_BASE_ADDR + 0x0800;
        let t4_off = 0x0400 + 4 * 40;
        rom[t4_off] = 0;
        rom[t4_off + 32] = 2;
        rom[t4_off + 36..t4_off + 40].copy_from_slice(&shared_ptr.to_le_bytes());
        rom[0xBD] = compute_header_checksum(&rom);
        let sha = crate::persistence::blobs::sha256_hex(&rom);
        let mut profile = base_adapter.profile().clone();
        profile.base_sha256 = sha.clone();
        let adapter = Gen3Adapter::from_profile(profile).expect("shared tiny-fs adapter");
        let base = base_prov(&rom, &sha);

        // Trainer 1 needs 16 bytes to copy its shared 2-member party, but only 8 bytes remain.
        let view = adapter
            .view_entity_with_base(&rom, "trainers", &EntityId::from("1"), Some(base))
            .expect("view trainer 1");
        let caps = view
            .member_capabilities
            .as_ref()
            .expect("expected member_capabilities override on shared exhausted ROM");
        assert!(!caps.can_add);
        assert!(!caps.can_remove);
        assert!(!caps.can_reorder);
        assert_eq!(
            caps.resize_reason.as_deref(),
            Some("Not enough free space left in this game file to copy this shared group.")
        );
        let size_limit = view.limits.get("party_size").expect("party_size limit");
        assert_eq!(size_limit.min, Some(2));
        assert_eq!(size_limit.max, Some(2));
        assert_eq!(
            size_limit.reason.as_deref(),
            Some("Not enough free space left in this game file to copy this shared group.")
        );
    }

    #[test]
    fn write_list_items_pads_unused_slots_with_nonzero_empty_value() {
        let mut buf = [0u8; 8];
        super::write_list_items(&mut buf, 0, 2, 4, 0xFFFF, &[7]).expect("pad partial list");
        assert_eq!(buf, [7, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);

        let mut empty_buf = [0u8; 8];
        super::write_list_items(&mut empty_buf, 0, 2, 4, 0xFFFF, &[]).expect("pad empty list");
        assert_eq!(empty_buf, [0xFF; 8]);
    }

    #[test]
    fn fallback_list_items_supports_signed_negative_bounds() {
        let mf: super::MemberField = toml::from_str(
            r#"
            name = "offsets"
            label = "Offsets"
            kind = "list"
            length = 4
            item_kind = "i8"
            item_length = 1
            item_min = -4
            item_max = -1
            min_len = 2
            max_len = 4
            unique = true
            "#,
        )
        .expect("parse signed list member field");
        let items = super::fallback_list_items(&mf, 2).expect("signed negative defaults");
        let mut buf = [0u8; 2];
        super::write_list_items(&mut buf, 0, 1, 2, 0, &items).expect("write signed defaults");
        assert_eq!(buf, [(-4i8) as u8, (-3i8) as u8]);
    }

    #[test]
    fn build_default_list_items_supplements_short_learned_moves_to_min_len() {
        let mf: super::MemberField = toml::from_str(
            r#"
            name = "moves"
            label = "Moves"
            kind = "list"
            length = 8
            item_kind = "u16"
            item_length = 2
            item_min = 1
            item_max = 10
            min_len = 2
            max_len = 4
            empty_value = 0
            unique = true
            "#,
        )
        .expect("parse moves field");
        let items = super::build_default_list_items(&mf, Some(&[1]), 2, 4).expect("supplement");
        assert_eq!(items, vec![1, 2]);

        let tight: super::MemberField = toml::from_str(
            r#"
            name = "moves"
            label = "Moves"
            kind = "list"
            length = 8
            item_kind = "u16"
            item_length = 2
            item_min = 1
            item_max = 2
            min_len = 2
            max_len = 4
            empty_value = 0
            unique = true
            "#,
        )
        .expect("parse tight moves field");
        assert_eq!(
            super::build_default_list_items(&tight, Some(&[1]), 2, 4).expect("exact domain"),
            vec![1, 2]
        );
        assert_eq!(
            super::build_default_list_items(&tight, Some(&[3]), 2, 4).expect("filter oob"),
            vec![1, 2]
        );
    }
}
