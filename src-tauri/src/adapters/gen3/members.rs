use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::adapters::gen3::names::NameListConfig;
use crate::adapters::gen3::pictures::PictureSetConfig;
use crate::adapters::gen3_engine::{
    bit_range_for, field_max_for, field_type_for, find_field, gba_ptr_to_offset, kind_length_ok,
    read_profile_field, ProfileFieldKind, ProfileLoadError, TableDescriptor,
};
use crate::sdk::{
    AdapterError, FieldConstraints, FieldDescriptor, FieldDisplay, FieldValue, MemberSchema,
};

fn default_min_count() -> u8 {
    1
}

/// Declarative repeating-member layout attached to a table.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MembersConfig {
    pub prefix: String,
    pub label: String,
    pub item_label: String,
    pub ptr_field: String,
    pub size_field: String,
    pub flags_field: String,
    #[serde(default = "default_min_count")]
    pub min_count: u8,
    pub max_count: u8,
    pub valid_flags_mask: u8,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub groups: Vec<String>,
    pub outcome_title: Option<String>,
    pub outcome_picture: Option<String>,
    pub outcome_primary: Option<MemberOutcomePrimary>,
    pub layouts: Vec<MemberLayout>,
    pub fields: Vec<MemberField>,
}

/// Primary detail line shown on each member in an outcome summary.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemberOutcomePrimary {
    pub field: String,
    pub format: String,
}

/// One storage layout variant selected by `flags_field == flags_value`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemberLayout {
    pub flags_value: u8,
    pub stride: usize,
    pub fields: BTreeMap<String, usize>,
}

/// One typed field stored inside each member slot.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemberField {
    pub name: String,
    pub label: String,
    pub kind: ProfileFieldKind,
    pub length: usize,
    /// First bit and width, for a value stored in part of a `u8`.
    pub bits: Option<(u8, u8)>,
    pub min: Option<i64>,
    pub max: Option<i64>,
    #[serde(default)]
    pub readonly: bool,
    pub short_label: Option<String>,
    pub member_group: Option<String>,
    /// Name list id.
    pub names: Option<String>,
    /// Picture set id.
    pub picture: Option<String>,
    /// Target schema id for cross-record links.
    pub link_schema: Option<String>,
    #[serde(default)]
    pub technical: bool,
}

pub(crate) struct ResolvedMembers<'a> {
    pub(crate) ptr: u32,
    pub(crate) flags: u8,
    pub(crate) offset: usize,
    pub(crate) size: u8,
    pub(crate) layout: &'a MemberLayout,
}

impl MembersConfig {
    pub(crate) fn field_name(&self, slot: u8, field: &str) -> String {
        format!("{}_{slot}_{field}", self.prefix)
    }

    pub(crate) fn layout_for(&self, flags: u8) -> Option<&MemberLayout> {
        self.layouts.iter().find(|l| l.flags_value == flags)
    }

    pub(crate) fn group_name(&self) -> &str {
        self.group.as_deref().unwrap_or(&self.label)
    }
}

/// Parses `{prefix}_{slot}_{field}` with canonical slot spelling (rejects leading zeros).
pub(crate) fn parse_member_field_name<'a>(
    members: &'a MembersConfig,
    name: &str,
) -> Option<(u8, &'a MemberField)> {
    let rest = name.strip_prefix(&members.prefix)?.strip_prefix('_')?;
    let (slot_str, field_name) = rest.split_once('_')?;
    let slot: u8 = slot_str.parse().ok()?;
    // One spelling per slot, so one edit cannot name the same byte twice.
    if slot >= members.max_count || slot.to_string() != slot_str {
        return None;
    }
    let field = members.fields.iter().find(|f| f.name == field_name)?;
    Some((slot, field))
}

