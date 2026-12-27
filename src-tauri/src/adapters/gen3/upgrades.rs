use std::collections::BTreeMap;

use crate::adapters::gba_platform::{
    repoint_table, AllocationSession, FreeSpaceError, DEFAULT_FREE_SPACE_ALIGN,
};
use crate::adapters::gen3::derived::{compute_default_moves, declared_name_count, LearnsetsReader};
use crate::adapters::gen3::members::{
    MemberField, MemberLayout, MemberLayoutUpgrade, MembersConfig, ResolvedMembers,
    UpgradeDefaultFill,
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

/// Builds the full upgraded member buffer with raw field preservation, default fills, and edits.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_upgraded_member_buffer(
    rom: &[u8],
    table: &TableDescriptor,
    members: &MembersConfig,
    orig: &ResolvedMembers<'_>,
    new_layout: &MemberLayout,
    effective_size: u8,
    newly_enabled: &[&MemberLayoutUpgrade],
    member_edits: &[(&str, u8, &MemberField, &FieldValue)],
    name_lists: &BTreeMap<String, NameListConfig>,
) -> Result<Vec<u8>, AdapterError> {
    let total_bytes = usize::from(effective_size)
        .checked_mul(new_layout.stride)
        .ok_or(AdapterError::OutOfBounds {
            offset: orig.offset,
            len: new_layout.stride,
            rom_len: rom.len(),
        })?;
    let mut new_buf = vec![0u8; total_bytes];

    // Step 1: Copy all fields present in both layouts as raw bytes (preserves raw IVs > 255).
    for slot in 0..effective_size {
        let old_start = usize::from(slot)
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
        let new_start =
            usize::from(slot)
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
            dst.copy_from_slice(src);
        }
    }

    // Step 2: Apply explicit edits for fields already in `orig.layout` before computing default fills.
    apply_member_edits_subset(
        &mut new_buf,
        members,
        new_layout,
        effective_size,
        member_edits,
        |mf| orig.layout.fields.contains_key(&mf.name),
    )?;

    // Step 3: Fill newly enabled fields (derived default moves for DefaultMoves; zero already set).
    fill_newly_enabled_defaults(
        rom,
        table,
        members,
        new_layout,
        effective_size,
        newly_enabled,
        name_lists,
        &mut new_buf,
    )?;

    // Step 4: Apply explicit edits for newly enabled fields on top of default fills.
    apply_member_edits_subset(
        &mut new_buf,
        members,
        new_layout,
        effective_size,
        member_edits,
        |mf| !orig.layout.fields.contains_key(&mf.name),
    )?;

    Ok(new_buf)
}

