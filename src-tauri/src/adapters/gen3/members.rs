use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::adapters::gba_platform::{AllocationSession, FreeSpaceRange, DEFAULT_FREE_SPACE_ALIGN};
use crate::adapters::gen3::field_codec::{
    validate_writable_overlaps, FieldSpecRef, ProfileBitFlag,
};
use crate::adapters::gen3::names::NameListConfig;
use crate::adapters::gen3::pictures::PictureSetConfig;
use crate::adapters::gen3_engine::{
    find_field, gba_ptr_to_offset, read_profile_field, record_span, ProfileFieldKind,
    ProfileLoadError, TableDescriptor,
};
use crate::sdk::{
    AdapterError, EnableStorageAction, FieldAvailability, FieldConstraints, FieldDescriptor,
    FieldDisplay, FieldType, FieldValue, ListFieldSpec, MemberCapabilities, MemberSchema,
};

pub(crate) const NEW_SLOT_SENTINEL: u8 = 255;
pub(crate) const SHARED_COPY_NO_FREE_SPACE: &str =
    "Not enough free space left in this game file to copy this shared group.";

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
    #[serde(default)]
    pub size_field: Option<String>,
    #[serde(default)]
    pub flags_field: Option<String>,
    #[serde(default)]
    pub terminator_u16: Option<u16>,
    #[serde(default = "default_min_count")]
    pub min_count: u8,
    pub max_count: u8,
    #[serde(default)]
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
    #[serde(default)]
    pub upgrades: Vec<MemberLayoutUpgrade>,
}

/// How newly enabled member fields are initialized on untouched slots during an upgrade.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpgradeDefaultFill {
    #[default]
    Zero,
    DefaultMoves,
}

/// Declarative monotonic Bool field that turns on a bit in `flags_field` to upgrade layouts.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemberLayoutUpgrade {
    pub field: String,
    pub label: String,
    pub action_label: String,
    pub bit: u8,
    pub enables: Vec<String>,
    #[serde(default)]
    pub default_fill: UpgradeDefaultFill,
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

/// How a member field absent from a record's active layout is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MissingState {
    CanBeStored,
    NotStored,
}

/// One typed field stored inside each member slot.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemberField {
    pub name: String,
    pub label: String,
    pub kind: ProfileFieldKind,
    #[serde(default)]
    pub length: usize,
    /// First bit and width, for a value stored in part of an 8-, 16-, or 32-bit word.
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
    #[serde(default)]
    pub raw_max: Option<u32>,
    #[serde(default)]
    pub display_max: Option<u32>,
    #[serde(default)]
    pub flags: Vec<ProfileBitFlag>,
    #[serde(default)]
    pub min_selected: Option<u8>,
    #[serde(default)]
    pub max_selected: Option<u8>,
    #[serde(default)]
    pub item_kind: Option<ProfileFieldKind>,
    #[serde(default)]
    pub item_length: Option<usize>,
    #[serde(default)]
    pub min_len: Option<usize>,
    #[serde(default)]
    pub max_len: Option<usize>,
    #[serde(default)]
    pub item_min: Option<i64>,
    #[serde(default)]
    pub item_max: Option<i64>,
    #[serde(default)]
    pub empty_value: Option<i64>,
    #[serde(default)]
    pub gapless: bool,
    #[serde(default)]
    pub unique: bool,
    #[serde(default)]
    pub missing_state: Option<MissingState>,
    #[serde(default)]
    pub missing_reason: Option<String>,
}

impl MemberField {
    pub(crate) fn spec(&self) -> FieldSpecRef<'_> {
        FieldSpecRef {
            name: &self.name,
            kind: self.kind,
            length: self.length,
            bits: self.bits,
            min: self.min,
            max: self.max,
            readonly: self.readonly,
            raw_max: self.raw_max,
            display_max: self.display_max,
            flags: &self.flags,
            min_selected: self.min_selected,
            max_selected: self.max_selected,
            item_kind: self.item_kind,
            item_length: self.item_length,
            min_len: self.min_len,
            max_len: self.max_len,
            item_min: self.item_min,
            item_max: self.item_max,
            empty_value: self.empty_value,
            gapless: self.gapless,
            unique: self.unique,
        }
    }

    pub(crate) fn effective_length(&self) -> usize {
        self.spec().effective_length().unwrap_or(self.length)
    }

    pub(crate) fn missing_reason_text(&self) -> String {
        self.missing_reason
            .clone()
            .unwrap_or_else(|| "This layout does not store this value yet.".into())
    }

    pub(crate) fn missing_availability(&self) -> FieldAvailability {
        let reason = self.missing_reason_text();
        match self.missing_state.unwrap_or(MissingState::CanBeStored) {
            MissingState::CanBeStored => FieldAvailability::CanBeStored {
                reason,
                enable_action: None,
            },
            MissingState::NotStored => FieldAvailability::NotStored { reason },
        }
    }
}