pub(crate) fn validate_members(
    tid: &str,
    table: &TableDescriptor,
    members: &MembersConfig,
    base_names: &BTreeSet<&str>,
    name_lists: &BTreeMap<String, NameListConfig>,
    picture_sets: &BTreeMap<String, PictureSetConfig>,
) -> Result<(), ProfileLoadError> {
    if members.prefix.trim().is_empty()
        || members.prefix != members.prefix.trim()
        || members.label.trim().is_empty()
        || members.item_label.trim().is_empty()
    {
        return Err(ProfileLoadError(format!(
            "table '{tid}' members prefix, label, and item_label must be non-empty"
        )));
    }
    let has_kind = |name: &str, kind: ProfileFieldKind| {
        table
            .fields
            .iter()
            .any(|f| f.name == name && f.kind == kind)
    };
    if !has_kind(&members.ptr_field, ProfileFieldKind::GbaPtr)
        || !has_kind(&members.size_field, ProfileFieldKind::U8)
        || !has_kind(&members.flags_field, ProfileFieldKind::U8)
    {
        return Err(ProfileLoadError(format!(
            "table '{tid}' members references missing/mismatched control fields"
        )));
    }
    if members.max_count == 0 || members.min_count > members.max_count {
        return Err(ProfileLoadError(format!(
            "table '{tid}' invalid member count bounds"
        )));
    }
    let mut group_set = BTreeSet::new();
    for group in &members.groups {
        if group.trim().is_empty() || !group_set.insert(group.as_str()) {
            return Err(ProfileLoadError(format!(
                "table '{tid}' invalid or duplicate member group '{group}'"
            )));
        }
    }
    if members.fields.is_empty() {
        return Err(ProfileLoadError(format!(
            "table '{tid}' members must declare at least one field"
        )));
    }
    let mut field_map: BTreeMap<&str, &MemberField> = BTreeMap::new();
    for mf in &members.fields {
        if mf.name.trim().is_empty() || field_map.insert(mf.name.as_str(), mf).is_some() {
            return Err(ProfileLoadError(format!(
                "table '{tid}' invalid or duplicate member field '{}'",
                mf.name
            )));
        }
        if !kind_length_ok(mf.kind, mf.length) {
            return Err(ProfileLoadError(format!(
                "table '{tid}' member field '{}' has invalid length",
                mf.name
            )));
        }
        if let Some((first, width)) = mf.bits {
            if mf.kind != ProfileFieldKind::U8
                || width == 0
                || first.checked_add(width).is_none_or(|e| e > 8)
            {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' member field '{}' has invalid bits",
                    mf.name
                )));
            }
        }
        if let Some(ref mg) = mf.member_group {
            if !group_set.contains(mg.as_str()) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' member field '{}' uses unknown member group '{mg}'",
                    mf.name
                )));
            }
        }
        if let Some(ref list) = mf.names {
            if !name_lists.contains_key(list) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' uses unknown name list '{list}'"
                )));
            }
        }
        if let Some(ref set) = mf.picture {
            if !picture_sets.contains_key(set) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' uses unknown picture set '{set}'"
                )));
            }
        }
    }
    if members.layouts.is_empty() {
        return Err(ProfileLoadError(format!(
            "table '{tid}' members must declare at least one layout"
        )));
    }
    let mut seen_flags = BTreeSet::new();
    for layout in &members.layouts {
        if layout.flags_value & !members.valid_flags_mask != 0
            || !seen_flags.insert(layout.flags_value)
        {
            return Err(ProfileLoadError(format!(
                "table '{tid}' invalid or duplicate member layout flags_value {}",
                layout.flags_value
            )));
        }
        if layout.stride == 0 {
            return Err(ProfileLoadError(format!(
                "table '{tid}' member layout {} has zero stride",
                layout.flags_value
            )));
        }
        let mut ranges: Vec<(usize, usize)> = Vec::with_capacity(layout.fields.len());
        for (name, &offset) in &layout.fields {
            let Some(mf) = field_map.get(name.as_str()) else {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' member layout {} references unknown field '{name}'",
                    layout.flags_value
                )));
            };
            if offset
                .checked_add(mf.length)
                .is_none_or(|end| end > layout.stride)
            {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' member field '{name}' offset exceeds layout stride {}",
                    layout.stride
                )));
            }
            if !mf.readonly {
                ranges.push(bit_range_for(offset, mf.length, mf.bits));
            }
        }
        ranges.sort_unstable();
        for pair in ranges.windows(2) {
            if let [a, b] = pair {
                if a.1 > b.0 {
                    return Err(ProfileLoadError(format!(
                        "table '{tid}' member layout {} has overlapping fields",
                        layout.flags_value
                    )));
                }
            }
        }
    }
    for flags_val in 0..=u8::MAX {
        if flags_val & !members.valid_flags_mask == 0 && !seen_flags.contains(&flags_val) {
            return Err(ProfileLoadError(format!(
                "table '{tid}' missing member layout for flags_value {flags_val}"
            )));
        }
    }
    for name in members
        .outcome_title
        .iter()
        .chain(&members.outcome_picture)
        .chain(members.outcome_primary.iter().map(|p| &p.field))
    {
        if !field_map.contains_key(name.as_str()) {
            return Err(ProfileLoadError(format!(
                "table '{tid}' member outcome references unknown field '{name}'"
            )));
        }
    }
    for slot in 0..members.max_count {
        for mf in &members.fields {
            let full = members.field_name(slot, &mf.name);
            if base_names.contains(full.as_str()) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' base field collides with generated member field '{full}'"
                )));
            }
        }
    }
    Ok(())
}