fn apply_member_edits_subset(
    buf: &mut [u8],
    members: &MembersConfig,
    layout: &MemberLayout,
    effective_size: u8,
    member_edits: &[(&str, u8, &MemberField, &FieldValue)],
    include: impl Fn(&MemberField) -> bool,
) -> Result<(), AdapterError> {
    let mut packed: BTreeMap<usize, (&str, u8)> = BTreeMap::new();
    for &(field_name, slot, mf, value) in member_edits {
        if !include(mf) {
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

#[allow(clippy::too_many_arguments)]
fn fill_newly_enabled_defaults(
    rom: &[u8],
    table: &TableDescriptor,
    members: &MembersConfig,
    new_layout: &MemberLayout,
    effective_size: u8,
    newly_enabled: &[&MemberLayoutUpgrade],
    name_lists: &BTreeMap<String, NameListConfig>,
    new_buf: &mut [u8],
) -> Result<(), AdapterError> {
    let needs_default_moves = newly_enabled
        .iter()
        .any(|u| u.default_fill == UpgradeDefaultFill::DefaultMoves);
    if !needs_default_moves {
        return Ok(());
    }
    let Some(derived) = table.derived.as_ref() else {
        return Ok(());
    };
    let Some(learnsets) = LearnsetsReader::open(
        rom,
        &derived.learnsets,
        declared_name_count(name_lists, &derived.move_names),
    ) else {
        return Ok(());
    };
    let (Some(species_mf), Some(&species_rel)) = (
        members
            .fields
            .iter()
            .find(|f| f.name == derived.species_field),
        new_layout.fields.get(&derived.species_field),
    ) else {
        return Ok(());
    };
    let (Some(level_mf), Some(&level_rel)) = (
        members
            .fields
            .iter()
            .find(|f| f.name == derived.level_field),
        new_layout.fields.get(&derived.level_field),
    ) else {
        return Ok(());
    };

    for slot in 0..effective_size {
        let entry_start =
            usize::from(slot)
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
        let (species, level) = {
            let entry = new_buf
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
                    FieldValue::U16(v) => v,
                    FieldValue::U8(v) => u16::from(v),
                    _ => continue,
                };
            let level = match level_mf
                .spec()
                .read(entry, level_rel, new_buf.len(), entry_start)?
            {
                FieldValue::U8(v) => v,
                _ => continue,
            };
            (species, level)
        };
        let Some(entries) = learnsets.entries(species) else {
            continue;
        };
        let move_ids = compute_default_moves(&entries, level);
        for up in newly_enabled {
            if up.default_fill != UpgradeDefaultFill::DefaultMoves {
                continue;
            }
            for enabled_name in &up.enables {
                let Some(mf) = members.fields.iter().find(|f| f.name == *enabled_name) else {
                    continue;
                };
                if mf.kind != ProfileFieldKind::List {
                    continue;
                }
                let Some(&rel_off) = new_layout.fields.get(enabled_name) else {
                    continue;
                };
                let max_len = mf.max_len.unwrap_or(0);
                let item_len = mf.item_length.unwrap_or(2);
                let base_off = entry_start.saturating_add(rel_off);
                for (i, &move_id) in move_ids.iter().take(max_len).enumerate() {
                    let item_off = base_off.saturating_add(i.saturating_mul(item_len));
                    let Some(dst) = item_off
                        .checked_add(item_len)
                        .and_then(|end| new_buf.get_mut(item_off..end))
                    else {
                        break;
                    };
                    match item_len {
                        2 => dst.copy_from_slice(&move_id.to_le_bytes()),
                        1 => dst.copy_from_slice(&[(move_id & 0xFF) as u8]),
                        _ => {}
                    }
                }
            }
        }
    }
    Ok(())
}

/// Emits atomic in-place or repointed patches for an upgraded member buffer.
#[allow(clippy::too_many_arguments)]
pub(crate) fn finalize_member_upgrade(
    rom: &[u8],
    rec_start: usize,
    table: &TableDescriptor,
    members: &MembersConfig,
    orig: &ResolvedMembers<'_>,
    new_flags: u8,
    new_layout: &MemberLayout,
    new_buf: Vec<u8>,
    blamed_field: &str,
    ptr_is_shared: bool,
    session: Option<&mut AllocationSession<'_>>,
    check_sig: impl Fn(&str, usize, &[u8]) -> Result<(), AdapterError>,
    patches: &mut Vec<BytePatch>,
) -> Result<(), AdapterError> {
    let flags_f = find_field(table, &members.flags_field)?;
    let flags_offset = rec_start
        .checked_add(flags_f.offset)
        .ok_or(AdapterError::OutOfBounds {
            offset: rec_start,
            len: 1,
            rom_len: rom.len(),
        })?;
    check_sig(blamed_field, flags_offset, &[new_flags])?;

    let needs_repoint = ptr_is_shared || new_layout.stride > orig.layout.stride;
    if !needs_repoint {
        let orig_bytes = usize::from(orig.size).saturating_mul(orig.layout.stride);
        if new_buf.len() > orig_bytes {
            return Err(AdapterError::ConstraintViolation {
                field: blamed_field.to_owned(),
                message: "Upgraded layout does not fit in place".into(),
            });
        }
        if !new_buf.is_empty() {
            check_sig(blamed_field, orig.offset, &new_buf)?;
            patches.push(BytePatch {
                offset: orig.offset,
                bytes: new_buf,
            });
        }
        patches.push(BytePatch {
            offset: flags_offset,
            bytes: vec![new_flags],
        });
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
    patches.push(BytePatch {
        offset: flags_offset,
        bytes: vec![new_flags],
    });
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

        // Edit 0 fails validation (invalid empty moves list) alongside party_has_moves; must not consume free space.
        // Edit 1 upgrades both moves + items (0 -> 3) AND lowers slot 0 lvl 15 -> 5 in one edit!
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
}