pub(crate) struct ResolvedMembers<'a> {
    pub(crate) ptr: u32,
    pub(crate) flags: u8,
    pub(crate) offset: usize,
    pub(crate) size: u8,
    pub(crate) layout: &'a MemberLayout,
}

impl ResolvedMembers<'_> {
    /// Byte span occupied by members plus the optional 2-byte sentinel terminator.
    pub(crate) fn total_bytes(&self, members: &MembersConfig) -> Option<usize> {
        let entries = usize::from(self.size).checked_mul(self.layout.stride)?;
        if members.terminator_u16.is_some() {
            entries.checked_add(2)
        } else {
            Some(entries)
        }
    }
}

impl MembersConfig {
    pub(crate) fn field_name(&self, slot: u8, field: &str) -> String {
        format!("{}_{slot}_{field}", self.prefix)
    }

    pub(crate) fn order_field_name(&self) -> String {
        format!("{}_order", self.prefix)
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn validate_members(
    tid: &str,
    table: &TableDescriptor,
    members: &MembersConfig,
    base_names: &BTreeSet<&str>,
    name_lists: &BTreeMap<String, NameListConfig>,
    picture_sets: &BTreeMap<String, PictureSetConfig>,
    valid_schemas: &BTreeSet<&str>,
    rom_size: usize,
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
    let is_readonly = |name: &str| table.fields.iter().any(|f| f.name == name && f.readonly);
    if !has_kind(&members.ptr_field, ProfileFieldKind::GbaPtr) || !is_readonly(&members.ptr_field) {
        return Err(ProfileLoadError(format!(
            "table '{tid}' members ptr_field must be a readonly gba_ptr"
        )));
    }
    if members.terminator_u16.is_some() {
        if members.size_field.is_some() || members.flags_field.is_some() {
            return Err(ProfileLoadError(format!(
                "table '{tid}' sentinel-terminated members cannot set size_field or flags_field"
            )));
        }
        if members.valid_flags_mask != 0
            || !members.upgrades.is_empty()
            || members.layouts.len() != 1
            || members.layouts[0].flags_value != 0
            || members.layouts[0].stride != 2
        {
            return Err(ProfileLoadError(format!(
                "table '{tid}' sentinel-terminated members require one 2-byte layout with flags_value 0 and no upgrades"
            )));
        }
        if members.max_count == 0 || members.min_count > members.max_count {
            return Err(ProfileLoadError(format!(
                "table '{tid}' invalid member count bounds"
            )));
        }
    } else {
        let (Some(size_field), Some(flags_field)) = (
            members.size_field.as_deref(),
            members.flags_field.as_deref(),
        ) else {
            return Err(ProfileLoadError(format!(
                "table '{tid}' members require size_field and flags_field unless terminator_u16 is set"
            )));
        };
        if !has_kind(size_field, ProfileFieldKind::U8)
            || !has_kind(flags_field, ProfileFieldKind::U8)
        {
            return Err(ProfileLoadError(format!(
                "table '{tid}' members references missing/mismatched control fields"
            )));
        }
        if !is_readonly(flags_field) {
            return Err(ProfileLoadError(format!(
                "table '{tid}' members ptr_field and flags_field must be readonly"
            )));
        }
        if members.min_count == 0 || members.max_count == 0 || members.min_count > members.max_count
        {
            return Err(ProfileLoadError(format!(
                "table '{tid}' invalid member count bounds"
            )));
        }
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
    let mut field_map: BTreeMap<&str, (&MemberField, usize)> = BTreeMap::new();
    let member_ctx = format!("table '{tid}' member");
    for mf in &members.fields {
        if mf.name.trim().is_empty() || field_map.contains_key(mf.name.as_str()) {
            return Err(ProfileLoadError(format!(
                "table '{tid}' invalid or duplicate member field '{}'",
                mf.name
            )));
        }
        let byte_len = mf.spec().validate(&member_ctx)?;
        field_map.insert(mf.name.as_str(), (mf, byte_len));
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
        if let Some(ref link) = mf.link_schema {
            if link.trim().is_empty() || !valid_schemas.contains(link.as_str()) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' member field '{}' uses unknown link_schema '{link}'",
                    mf.name
                )));
            }
        }
        if let Some(ref reason) = mf.missing_reason {
            if reason.trim().is_empty() {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' member field '{}' has blank missing_reason",
                    mf.name
                )));
            }
        }
        if mf.missing_state == Some(MissingState::NotStored) && mf.missing_reason.is_none() {
            return Err(ProfileLoadError(format!(
                "table '{tid}' not_stored member field '{}' requires missing_reason",
                mf.name
            )));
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
        let max_total = usize::from(members.max_count)
            .checked_mul(layout.stride)
            .and_then(|bytes| {
                if members.terminator_u16.is_some() {
                    bytes.checked_add(2)
                } else {
                    Some(bytes)
                }
            });
        if layout.stride == 0
            || layout.stride > rom_size
            || max_total.is_none_or(|total| total > rom_size)
        {
            return Err(ProfileLoadError(format!(
                "table '{tid}' member layout {} has invalid stride {}",
                layout.flags_value, layout.stride
            )));
        }
        let mut ranges: Vec<(usize, usize)> = Vec::with_capacity(layout.fields.len());
        let mut plain_spans: Vec<(usize, usize)> = Vec::new();
        let mut packed_spans: Vec<(usize, usize)> = Vec::new();
        for (name, &offset) in &layout.fields {
            let Some(&(mf, byte_len)) = field_map.get(name.as_str()) else {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' member layout {} references unknown field '{name}'",
                    layout.flags_value
                )));
            };
            if mf.missing_state == Some(MissingState::NotStored) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' member layout {} cannot place not_stored field '{name}'",
                    layout.flags_value
                )));
            }
            let Some(end) = offset
                .checked_add(byte_len)
                .filter(|&end| end <= layout.stride)
            else {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' member field '{name}' offset exceeds layout stride {}",
                    layout.stride
                )));
            };
            if !mf.readonly {
                let spec = mf.spec();
                ranges.extend(spec.bit_ranges(offset));
                if spec.uses_packed_word() {
                    packed_spans.push((offset, end));
                } else {
                    plain_spans.push((offset, end));
                }
            }
        }
        validate_writable_overlaps(
            &format!("table '{tid}' member layout {}", layout.flags_value),
            &mut ranges,
            &plain_spans,
            &packed_spans,
        )?;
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
    let order_name = members.order_field_name();
    if base_names.contains(order_name.as_str())
        || parse_member_field_name(members, &order_name).is_some()
    {
        return Err(ProfileLoadError(format!(
            "table '{tid}' field collides with generated member order field '{order_name}'"
        )));
    }
    let mut seen_upgrade_fields = BTreeSet::new();
    let mut seen_upgrade_bits = BTreeSet::new();
    for up in &members.upgrades {
        if up.field.trim().is_empty()
            || up.field != up.field.trim()
            || up.label.trim().is_empty()
            || up.action_label.trim().is_empty()
        {
            return Err(ProfileLoadError(format!(
                "table '{tid}' member upgrade field, label, and action_label must be non-empty"
            )));
        }
        if !seen_upgrade_fields.insert(up.field.as_str())
            || base_names.contains(up.field.as_str())
            || up.field == order_name
            || parse_member_field_name(members, &up.field).is_some()
        {
            return Err(ProfileLoadError(format!(
                "table '{tid}' duplicate or colliding member upgrade field '{}'",
                up.field
            )));
        }
        if up.bit >= 8
            || ((1u8 << up.bit) & members.valid_flags_mask) == 0
            || !seen_upgrade_bits.insert(up.bit)
        {
            return Err(ProfileLoadError(format!(
                "table '{tid}' member upgrade '{}' uses invalid or duplicate bit {}",
                up.field, up.bit
            )));
        }
        if up.enables.is_empty() {
            return Err(ProfileLoadError(format!(
                "table '{tid}' member upgrade '{}' must enable at least one member field",
                up.field
            )));
        }
        let bit_mask = 1u8 << up.bit;
        for name in &up.enables {
            let Some(&(mf, _)) = field_map.get(name.as_str()) else {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' member upgrade '{}' references unknown field '{name}'",
                    up.field
                )));
            };
            if mf.missing_state == Some(MissingState::NotStored) {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' member upgrade '{}' cannot enable not_stored field '{name}'",
                    up.field
                )));
            }
        }
        for layout in &members.layouts {
            if (layout.flags_value & bit_mask) != 0 {
                continue;
            }
            let target_flags = layout.flags_value | bit_mask;
            let Some(target) = members.layout_for(target_flags) else {
                return Err(ProfileLoadError(format!(
                    "table '{tid}' member upgrade '{}' missing target layout {target_flags}",
                    up.field
                )));
            };
            for name in &up.enables {
                if layout.fields.contains_key(name) || !target.fields.contains_key(name) {
                    return Err(ProfileLoadError(format!(
                        "table '{tid}' member upgrade '{}' field '{name}' does not transition from layout {} to {target_flags}",
                        up.field, layout.flags_value
                    )));
                }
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
    let FieldValue::Pointer(ptr) = read_profile_field(rec, ptr_f, rom.len(), rec_start)? else {
        return Err(AdapterError::CodecError(format!(
            "{} type mismatch",
            members.ptr_field
        )));
    };
    if let Some(terminator) = members.terminator_u16 {
        let layout = members
            .layout_for(0)
            .ok_or_else(|| AdapterError::CodecError("missing sentinel member layout".into()))?;
        if ptr == 0 {
            return Err(AdapterError::CodecError(format!(
                "null {} pointer",
                members.ptr_field
            )));
        }
        let offset = gba_ptr_to_offset(ptr, rom.len())?;
        if !offset.is_multiple_of(2) {
            return Err(AdapterError::CodecError(format!(
                "unaligned {} offset 0x{offset:X}",
                members.ptr_field
            )));
        }
        for slot in 0..=usize::from(members.max_count) {
            let pos =
                offset
                    .checked_add(slot.saturating_mul(2))
                    .ok_or(AdapterError::OutOfBounds {
                        offset,
                        len: 2,
                        rom_len: rom.len(),
                    })?;
            let end = pos.checked_add(2).ok_or(AdapterError::OutOfBounds {
                offset: pos,
                len: 2,
                rom_len: rom.len(),
            })?;
            let slice = rom.get(pos..end).ok_or(AdapterError::OutOfBounds {
                offset: pos,
                len: 2,
                rom_len: rom.len(),
            })?;
            let word = u16::from_le_bytes([slice[0], slice[1]]);
            if word == terminator {
                let size = slot as u8;
                if size < members.min_count {
                    return Err(AdapterError::ConstraintViolation {
                        field: members.order_field_name(),
                        message: format!("must have at least {}", members.min_count),
                    });
                }
                return Ok(ResolvedMembers {
                    ptr,
                    flags: 0,
                    offset,
                    size,
                    layout,
                });
            }
        }
        return Err(AdapterError::CodecError(format!(
            "missing terminator before max_count {}",
            members.max_count
        )));
    }
    let size_name = members
        .size_field
        .as_deref()
        .ok_or_else(|| AdapterError::CodecError("missing size_field".into()))?;
    let flags_name = members
        .flags_field
        .as_deref()
        .ok_or_else(|| AdapterError::CodecError("missing flags_field".into()))?;
    let size_f = find_field(table, size_name)?;
    let flags_f = find_field(table, flags_name)?;

    let FieldValue::U8(size) = read_profile_field(rec, size_f, rom.len(), rec_start)? else {
        return Err(AdapterError::CodecError(format!(
            "{size_name} type mismatch"
        )));
    };
    let FieldValue::U8(flags) = read_profile_field(rec, flags_f, rom.len(), rec_start)? else {
        return Err(AdapterError::CodecError(format!(
            "{flags_name} type mismatch"
        )));
    };

    if flags & !members.valid_flags_mask != 0 {
        return Err(AdapterError::CodecError(format!(
            "unexpected {flags_name} 0x{flags:02X}"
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
            field: size_name.to_owned(),
            message: format!("{size_name} {size} exceeds max {}", members.max_count),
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

pub(crate) fn build_member_fields(
    members: &MembersConfig,
    has_free_space: bool,
) -> Vec<FieldDescriptor> {
    let extra = usize::from(has_free_space);
    let cap =
        usize::from(members.max_count) * members.fields.len() + members.upgrades.len() + extra;
    let mut fields = Vec::with_capacity(cap);
    let group = Some(members.group_name().to_owned());
    if has_free_space {
        fields.push(FieldDescriptor {
            name: members.order_field_name(),
            label: format!("{} order", members.label),
            field_type: FieldType::List(ListFieldSpec {
                item_type: Box::new(FieldType::U8),
                item_constraints: FieldConstraints {
                    min: Some(0),
                    max: Some(i64::from(u8::MAX)),
                    readonly: false,
                },
                min_len: usize::from(members.min_count),
                max_len: usize::from(members.max_count),
                empty_value: None,
                gapless: false,
                unique: false,
            }),
            constraints: FieldConstraints {
                min: None,
                max: None,
                readonly: false,
            },
            display: FieldDisplay {
                short_label: Some("Order".into()),
                group: group.clone(),
                member: None,
                member_group: None,
                names: None,
                picture: None,
                link_schema: None,
                technical: true,
            },
        });
    }
    for upgrade in &members.upgrades {
        fields.push(FieldDescriptor {
            name: upgrade.field.clone(),
            label: upgrade.label.clone(),
            field_type: FieldType::Bool,
            constraints: FieldConstraints {
                min: None,
                max: None,
                readonly: false,
            },
            display: FieldDisplay {
                short_label: None,
                group: group.clone(),
                member: None,
                member_group: None,
                names: None,
                picture: None,
                link_schema: None,
                technical: true,
            },
        });
    }
    for slot in 0..members.max_count {
        let slot_num = (usize::from(slot) + 1).to_string();
        for mf in &members.fields {
            let spec = mf.spec();
            fields.push(FieldDescriptor {
                name: members.field_name(slot, &mf.name),
                label: mf.label.replace("{slot}", &slot_num),
                field_type: spec.field_type(),
                constraints: FieldConstraints {
                    min: spec.field_min(),
                    max: spec.field_max(),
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

/// Counts non-empty references to each member pointer in `table`.
pub(crate) fn count_member_ptrs(
    rom: &[u8],
    schema_id: &str,
    table: &TableDescriptor,
    members: &MembersConfig,
    counts: &mut BTreeMap<u32, usize>,
) {
    let Ok(ptr_f) = find_field(table, &members.ptr_field) else {
        return;
    };
    let size_f = members
        .size_field
        .as_deref()
        .and_then(|name| find_field(table, name).ok());
    if members.size_field.is_some() && size_f.is_none() {
        return;
    }
    for idx in 0..table.count {
        let Ok((start, end)) = record_span(rom.len(), table, schema_id, idx) else {
            continue;
        };
        let Some(rec) = rom.get(start..end) else {
            continue;
        };
        if let Some(size_f) = size_f {
            let Ok(FieldValue::U8(size)) = read_profile_field(rec, size_f, rom.len(), start) else {
                continue;
            };
            if size == 0 {
                continue;
            }
        }
        let Ok(FieldValue::Pointer(ptr)) = read_profile_field(rec, ptr_f, rom.len(), start) else {
            continue;
        };
        if ptr != 0 {
            *counts.entry(ptr).or_insert(0) += 1;
        }
    }
}

fn upgrade_impact(
    members: &MembersConfig,
    upgrade: &MemberLayoutUpgrade,
    needs_repoint: bool,
    is_shared: bool,
) -> String {
    let group = members.label.to_lowercase();
    let item = members.item_label.to_lowercase();
    let fill = match upgrade.default_fill {
        UpgradeDefaultFill::Zero => format!("leaves other {item}s empty"),
        UpgradeDefaultFill::DefaultMoves => {
            format!("fills untouched {item}s with default moves")
        }
    };
    if !needs_repoint {
        format!("Upgrades this {group} layout in place and {fill}.")
    } else if is_shared {
        format!(
            "Copies only this {group} into free space (other records sharing it stay unchanged) and {fill}."
        )
    } else {
        format!("Moves this {group} into free space and {fill}.")
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn member_availability(
    rom: &[u8],
    rec: &[u8],
    table: &TableDescriptor,
    members: &MembersConfig,
    rec_start: usize,
    free_space: &[FreeSpaceRange],
    session: Option<&AllocationSession<'_>>,
    ptr_counts: &BTreeMap<u32, usize>,
) -> BTreeMap<String, FieldAvailability> {
    let Ok(info) = resolve_members(rom, rec, table, members, rec_start) else {
        return BTreeMap::new();
    };
    if info.size == 0 {
        return BTreeMap::new();
    }
    let is_shared = ptr_counts.get(&info.ptr).copied().unwrap_or(0) > 1;
    let mut out = BTreeMap::new();
    for slot in 0..info.size {
        for mf in &members.fields {
            if info.layout.fields.contains_key(&mf.name) {
                continue;
            }
            if mf.missing_state == Some(MissingState::NotStored) {
                out.insert(
                    members.field_name(slot, &mf.name),
                    mf.missing_availability(),
                );
                continue;
            }
            let upgrade = members.upgrades.iter().find(|u| {
                (info.flags & (1u8 << u.bit)) == 0 && u.enables.iter().any(|e| e == &mf.name)
            });
            let availability = match upgrade {
                None => mf.missing_availability(),
                Some(up) => {
                    let target_flags = info.flags | (1u8 << up.bit);
                    match members.layout_for(target_flags) {
                        None => mf.missing_availability(),
                        Some(target) => {
                            let needs_repoint = is_shared || target.stride > info.layout.stride;
                            let base_reason = mf.missing_reason_text();
                            if !needs_repoint {
                                FieldAvailability::CanBeStored {
                                    reason: base_reason,
                                    enable_action: Some(EnableStorageAction {
                                        label: up.action_label.clone(),
                                        impact: upgrade_impact(members, up, false, false),
                                        field: up.field.clone(),
                                        value: FieldValue::Bool(true),
                                    }),
                                }
                            } else if free_space.is_empty() {
                                FieldAvailability::CanBeStored {
                                    reason: format!(
                                        "{base_reason} No free space is declared in this profile."
                                    ),
                                    enable_action: None,
                                }
                            } else {
                                let needed = usize::from(info.size).checked_mul(target.stride);
                                let can_fit = session.as_ref().is_some_and(|s| {
                                    needed.is_some_and(|n| {
                                        s.can_allocate(n, DEFAULT_FREE_SPACE_ALIGN)
                                    })
                                });
                                if can_fit {
                                    FieldAvailability::CanBeStored {
                                        reason: base_reason,
                                        enable_action: Some(EnableStorageAction {
                                            label: up.action_label.clone(),
                                            impact: upgrade_impact(members, up, true, is_shared),
                                            field: up.field.clone(),
                                            value: FieldValue::Bool(true),
                                        }),
                                    }
                                } else {
                                    let reason = if session.is_none() {
                                        base_reason
                                    } else {
                                        let blocked = session.and_then(|s| s.blocked());
                                        let why = blocked.unwrap_or(
                                            "Not enough free space left in this game file",
                                        );
                                        format!("{base_reason} {why}.")
                                    };
                                    FieldAvailability::CanBeStored {
                                        reason,
                                        enable_action: None,
                                    }
                                }
                            }
                        }
                    }
                }
            };
            out.insert(members.field_name(slot, &mf.name), availability);
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn member_capabilities(
    rom: &[u8],
    rec: &[u8],
    table: &TableDescriptor,
    members: &MembersConfig,
    rec_start: usize,
    free_space: &[FreeSpaceRange],
    session: Option<&AllocationSession<'_>>,
    ptr_counts: &BTreeMap<u32, usize>,
) -> Option<MemberCapabilities> {
    if free_space.is_empty() {
        return None;
    }
    let session = session?;
    let info = resolve_members(rom, rec, table, members, rec_start).ok()?;
    if info.size == 0 && members.terminator_u16.is_none() {
        return None;
    }
    let is_shared = ptr_counts.get(&info.ptr).copied().unwrap_or(0) > 1;
    if !is_shared {
        return None;
    }
    let orig_bytes = info.total_bytes(members)?;
    if session.can_allocate(orig_bytes, DEFAULT_FREE_SPACE_ALIGN) {
        return None;
    }
    Some(MemberCapabilities {
        can_add: false,
        can_remove: false,
        can_reorder: false,
        resize_reason: Some(
            session
                .blocked()
                .unwrap_or(SHARED_COPY_NO_FREE_SPACE)
                .into(),
        ),
    })
}

pub(crate) fn build_member_schema(members: &MembersConfig, has_free_space: bool) -> MemberSchema {
    MemberSchema {
        label: members.label.clone(),
        item_label: members.item_label.clone(),
        min_count: members.min_count,
        max_count: members.max_count,
        count_field: members.size_field.clone(),
        order_field: has_free_space.then(|| members.order_field_name()),
        new_slot_sentinel: has_free_space.then_some(NEW_SLOT_SENTINEL),
        groups: members.groups.clone(),
        can_add: has_free_space,
        can_remove: has_free_space,
        can_reorder: has_free_space,
        resize_reason: None,
    }
}