pub(crate) fn resolve_members<'a>(
    rom: &[u8],
    rec: &[u8],
    table: &TableDescriptor,
    members: &'a MembersConfig,
    rec_start: usize,
) -> Result<ResolvedMembers<'a>, AdapterError> {
    let ptr_f = find_field(table, &members.ptr_field)?;
    let size_f = find_field(table, &members.size_field)?;
    let flags_f = find_field(table, &members.flags_field)?;

    let FieldValue::Pointer(ptr) = read_profile_field(rec, ptr_f, rom.len(), rec_start)? else {
        return Err(AdapterError::CodecError(format!(
            "{} type mismatch",
            members.ptr_field
        )));
    };
    let FieldValue::U8(size) = read_profile_field(rec, size_f, rom.len(), rec_start)? else {
        return Err(AdapterError::CodecError(format!(
            "{} type mismatch",
            members.size_field
        )));
    };
    let FieldValue::U8(flags) = read_profile_field(rec, flags_f, rom.len(), rec_start)? else {
        return Err(AdapterError::CodecError(format!(
            "{} type mismatch",
            members.flags_field
        )));
    };

    if flags & !members.valid_flags_mask != 0 {
        return Err(AdapterError::CodecError(format!(
            "unexpected {} 0x{flags:02X}",
            members.flags_field
        )));
    }
    let layout = members.layout_for(flags).ok_or_else(|| {
        AdapterError::CodecError(format!("missing member layout for flags 0x{flags:02X}"))
    })?;
    if size == 0 && ptr == 0 {
        return Ok(ResolvedMembers {
            ptr,
            flags,
            offset: 0,
            size: 0,
            layout,
        });
    }
    if size > members.max_count {
        return Err(AdapterError::ConstraintViolation {
            field: members.size_field.clone(),
            message: format!(
                "{} {size} exceeds max {}",
                members.size_field, members.max_count
            ),
        });
    }
    let offset = gba_ptr_to_offset(ptr, rom.len())?;
    let total_bytes =
        usize::from(size)
            .checked_mul(layout.stride)
            .ok_or(AdapterError::OutOfBounds {
                offset,
                len: layout.stride,
                rom_len: rom.len(),
            })?;
    let end = offset
        .checked_add(total_bytes)
        .ok_or(AdapterError::OutOfBounds {
            offset,
            len: total_bytes,
            rom_len: rom.len(),
        })?;
    if end > rom.len() {
        return Err(AdapterError::OutOfBounds {
            offset,
            len: total_bytes,
            rom_len: rom.len(),
        });
    }
    Ok(ResolvedMembers {
        ptr,
        flags,
        offset,
        size,
        layout,
    })
}

pub(crate) fn build_member_fields(members: &MembersConfig) -> Vec<FieldDescriptor> {
    let mut fields = Vec::with_capacity(usize::from(members.max_count) * members.fields.len());
    let group = Some(members.group_name().to_owned());
    for slot in 0..members.max_count {
        let slot_num = (usize::from(slot) + 1).to_string();
        for mf in &members.fields {
            fields.push(FieldDescriptor {
                name: members.field_name(slot, &mf.name),
                label: mf.label.replace("{slot}", &slot_num),
                field_type: field_type_for(mf.kind, mf.length),
                constraints: FieldConstraints {
                    min: mf.min,
                    max: field_max_for(mf.bits, mf.max),
                    readonly: mf.readonly,
                },
                display: FieldDisplay {
                    short_label: mf.short_label.clone(),
                    group: group.clone(),
                    member: Some(slot),
                    member_group: mf.member_group.clone(),
                    names: mf.names.clone(),
                    picture: mf.picture.clone(),
                    link_schema: mf.link_schema.clone(),
                    technical: mf.technical,
                },
            });
        }
    }
    fields
}

pub(crate) fn build_member_schema(members: &MembersConfig) -> MemberSchema {
    MemberSchema {
        label: members.label.clone(),
        item_label: members.item_label.clone(),
        min_count: members.min_count,
        max_count: members.max_count,
        count_field: Some(members.size_field.clone()),
        order_field: None,
        new_slot_sentinel: None,
        groups: members.groups.clone(),
        can_add: false,
        can_remove: false,
        can_reorder: false,
        resize_reason: None,
    }
}
