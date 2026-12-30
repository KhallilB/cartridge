use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Range;

use crate::adapters::gba_codec::{
    compress_lz77, decode_4bpp, decode_bgr555_palette, decompress_lz77, decompress_lz77_with_len,
    encode_gba_asset, rom_slice, BYTES_PER_PALETTE, TILE_SIDE,
};
use crate::adapters::gba_platform::{
    encode_gba_rom_ptr, repoint_table, AllocationSession, FreeSpaceError, FreeSpaceRange,
    DEFAULT_FREE_SPACE_ALIGN,
};
use crate::adapters::gen3::map::{read_u32, u16_at, u32_at};
use crate::adapters::gen3::pictures::{
    CompressedTiles, ObjectSpriteLayout, ObjectSprites, PictureReader, PictureSetConfig,
    ENTRY_SIZE, SPRITE_SIZE,
};
use crate::adapters::gen3_engine::gba_ptr_to_offset;
use crate::sdk::{
    AdapterError, AssetSpec, AuthoringDiagnostic, BytePatch, DiagnosticSeverity, Picture,
};

const MAX_OBJECT_SPRITE_FRAMES: usize = 64;
const MAX_ANIM_ENTRIES: usize = 32;
const MAX_ANIM_CMDS: usize = 64;
const ANIM_CMD_SIZE: usize = 4;
const ANIM_CMD_CONTROL_MIN: u16 = 0xFFFD;

/// Result of staging a Gen 3 sprite/palette import with repointing and hardware preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpriteImportPlan {
    /// Non-overlapping ROM byte patches (new tile/palette payloads + updated pointer entries).
    pub patches: Vec<BytePatch>,
    /// Hardware-quantized RGBA preview re-decoded from the exact GBA bytes to be written.
    pub preview: Picture,
    /// Allocated ROM offset for the new tile payload.
    pub tiles_offset: usize,
    /// Allocated ROM offset for the new palette payload, if the palette changed.
    pub palette_offset: Option<usize>,
}

/// Structured fail-closed error returned when sprite/palette import cannot proceed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpriteImportError {
    Adapter(AdapterError),
    Diagnostics(Vec<AuthoringDiagnostic>),
}

impl fmt::Display for SpriteImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Adapter(err) => write!(f, "{err}"),
            Self::Diagnostics(diags) => {
                if let Some(first) = diags.first() {
                    write!(f, "{}: {}", first.code, first.message)
                } else {
                    f.write_str("sprite import failed with diagnostics")
                }
            }
        }
    }
}

impl std::error::Error for SpriteImportError {}

impl From<AdapterError> for SpriteImportError {
    fn from(err: AdapterError) -> Self {
        Self::Adapter(err)
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_sprite_import(
    rom: &[u8],
    base_rom: &[u8],
    set_id: &str,
    config: &PictureSetConfig,
    picture_sets: &BTreeMap<String, PictureSetConfig>,
    id: u32,
    spec: &AssetSpec,
    free_space: &[FreeSpaceRange],
    session: &mut AllocationSession<'_>,
) -> Result<SpriteImportPlan, SpriteImportError> {
    PictureReader::open(rom, set_id, config)?;
    let index = usize::try_from(id)
        .ok()
        .filter(|&i| i < config.count())
        .ok_or_else(|| AdapterError::UnknownPicture {
            set: set_id.to_owned(),
            id,
        })?;

    match config {
        PictureSetConfig::CompressedTiles(set) => import_compressed_tiles(
            rom, base_rom, set_id, set, id, index, spec, free_space, session,
        ),
        PictureSetConfig::ObjectSprites(set) => import_object_sprite(
            rom,
            base_rom,
            set_id,
            set,
            picture_sets,
            id,
            index,
            spec,
            free_space,
            session,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn import_compressed_tiles(
    rom: &[u8],
    base_rom: &[u8],
    set_id: &str,
    set: &CompressedTiles,
    id: u32,
    index: usize,
    spec: &AssetSpec,
    free_space: &[FreeSpaceRange],
    session: &mut AllocationSession<'_>,
) -> Result<SpriteImportPlan, SpriteImportError> {
    let tiles_ptr_site = set.tiles_ptr_site(index)?;
    let pal_ptr_site = set.palettes_ptr_site(index)?;
    let old_tiles_offset = set.tiles_at(rom, index)?;
    let old_pal_offset = set.colours_at(rom, index)?;

    if rom != base_rom {
        let base_tiles_offset = set.tiles_at(base_rom, index)?;
        if old_tiles_offset != base_tiles_offset {
            let (_, comp_len) = decompress_lz77_with_len(rom, old_tiles_offset)?;
            verify_descendant_span(base_rom, free_space, old_tiles_offset, comp_len)?;
        }
        let base_pal_offset = set.colours_at(base_rom, index)?;
        if old_pal_offset != base_pal_offset {
            let (_, comp_len) = decompress_lz77_with_len(rom, old_pal_offset)?;
            verify_descendant_span(base_rom, free_space, old_pal_offset, comp_len)?;
        }
    }

    let encoded = encode_gba_asset(spec).map_err(SpriteImportError::Diagnostics)?;
    verify_slot_dimensions(
        set_id,
        id,
        set.width,
        set.height,
        encoded.width,
        encoded.height,
    )?;

    let existing_pal = set.palette_bytes(rom, index)?;
    let orig_tiles = decompress_lz77(rom, old_tiles_offset)?;
    let frame_bytes = encoded.tiles_4bpp.len();
    let tiles_lz77 = if let Some(trailing) = orig_tiles.get(frame_bytes..).filter(|t| !t.is_empty())
    {
        let mut combined = Vec::with_capacity(orig_tiles.len());
        combined.extend_from_slice(&encoded.tiles_4bpp);
        combined.extend_from_slice(trailing);
        compress_lz77(&combined, spec.vram_safe_lz77)?
    } else {
        encoded.tiles_lz77
    };

    let tiles_plan = repoint_table(
        session,
        &[tiles_ptr_site],
        old_tiles_offset,
        &tiles_lz77,
        DEFAULT_FREE_SPACE_ALIGN,
    )
    .map_err(|err| free_space_diag(set_id, id, &err))?;

    let mut patches = tiles_plan.patches;
    let palette_offset = if encoded.palette_bgr555 != existing_pal {
        let pal_plan = repoint_table(
            session,
            &[pal_ptr_site],
            old_pal_offset,
            &encoded.palette_lz77,
            DEFAULT_FREE_SPACE_ALIGN,
        )
        .map_err(|err| free_space_diag(set_id, id, &err))?;
        patches.extend(pal_plan.patches);
        Some(pal_plan.new_offset)
    } else {
        None
    };

    sort_and_verify_patches(&mut patches)?;

    // Re-decode from the exact LZ77 payloads being written to ROM for guaranteed preview parity.
    let decoded_tiles = decompress_lz77(&tiles_lz77, 0)?;
    let frame0_tiles = decoded_tiles.get(..frame_bytes).ok_or_else(|| {
        AdapterError::CodecError("decompressed sprite tiles shorter than one frame".into())
    })?;
    let decoded_pal = decompress_lz77(&encoded.palette_lz77, 0)?;
    let preview = build_preview(set.width, set.height, frame0_tiles, &decoded_pal)?;

    Ok(SpriteImportPlan {
        patches,
        preview,
        tiles_offset: tiles_plan.new_offset,
        palette_offset,
    })
}

#[allow(clippy::too_many_arguments)]
fn import_object_sprite(
    rom: &[u8],
    base_rom: &[u8],
    set_id: &str,
    set: &ObjectSprites,
    picture_sets: &BTreeMap<String, PictureSetConfig>,
    id: u32,
    index: usize,
    spec: &AssetSpec,
    free_space: &[FreeSpaceRange],
    session: &mut AllocationSession<'_>,
) -> Result<SpriteImportPlan, SpriteImportError> {
    let layout = set.resolve_sprite(rom, index)?;

    if rom != base_rom {
        let base_layout = set.resolve_sprite(base_rom, index)?;
        verify_retained_entry_bytes(
            rom,
            base_rom,
            picture_sets,
            layout.entry_offset,
            base_layout.entry_offset,
        )
        .map_err(AdapterError::CodecError)?;
        if layout.entry_offset != base_layout.entry_offset {
            verify_descendant_span(base_rom, free_space, layout.entry_offset, SPRITE_SIZE)?;
        }
        let cur_frames_len = verified_frame_table_len(rom, picture_sets, &layout)
            .map_err(|reason| frame_table_diag(set_id, id, reason))?;
        let base_frames_len = verified_frame_table_len(base_rom, picture_sets, &base_layout)
            .map_err(|reason| frame_table_diag(set_id, id, reason))?;
        if cur_frames_len != base_frames_len {
            return Err(AdapterError::CodecError(format!(
                "sprite {set_id}:{id} frame table length diverged from base ROM"
            ))
            .into());
        }
        if layout.frames_offset != base_layout.frames_offset {
            verify_descendant_span(base_rom, free_space, layout.frames_offset, cur_frames_len)?;
        }
        let cur_frames = frame_tile_spans(rom, layout.frames_offset, cur_frames_len)?;
        let base_frames = frame_tile_spans(base_rom, base_layout.frames_offset, base_frames_len)?;
        for (&(cur_off, cur_size), &(base_off, base_size)) in
            cur_frames.iter().zip(base_frames.iter())
        {
            if cur_size != base_size {
                return Err(AdapterError::CodecError(format!(
                    "sprite {set_id}:{id} frame descriptor size diverged from base ROM"
                ))
                .into());
            }
            if cur_off != base_off {
                verify_descendant_span(base_rom, free_space, cur_off, cur_size)?;
            }
        }
        if layout.palette_offset != base_layout.palette_offset {
            verify_descendant_span(
                base_rom,
                free_space,
                layout.palette_offset,
                BYTES_PER_PALETTE,
            )?;
        }
    }

    let encoded = encode_gba_asset(spec).map_err(SpriteImportError::Diagnostics)?;
    verify_slot_dimensions(
        set_id,
        id,
        layout.width,
        layout.height,
        encoded.width,
        encoded.height,
    )?;

    let frame0 = rom_slice(rom, layout.frames_offset, ENTRY_SIZE)?;
    let declared_frame_bytes = usize::from(u16_at(frame0, 4)?);
    if declared_frame_bytes != encoded.tiles_4bpp.len() {
        return Err(frame_size_mismatch_diag(
            set_id,
            id,
            declared_frame_bytes,
            encoded.tiles_4bpp.len(),
        ));
    }

    let sharing = object_sprite_sharing(rom, picture_sets, set_id, set, index, &layout);
    let existing_pal = rom_slice(rom, layout.palette_offset, BYTES_PER_PALETTE)?;
    let palette_changed = encoded.palette_bgr555.as_slice() != existing_pal;
    if palette_changed && sharing.palette_tag_users > 1 {
        return Err(shared_palette_tag_diag(
            set_id,
            id,
            layout.palette_tag,
            sharing.palette_tag_users,
        ));
    }

    // Verify frame table unconditionally so direct-repoint imports also fail closed on
    // unverified frame tables (matching post-commit provenance verification).
    let frame_table_len = verified_frame_table_len(rom, picture_sets, &layout)
        .map_err(|reason| frame_table_diag(set_id, id, reason))?;

    // Avoid patching pointer sites inside reserved free space (already-detached entries/frames).
    let need_new_entry =
        sharing.entry_shared || offset_in_free_space(free_space, layout.entry_offset);
    let need_new_frames = need_new_entry
        || sharing.frames_shared
        || offset_in_free_space(free_space, layout.frames_offset);

    let mut patches = Vec::new();
    let tiles_offset = if need_new_entry {
        let new_tiles_offset = session
            .allocate_default(encoded.tiles_4bpp.len())
            .map_err(|err| free_space_diag(set_id, id, &err))?;
        let new_frames =
            build_frame_table_copy(rom, layout.frames_offset, frame_table_len, new_tiles_offset)?;
        let new_frame_offset = session
            .allocate_default(new_frames.len())
            .map_err(|err| free_space_diag(set_id, id, &err))?;
        let new_entry = build_entry_copy(rom, layout.entry_offset, new_frame_offset)?;
        let entry_plan = repoint_table(
            session,
            &[layout.sprite_ptr_site],
            layout.entry_offset,
            &new_entry,
            DEFAULT_FREE_SPACE_ALIGN,
        )
        .map_err(|err| free_space_diag(set_id, id, &err))?;
        patches.extend(entry_plan.patches);
        patches.push(BytePatch {
            offset: new_frame_offset,
            bytes: new_frames,
        });
        patches.push(BytePatch {
            offset: new_tiles_offset,
            bytes: encoded.tiles_4bpp.clone(),
        });
        new_tiles_offset
    } else if need_new_frames {
        let new_tiles_offset = session
            .allocate_default(encoded.tiles_4bpp.len())
            .map_err(|err| free_space_diag(set_id, id, &err))?;
        let new_frames =
            build_frame_table_copy(rom, layout.frames_offset, frame_table_len, new_tiles_offset)?;
        let frame_plan = repoint_table(
            session,
            &[layout.frames_ptr_site],
            layout.frames_offset,
            &new_frames,
            DEFAULT_FREE_SPACE_ALIGN,
        )
        .map_err(|err| free_space_diag(set_id, id, &err))?;
        patches.extend(frame_plan.patches);
        patches.push(BytePatch {
            offset: new_tiles_offset,
            bytes: encoded.tiles_4bpp.clone(),
        });
        new_tiles_offset
    } else {
        let tiles_plan = repoint_table(
            session,
            &[layout.frames_offset],
            layout.tiles_offset,
            &encoded.tiles_4bpp,
            DEFAULT_FREE_SPACE_ALIGN,
        )
        .map_err(|err| free_space_diag(set_id, id, &err))?;
        patches.extend(tiles_plan.patches);
        tiles_plan.new_offset
    };

    let palette_offset = if palette_changed {
        let pal_plan = repoint_table(
            session,
            &[layout.palette_entry_offset],
            layout.palette_offset,
            &encoded.palette_bgr555,
            DEFAULT_FREE_SPACE_ALIGN,
        )
        .map_err(|err| free_space_diag(set_id, id, &err))?;
        patches.extend(pal_plan.patches);
        Some(pal_plan.new_offset)
    } else {
        None
    };

    sort_and_verify_patches(&mut patches)?;
    let preview = build_preview(
        layout.width,
        layout.height,
        &encoded.tiles_4bpp,
        &encoded.palette_bgr555,
    )?;

    Ok(SpriteImportPlan {
        patches,
        preview,
        tiles_offset,
        palette_offset,
    })
}

struct ObjectSpriteSharing {
    entry_shared: bool,
    frames_shared: bool,
    palette_tag_users: usize,
}

fn offset_in_free_space(free_space: &[FreeSpaceRange], offset: usize) -> bool {
    free_space.iter().any(|r| r.contains_span(offset, 4))
}

fn contiguous_frame_span(rom: &[u8], layout: &ObjectSpriteLayout) -> Range<usize> {
    let default_end = layout.frames_offset.saturating_add(ENTRY_SIZE);
    let Ok(frame0) = rom_slice(rom, layout.frames_offset, ENTRY_SIZE) else {
        return layout.frames_offset..default_end;
    };
    let Ok(frame0_size) = u16_at(frame0, 4) else {
        return layout.frames_offset..default_end;
    };
    let mut frame_count = 1usize;
    for k in 1..MAX_OBJECT_SPRITE_FRAMES {
        let Some(frame_off) = k
            .checked_mul(ENTRY_SIZE)
            .and_then(|d| layout.frames_offset.checked_add(d))
        else {
            break;
        };
        let Ok(frame) = rom_slice(rom, frame_off, ENTRY_SIZE) else {
            break;
        };
        let is_valid = u16_at(frame, 6).ok() == Some(0)
            && u16_at(frame, 4).ok() == Some(frame0_size)
            && u32_at(frame, 0)
                .ok()
                .and_then(|ptr| gba_ptr_to_offset(ptr, rom.len()).ok())
                .is_some_and(|off| rom_slice(rom, off, usize::from(frame0_size)).is_ok());
        if !is_valid {
            break;
        }
        frame_count = k + 1;
    }
    let end = layout
        .frames_offset
        .saturating_add(frame_count.saturating_mul(ENTRY_SIZE));
    layout.frames_offset..end
}

fn object_sprite_sharing(
    rom: &[u8],
    picture_sets: &BTreeMap<String, PictureSetConfig>,
    target_set_id: &str,
    target_set: &ObjectSprites,
    target_index: usize,
    target: &ObjectSpriteLayout,
) -> ObjectSpriteSharing {
    let mut entry_shared = false;
    let mut frames_shared = false;
    let mut palette_tag_users = 1usize;
    let target_span = contiguous_frame_span(rom, target);
    for (other_set_id, other_cfg) in picture_sets {
        let PictureSetConfig::ObjectSprites(other_set) = other_cfg else {
            continue;
        };
        for idx in 0..other_set.count {
            if other_set_id == target_set_id && idx == target_index {
                continue;
            }
            if let Ok(entry_off) = other_set.entry_offset(rom, idx) {
                if entry_off == target.entry_offset {
                    entry_shared = true;
                }
                let mut counted_pal = false;
                if let Ok(other) = other_set.resolve_sprite(rom, idx) {
                    if other.palette_entry_offset == target.palette_entry_offset
                        || other.palette_offset == target.palette_offset
                    {
                        palette_tag_users = palette_tag_users.saturating_add(1);
                        counted_pal = true;
                    }
                    let other_span = contiguous_frame_span(rom, &other);
                    if other_span.start < target_span.end && target_span.start < other_span.end {
                        frames_shared = true;
                    }
                }
                if !counted_pal && other_set.palettes == target_set.palettes {
                    if let Ok(entry) = rom_slice(rom, entry_off, SPRITE_SIZE) {
                        if u16_at(entry, 2).ok() == Some(target.palette_tag) {
                            palette_tag_users = palette_tag_users.saturating_add(1);
                        }
                    }
                }
            }
        }
    }
    ObjectSpriteSharing {
        entry_shared,
        frames_shared,
        palette_tag_users,
    }
}

/// Upper byte bound for an animation-pointer table across all configured `ObjectSprites` sets.
fn anim_table_upper_bound(
    rom: &[u8],
    picture_sets: &BTreeMap<String, PictureSetConfig>,
    anims_off: usize,
) -> usize {
    let mut bound = rom.len();
    let mut tighten = |candidate: usize| {
        if candidate > anims_off && candidate < bound {
            bound = candidate;
        }
    };
    for cfg in picture_sets.values() {
        let PictureSetConfig::ObjectSprites(set) = cfg else {
            continue;
        };
        for idx in 0..set.count {
            if let Ok(entry_off) = set.entry_offset(rom, idx) {
                tighten(entry_off);
                if let Ok(entry) = rom_slice(rom, entry_off, SPRITE_SIZE) {
                    if let Ok(ptr) = u32_at(entry, 24) {
                        if ptr != 0 {
                            if let Ok(off) = gba_ptr_to_offset(ptr, rom.len()) {
                                tighten(off);
                            }
                        }
                    }
                }
            }
            if let Ok(other) = set.resolve_sprite(rom, idx) {
                tighten(other.frames_offset);
                tighten(other.tiles_offset);
            }
        }
    }
    bound
}

/// Computes the verified byte length of an object sprite's contiguous `SpriteFrameImage` table.
fn verified_frame_table_len(
    rom: &[u8],
    picture_sets: &BTreeMap<String, PictureSetConfig>,
    layout: &ObjectSpriteLayout,
) -> Result<usize, String> {
    let frame0 = rom_slice(rom, layout.frames_offset, ENTRY_SIZE)
        .map_err(|err| format!("cannot read frame 0 descriptor: {err}"))?;
    let frame0_size =
        u16_at(frame0, 4).map_err(|err| format!("cannot read frame 0 size: {err}"))?;
    if u16_at(frame0, 6).ok() != Some(0) {
        return Err("frame 0 descriptor has non-zero padding".to_string());
    }

    let mut frame_count = 1usize;
    for k in 1..=MAX_OBJECT_SPRITE_FRAMES {
        let Some(frame_off) = k
            .checked_mul(ENTRY_SIZE)
            .and_then(|d| layout.frames_offset.checked_add(d))
        else {
            break;
        };
        let Ok(frame) = rom_slice(rom, frame_off, ENTRY_SIZE) else {
            break;
        };
        let is_valid_frame = u16_at(frame, 6).ok() == Some(0)
            && u16_at(frame, 4).ok() == Some(frame0_size)
            && u32_at(frame, 0)
                .ok()
                .and_then(|ptr| gba_ptr_to_offset(ptr, rom.len()).ok())
                .is_some_and(|off| rom_slice(rom, off, usize::from(frame0_size)).is_ok());
        if !is_valid_frame {
            break;
        }
        if k == MAX_OBJECT_SPRITE_FRAMES {
            return Err(format!(
                "frame table at 0x{:X} exceeds safe bound of {MAX_OBJECT_SPRITE_FRAMES} frames",
                layout.frames_offset
            ));
        }
        frame_count = k + 1;
    }

    let entry = rom_slice(rom, layout.entry_offset, SPRITE_SIZE)
        .map_err(|err| format!("cannot read sprite entry: {err}"))?;
    let anims_ptr = u32_at(entry, 24).map_err(|err| format!("cannot read anims pointer: {err}"))?;
    if anims_ptr != 0 {
        let anims_off = gba_ptr_to_offset(anims_ptr, rom.len())
            .map_err(|err| format!("invalid anims table pointer: {err}"))?;
        let anim_bound = anim_table_upper_bound(rom, picture_sets, anims_off);
        for slot in 0..MAX_ANIM_ENTRIES {
            let Some(slot_off) = slot.checked_mul(4).and_then(|d| anims_off.checked_add(d)) else {
                break;
            };
            if slot_off.checked_add(4).is_none_or(|end| end > anim_bound) {
                if slot == 0 {
                    return Err("cannot read default animation pointer".to_string());
                }
                break;
            }
            let Ok(anim_ptr) = read_u32(rom, slot_off) else {
                if slot == 0 {
                    return Err("cannot read default animation pointer".to_string());
                }
                break;
            };
            let Ok(anim_off) = gba_ptr_to_offset(anim_ptr, rom.len()) else {
                if slot == 0 {
                    return Err("invalid default animation pointer".to_string());
                }
                break;
            };
            let mut terminated = false;
            for step in 0..MAX_ANIM_CMDS {
                let cmd_off = step
                    .checked_mul(ANIM_CMD_SIZE)
                    .and_then(|d| anim_off.checked_add(d))
                    .ok_or_else(|| "animation command offset overflow".to_string())?;
                let Ok(cmd) = rom_slice(rom, cmd_off, ANIM_CMD_SIZE) else {
                    if slot == 0 {
                        return Err("truncated animation command stream".to_string());
                    }
                    break;
                };
                let image_or_ctrl = u16_at(cmd, 0)
                    .map_err(|err| format!("cannot read animation command: {err}"))?;
                if image_or_ctrl >= ANIM_CMD_CONTROL_MIN {
                    terminated = true;
                    break;
                }
                if usize::from(image_or_ctrl) >= frame_count {
                    return Err(format!(
                        "animation {slot} references frame {image_or_ctrl}, beyond verified frame count {frame_count}"
                    ));
                }
            }
            if !terminated && slot == 0 {
                return Err(format!(
                    "default animation stream at 0x{anim_off:X} exceeds {MAX_ANIM_CMDS} commands without terminator"
                ));
            }
        }
    }

    frame_count
        .checked_mul(ENTRY_SIZE)
        .ok_or_else(|| "frame table byte length overflow".to_string())
}

fn frame_tile_spans(
    rom: &[u8],
    frames_offset: usize,
    frames_len: usize,
) -> Result<Vec<(usize, usize)>, AdapterError> {
    let table = rom_slice(rom, frames_offset, frames_len)?;
    let mut spans = Vec::with_capacity(frames_len / ENTRY_SIZE);
    for chunk in table.as_chunks::<ENTRY_SIZE>().0 {
        let ptr = u32_at(chunk, 0)?;
        let size = usize::from(u16_at(chunk, 4)?);
        let tile_off = gba_ptr_to_offset(ptr, rom.len())?;
        rom_slice(rom, tile_off, size)?;
        spans.push((tile_off, size));
    }
    Ok(spans)
}

fn frame_size_mismatch_diag(
    set_id: &str,
    id: u32,
    declared_bytes: usize,
    expected_bytes: usize,
) -> SpriteImportError {
    let mut constraints = BTreeMap::new();
    constraints.insert("picture_set".to_string(), set_id.to_string());
    constraints.insert("sprite_id".to_string(), id.to_string());
    constraints.insert(
        "declared_frame_bytes".to_string(),
        declared_bytes.to_string(),
    );
    constraints.insert(
        "expected_frame_bytes".to_string(),
        expected_bytes.to_string(),
    );
    SpriteImportError::Diagnostics(vec![AuthoringDiagnostic {
        code: "SPRITE_FRAME_SIZE_MISMATCH".to_string(),
        severity: DiagnosticSeverity::Error,
        resource_ref: Some(format!("{set_id}:{id}")),
        field_path: Some("/input".to_string()),
        message: format!(
            "sprite {set_id}:{id} frame 0 declares {declared_bytes} bytes, but 4bpp replacement is {expected_bytes} bytes"
        ),
        constraints,
        suggested_fix: Some(format!(
            "Slot {set_id}:{id} declares a {declared_bytes}-byte frame descriptor that does not match its {expected_bytes}-byte 4bpp dimensions; choose a slot whose frame descriptor matches width * height / 2."
        )),
    }])
}

fn build_frame_table_copy(
    rom: &[u8],
    old_frames_offset: usize,
    frame_table_len: usize,
    new_tiles_offset: usize,
) -> Result<Vec<u8>, AdapterError> {
    let mut frames = rom_slice(rom, old_frames_offset, frame_table_len)?.to_vec();
    let ptr = encode_gba_rom_ptr(new_tiles_offset).ok_or_else(|| {
        AdapterError::CodecError("allocated tiles offset exceeds GBA ROM bounds".into())
    })?;
    let dst = frames
        .get_mut(0..4)
        .ok_or_else(|| AdapterError::CodecError("sprite frame copy shorter than pointer".into()))?;
    dst.copy_from_slice(&ptr.to_le_bytes());
    Ok(frames)
}

fn shared_palette_tag_diag(
    set_id: &str,
    id: u32,
    palette_tag: u16,
    shared_count: usize,
) -> SpriteImportError {
    let mut constraints = BTreeMap::new();
    constraints.insert("picture_set".to_string(), set_id.to_string());
    constraints.insert("sprite_id".to_string(), id.to_string());
    constraints.insert("palette_tag".to_string(), format!("0x{palette_tag:04X}"));
    constraints.insert("shared_sprites".to_string(), shared_count.to_string());
    SpriteImportError::Diagnostics(vec![AuthoringDiagnostic {
        code: "SHARED_PALETTE_TAG".to_string(),
        severity: DiagnosticSeverity::Error,
        resource_ref: Some(format!("{set_id}:{id}")),
        field_path: Some("/palette_mode".to_string()),
        message: format!(
            "sprite {set_id}:{id} shares palette tag 0x{palette_tag:04X} with {shared_count} sprites; replacing it would recolor all of them"
        ),
        constraints,
        suggested_fix: Some(
            "Use PaletteMode::PreservePalette with picture_palette() to edit this sprite without recoloring other sprites sharing its palette tag."
                .to_string(),
        ),
    }])
}

fn frame_table_diag(set_id: &str, id: u32, reason: String) -> SpriteImportError {
    let mut constraints = BTreeMap::new();
    constraints.insert("picture_set".to_string(), set_id.to_string());
    constraints.insert("sprite_id".to_string(), id.to_string());
    constraints.insert(
        "max_frames".to_string(),
        MAX_OBJECT_SPRITE_FRAMES.to_string(),
    );
    SpriteImportError::Diagnostics(vec![AuthoringDiagnostic {
        code: "SPRITE_FRAME_TABLE_UNVERIFIED".to_string(),
        severity: DiagnosticSeverity::Error,
        resource_ref: Some(format!("{set_id}:{id}")),
        field_path: Some("/input".to_string()),
        message: format!(
            "cannot safely detach shared frame table for {set_id}:{id}: {reason}"
        ),
        constraints,
        suggested_fix: Some(
            "Verify the sprite's frame and animation tables are intact and within the supported 64-frame bound before detaching."
                .to_string(),
        ),
    }])
}

fn build_entry_copy(
    rom: &[u8],
    old_entry_offset: usize,
    new_frames_offset: usize,
) -> Result<Vec<u8>, AdapterError> {
    let mut entry = rom_slice(rom, old_entry_offset, SPRITE_SIZE)?.to_vec();
    let ptr = encode_gba_rom_ptr(new_frames_offset).ok_or_else(|| {
        AdapterError::CodecError("allocated frame offset exceeds GBA ROM bounds".into())
    })?;
    let dst = entry.get_mut(28..32).ok_or_else(|| {
        AdapterError::CodecError("sprite entry copy shorter than frames pointer".into())
    })?;
    dst.copy_from_slice(&ptr.to_le_bytes());
    Ok(entry)
}

fn verify_slot_dimensions(
    set_id: &str,
    id: u32,
    expected_w: u16,
    expected_h: u16,
    actual_w: u32,
    actual_h: u32,
) -> Result<(), SpriteImportError> {
    if actual_w == u32::from(expected_w) && actual_h == u32::from(expected_h) {
        return Ok(());
    }
    let mut constraints = BTreeMap::new();
    constraints.insert("picture_set".to_string(), set_id.to_string());
    constraints.insert("sprite_id".to_string(), id.to_string());
    constraints.insert("expected_width".to_string(), expected_w.to_string());
    constraints.insert("expected_height".to_string(), expected_h.to_string());
    constraints.insert("actual_width".to_string(), actual_w.to_string());
    constraints.insert("actual_height".to_string(), actual_h.to_string());
    Err(SpriteImportError::Diagnostics(vec![AuthoringDiagnostic {
        code: "SPRITE_DIMENSION_MISMATCH".to_string(),
        severity: DiagnosticSeverity::Error,
        resource_ref: Some(format!("{set_id}:{id}")),
        field_path: Some("/input".to_string()),
        message: format!(
            "sprite {set_id}:{id} requires {expected_w}x{expected_h} pixels, got {actual_w}x{actual_h}"
        ),
        constraints,
        suggested_fix: Some(format!(
            "Resize or pad the sprite image to {expected_w}x{expected_h} pixels to match slot {set_id}:{id}."
        )),
    }]))
}

fn free_space_diag(set_id: &str, id: u32, err: &FreeSpaceError) -> SpriteImportError {
    let suggested_fix = match err {
        FreeSpaceError::Unconfigured => {
            "Declare at least one [[free_space]] range in the game profile before importing sprites."
        }
        FreeSpaceError::Exhausted { .. } => {
            "Free space is exhausted; expand declared [[free_space]] or revert earlier repoints."
        }
        _ => "Verify the target ROM and sprite pointer table have not been externally modified.",
    };
    SpriteImportError::Diagnostics(vec![AuthoringDiagnostic {
        code: err.code().to_string(),
        severity: DiagnosticSeverity::Error,
        resource_ref: Some(format!("{set_id}:{id}")),
        field_path: Some("/input".to_string()),
        message: err.to_string(),
        constraints: BTreeMap::new(),
        suggested_fix: Some(suggested_fix.to_string()),
    }])
}

fn build_preview(
    width: u16,
    height: u16,
    tiles_4bpp: &[u8],
    palette_bgr555: &[u8],
) -> Result<Picture, AdapterError> {
    let pal_rgba = decode_bgr555_palette(palette_bgr555)?;
    let tiles_wide = usize::from(width) / TILE_SIDE;
    let rgba = decode_4bpp(tiles_4bpp, &pal_rgba, tiles_wide)?;
    Ok(Picture {
        width,
        height,
        rgba,
    })
}

fn sort_and_verify_patches(patches: &mut [BytePatch]) -> Result<(), AdapterError> {
    patches.sort_by_key(|p| p.offset);
    for pair in patches.windows(2) {
        if let [first, second] = pair {
            let first_end = first
                .offset
                .checked_add(first.bytes.len())
                .ok_or_else(|| AdapterError::CodecError("sprite patch offset overflow".into()))?;
            if first_end > second.offset {
                return Err(AdapterError::CodecError(format!(
                    "overlapping sprite import patches at 0x{:X}..0x{:X} and 0x{:X}",
                    first.offset, first_end, second.offset
                )));
            }
        }
    }
    Ok(())
}

/// A moved table must be aligned, inside declared free space, and over bytes rev-0 left empty.
pub(super) fn verify_descendant_span(
    base_rom: &[u8],
    free_space: &[FreeSpaceRange],
    offset: usize,
    len: usize,
) -> Result<(), AdapterError> {
    if free_space.is_empty() || !offset.is_multiple_of(DEFAULT_FREE_SPACE_ALIGN) {
        return Err(AdapterError::CodecError(format!(
            "repointed sprite payload at 0x{offset:X} is unaligned or free space is unconfigured"
        )));
    }
    let end = offset.checked_add(len).ok_or(AdapterError::OutOfBounds {
        offset,
        len,
        rom_len: base_rom.len(),
    })?;
    let Some(range) = free_space.iter().find(|r| r.contains_span(offset, len)) else {
        return Err(AdapterError::CodecError(format!(
            "repointed sprite payload 0x{offset:X}..0x{end:X} is outside declared free space"
        )));
    };
    let base_slice = base_rom.get(offset..end).ok_or(AdapterError::OutOfBounds {
        offset,
        len,
        rom_len: base_rom.len(),
    })?;
    if !base_slice.iter().all(|&b| b == range.fill_byte) {
        return Err(AdapterError::CodecError(format!(
            "repointed sprite payload 0x{offset:X}..0x{end:X} is not empty in base ROM"
        )));
    }
    Ok(())
}

/// Collects live repointed picture spans inside declared `[[free_space]]` so `AllocationSession`
/// reserves them and never overlaps existing sprite payloads or erodes their guard margins.
pub(crate) fn live_picture_free_space_spans(
    rom: &[u8],
    picture_sets: &BTreeMap<String, PictureSetConfig>,
    free_space: &[FreeSpaceRange],
) -> Vec<Range<usize>> {
    if free_space.is_empty() {
        return Vec::new();
    }
    let mut spans = Vec::new();
    let mut maybe_push = |start: usize, len: usize| {
        if len == 0 {
            return;
        }
        if free_space.iter().any(|r| r.contains_span(start, len)) {
            if let Some(end) = start.checked_add(len) {
                spans.push(start..end);
            }
        }
    };

    for config in picture_sets.values() {
        match config {
            PictureSetConfig::CompressedTiles(set) => {
                for index in 0..set.count {
                    if let Ok(off) = set.tiles_at(rom, index) {
                        if let Ok((_, comp_len)) = decompress_lz77_with_len(rom, off) {
                            maybe_push(off, comp_len);
                        }
                    }
                    if let Ok(off) = set.colours_at(rom, index) {
                        if let Ok((_, comp_len)) = decompress_lz77_with_len(rom, off) {
                            maybe_push(off, comp_len);
                        }
                    }
                }
            }
            PictureSetConfig::ObjectSprites(set) => {
                for index in 0..set.count {
                    if let Ok(layout) = set.resolve_sprite(rom, index) {
                        let frames_len = verified_frame_table_len(rom, picture_sets, &layout)
                            .unwrap_or(ENTRY_SIZE);
                        maybe_push(layout.entry_offset, SPRITE_SIZE);
                        maybe_push(layout.frames_offset, frames_len);
                        if let Ok(frame_spans) =
                            frame_tile_spans(rom, layout.frames_offset, frames_len)
                        {
                            for (tile_off, tile_size) in frame_spans {
                                maybe_push(tile_off, tile_size);
                            }
                        } else {
                            maybe_push(layout.tiles_offset, layout.tiles_len);
                        }
                    }
                }
                for p_idx in 0..set.palette_count {
                    let Some(entry_off) = p_idx
                        .checked_mul(ENTRY_SIZE)
                        .and_then(|d| set.palettes.checked_add(d))
                    else {
                        continue;
                    };
                    if let Ok(ptr) = read_u32(rom, entry_off) {
                        if let Ok(pal_off) = gba_ptr_to_offset(ptr, rom.len()) {
                            maybe_push(pal_off, BYTES_PER_PALETTE);
                        }
                    }
                }
            }
        }
    }
    spans
}

fn verify_retained_entry_bytes(
    rom: &[u8],
    base: &[u8],
    picture_sets: &BTreeMap<String, PictureSetConfig>,
    cur_entry_offset: usize,
    orig_entry_offset: usize,
) -> Result<(), String> {
    let cur = rom_slice(rom, cur_entry_offset, SPRITE_SIZE)
        .map_err(|e| format!("cannot read sprite entry at 0x{cur_entry_offset:X}: {e}"))?;
    let orig = rom_slice(base, orig_entry_offset, SPRITE_SIZE)
        .map_err(|e| format!("cannot read base sprite entry at 0x{orig_entry_offset:X}: {e}"))?;
    // Only bytes 28..32 (frame-table pointer) may change when detaching an entry.
    if cur.get(0..28) != orig.get(0..28) || cur.get(32..36) != orig.get(32..36) {
        return Err(format!(
            "sprite entry at 0x{cur_entry_offset:X} modified retained bytes outside frame pointer"
        ));
    }
    let anims_ptr = u32_at(orig, 24).map_err(|e| format!("cannot read base anims pointer: {e}"))?;
    if anims_ptr == 0 {
        return Ok(());
    }
    let anims_off = gba_ptr_to_offset(anims_ptr, base.len())
        .map_err(|e| format!("invalid base anims table pointer: {e}"))?;
    let anim_bound = anim_table_upper_bound(base, picture_sets, anims_off);
    for slot in 0..MAX_ANIM_ENTRIES {
        let Some(slot_off) = slot.checked_mul(4).and_then(|d| anims_off.checked_add(d)) else {
            break;
        };
        if slot_off.checked_add(4).is_none_or(|end| end > anim_bound) {
            if slot == 0 {
                return Err(format!("cannot read base anims[0] at 0x{anims_off:X}"));
            }
            break;
        }
        let Ok(orig_slot) = rom_slice(base, slot_off, 4) else {
            if slot == 0 {
                return Err(format!("cannot read base anims[0] at 0x{anims_off:X}"));
            }
            break;
        };
        let orig_ptr = read_u32(base, slot_off)
            .map_err(|e| format!("cannot decode base anims[{slot}]: {e}"))?;
        let Ok(anim_off) = gba_ptr_to_offset(orig_ptr, base.len()) else {
            if slot == 0 {
                return Err(format!(
                    "invalid base default animation pointer 0x{orig_ptr:08X}"
                ));
            }
            break;
        };
        let cur_slot = rom_slice(rom, slot_off, 4)
            .map_err(|e| format!("cannot read anims[{slot}] at 0x{slot_off:X}: {e}"))?;
        if cur_slot != orig_slot {
            return Err(format!(
                "animation table entry {slot} at 0x{slot_off:X} diverged from base ROM"
            ));
        }
        let mut stream_len = 0usize;
        for step in 0..MAX_ANIM_CMDS {
            let cmd_off = step
                .checked_mul(ANIM_CMD_SIZE)
                .and_then(|d| anim_off.checked_add(d))
                .ok_or_else(|| "animation command offset overflow".to_string())?;
            let Ok(orig_cmd) = rom_slice(base, cmd_off, ANIM_CMD_SIZE) else {
                break;
            };
            stream_len = stream_len
                .checked_add(ANIM_CMD_SIZE)
                .ok_or_else(|| "animation stream length overflow".to_string())?;
            if u16_at(orig_cmd, 0).is_ok_and(|v| v >= ANIM_CMD_CONTROL_MIN) {
                break;
            }
        }
        if stream_len > 0 {
            let orig_stream = rom_slice(base, anim_off, stream_len)
                .map_err(|e| format!("cannot read base animation stream at 0x{anim_off:X}: {e}"))?;
            let cur_stream = rom_slice(rom, anim_off, stream_len)
                .map_err(|e| format!("cannot read animation stream at 0x{anim_off:X}: {e}"))?;
            if cur_stream != orig_stream {
                return Err(format!(
                    "animation stream {slot} at 0x{anim_off:X} diverged from base ROM"
                ));
            }
        }
    }
    Ok(())
}

/// Verifies that any repointed picture payloads in a descendant ROM sit aligned inside declared
/// rev-0 empty `[[free_space]]` without overlapping other repointed spans in `free_space_ledger`.
pub(crate) fn verify_picture_free_space_integrity(
    rom: &[u8],
    base: &[u8],
    picture_sets: &BTreeMap<String, PictureSetConfig>,
    free_space: &[FreeSpaceRange],
    free_space_ledger: &mut Vec<Range<usize>>,
) -> Result<(), String> {
    if rom == base {
        return Ok(());
    }
    let mut verified_spans: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut check_span = |set_id: &str, offset: usize, len: usize| -> Result<(), String> {
        let end = offset
            .checked_add(len)
            .ok_or_else(|| format!("picture set '{set_id}': repoint span overflow"))?;
        if verified_spans.contains(&(offset, end)) {
            return Ok(());
        }
        verify_descendant_span(base, free_space, offset, len)
            .map_err(|err| format!("picture set '{set_id}': {err}"))?;
        let span = offset..end;
        if free_space_ledger
            .iter()
            .any(|used| used.start < span.end && span.start < used.end)
        {
            return Err(format!(
                "picture set '{set_id}': repoint span 0x{offset:X}..0x{end:X} overlaps another allocation"
            ));
        }
        free_space_ledger.push(span);
        verified_spans.insert((offset, end));
        Ok(())
    };

    for (set_id, config) in picture_sets {
        // Skip sets that were not valid in the rev-0 base ROM itself.
        if PictureReader::open(base, set_id, config).is_err() {
            continue;
        }
        // Verify every resolvable slot individually so one damaged entry never bypasses
        // provenance checks on other slots, while undrawable entries still degrade gracefully.
        match config {
            PictureSetConfig::CompressedTiles(set) => {
                for index in 0..set.count {
                    if let (Ok(cur_tiles), Ok(base_tiles)) =
                        (set.tiles_at(rom, index), set.tiles_at(base, index))
                    {
                        let entry_off = set
                            .tiles_ptr_site(index)
                            .map_err(|e| format!("picture set '{set_id}' {index}: {e}"))?;
                        let cur_entry = rom_slice(rom, entry_off, ENTRY_SIZE)
                            .map_err(|e| format!("picture set '{set_id}' {index}: {e}"))?;
                        let base_entry = rom_slice(base, entry_off, ENTRY_SIZE)
                            .map_err(|e| format!("picture set '{set_id}' base {index}: {e}"))?;
                        if cur_entry.get(4..8) != base_entry.get(4..8) {
                            return Err(format!(
                                "picture set '{set_id}' {index}: picture entry metadata diverged from base ROM"
                            ));
                        }
                        if cur_tiles != base_tiles {
                            let (_, comp_len) = decompress_lz77_with_len(rom, cur_tiles)
                                .map_err(|e| format!("picture set '{set_id}' {index}: {e}"))?;
                            check_span(set_id, cur_tiles, comp_len)?;
                        } else {
                            let (_, cur_len) = decompress_lz77_with_len(rom, cur_tiles)
                                .map_err(|e| format!("picture set '{set_id}' {index}: {e}"))?;
                            let (_, base_len) = decompress_lz77_with_len(base, base_tiles)
                                .map_err(|e| format!("picture set '{set_id}' base {index}: {e}"))?;
                            if cur_len > base_len {
                                return Err(format!(
                                    "picture set '{set_id}' {index}: in-place compressed tiles grew past base span ({cur_len} > {base_len})"
                                ));
                            }
                        }
                    }
                    if let (Ok(cur_pal), Ok(base_pal)) =
                        (set.colours_at(rom, index), set.colours_at(base, index))
                    {
                        let entry_off = set
                            .palettes_ptr_site(index)
                            .map_err(|e| format!("picture set '{set_id}' {index}: {e}"))?;
                        let cur_entry = rom_slice(rom, entry_off, ENTRY_SIZE)
                            .map_err(|e| format!("picture set '{set_id}' {index}: {e}"))?;
                        let base_entry = rom_slice(base, entry_off, ENTRY_SIZE)
                            .map_err(|e| format!("picture set '{set_id}' base {index}: {e}"))?;
                        if cur_entry.get(4..8) != base_entry.get(4..8) {
                            return Err(format!(
                                "picture set '{set_id}' {index}: palette entry metadata diverged from base ROM"
                            ));
                        }
                        if cur_pal != base_pal {
                            let (_, comp_len) = decompress_lz77_with_len(rom, cur_pal)
                                .map_err(|e| format!("picture set '{set_id}' {index}: {e}"))?;
                            check_span(set_id, cur_pal, comp_len)?;
                        } else {
                            let (_, cur_len) = decompress_lz77_with_len(rom, cur_pal)
                                .map_err(|e| format!("picture set '{set_id}' {index}: {e}"))?;
                            let (_, base_len) = decompress_lz77_with_len(base, base_pal)
                                .map_err(|e| format!("picture set '{set_id}' base {index}: {e}"))?;
                            if cur_len > base_len {
                                return Err(format!(
                                    "picture set '{set_id}' {index}: in-place compressed palette grew past base span ({cur_len} > {base_len})"
                                ));
                            }
                        }
                    }
                }
            }
            PictureSetConfig::ObjectSprites(set) => {
                for index in 0..set.count {
                    let (Ok(cur), Ok(orig)) = (
                        set.resolve_sprite(rom, index),
                        set.resolve_sprite(base, index),
                    ) else {
                        continue;
                    };
                    verify_retained_entry_bytes(
                        rom,
                        base,
                        picture_sets,
                        cur.entry_offset,
                        orig.entry_offset,
                    )
                    .map_err(|e| format!("picture set '{set_id}' {index}: {e}"))?;
                    if cur.entry_offset != orig.entry_offset {
                        check_span(set_id, cur.entry_offset, SPRITE_SIZE)?;
                    }
                    let orig_frames_len = match verified_frame_table_len(base, picture_sets, &orig)
                    {
                        Ok(len) => len,
                        Err(e) if cur.frames_offset != orig.frames_offset => {
                            return Err(format!("picture set '{set_id}' base {index}: {e}"));
                        }
                        Err(_) => {
                            let cur_f0 = rom_slice(rom, cur.frames_offset, ENTRY_SIZE)
                                .map_err(|e| format!("picture set '{set_id}' {index}: {e}"))?;
                            let orig_f0 = rom_slice(base, orig.frames_offset, ENTRY_SIZE)
                                .map_err(|e| format!("picture set '{set_id}' base {index}: {e}"))?;
                            if cur_f0 != orig_f0 {
                                return Err(format!(
                                    "picture set '{set_id}' {index}: unverified frame table descriptor diverged from base ROM"
                                ));
                            }
                            continue;
                        }
                    };
                    let cur_frames_len = verified_frame_table_len(rom, picture_sets, &cur)
                        .map_err(|e| format!("picture set '{set_id}' {index}: {e}"))?;
                    if cur_frames_len != orig_frames_len {
                        return Err(format!(
                            "picture set '{set_id}' {index}: frame table length diverged from base ROM"
                        ));
                    }
                    if cur.frames_offset != orig.frames_offset {
                        check_span(set_id, cur.frames_offset, cur_frames_len)?;
                    }
                    let cur_frames = frame_tile_spans(rom, cur.frames_offset, cur_frames_len)
                        .map_err(|e| format!("picture set '{set_id}' {index}: {e}"))?;
                    let orig_frames =
                        frame_tile_spans(base, orig.frames_offset, orig_frames_len)
                            .map_err(|e| format!("picture set '{set_id}' base {index}: {e}"))?;
                    for (&(cur_off, cur_size), &(orig_off, orig_size)) in
                        cur_frames.iter().zip(orig_frames.iter())
                    {
                        if cur_size != orig_size {
                            return Err(format!(
                                "picture set '{set_id}' {index}: frame descriptor size diverged from base ROM"
                            ));
                        }
                        if cur_off != orig_off {
                            check_span(set_id, cur_off, cur_size)?;
                        }
                    }
                }
                for p_idx in 0..set.palette_count {
                    let Some(entry_off) = p_idx
                        .checked_mul(ENTRY_SIZE)
                        .and_then(|d| set.palettes.checked_add(d))
                    else {
                        continue;
                    };
                    let (Ok(cur_entry), Ok(orig_entry)) = (
                        rom_slice(rom, entry_off, ENTRY_SIZE),
                        rom_slice(base, entry_off, ENTRY_SIZE),
                    ) else {
                        continue;
                    };
                    if cur_entry.get(4..8) != orig_entry.get(4..8) {
                        return Err(format!(
                            "picture set '{set_id}' pal {p_idx}: palette tag/metadata diverged from base ROM"
                        ));
                    }
                    let (Ok(cur_ptr), Ok(orig_ptr)) = (u32_at(cur_entry, 0), u32_at(orig_entry, 0))
                    else {
                        continue;
                    };
                    if cur_ptr != orig_ptr {
                        let cur_off = gba_ptr_to_offset(cur_ptr, rom.len())
                            .map_err(|e| format!("picture set '{set_id}' pal {p_idx}: {e}"))?;
                        check_span(set_id, cur_off, BYTES_PER_PALETTE)?;
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::adapters::gba_codec::{compress_lz77, decode_bgr555_palette, encode_4bpp};
    use crate::adapters::gba_platform::{
        GbaPlatformAdapter, DEFAULT_FREE_SPACE_ALIGN, DEFAULT_FREE_SPACE_FILL_BYTE,
    };
    use crate::adapters::gen3::pictures::{CompressedTiles, ObjectSprites, PictureSetConfig};
    use crate::adapters::gen3_engine::{Gen3Adapter, Gen3Profile, GBA_ROM_BASE_ADDR};
    use crate::sdk::{
        AssetInput, BaseProvenance, CapabilityKind, DiagnosticSeverity, GameAdapter, PaletteMode,
        PlatformAdapter, ProfileMatch,
    };

    const ROM_LEN: usize = 0x10000;
    const FREE_START: usize = 0x8000;
    const FREE_END: usize = 0xF000;

    // CompressedTiles ("trainers"): 3 slots of 64x64.
    const TRAINER_PICS_AT: usize = 0x0200;
    const TRAINER_PALS_AT: usize = 0x0240;
    const TRAINER_DATA_AT: usize = 0x0300;

    // ObjectSprites ("map_people"): 3 slots of 16x32, slots 0 & 1 share entry/frames/palette tag.
    const OW_SPRITES_AT: usize = 0x2000;
    const OW_PALS_AT: usize = 0x2040;
    const OW_PAL_DATA_AT: usize = 0x2080;
    const OW_ENTRY_SHARED_AT: usize = 0x2100;
    const OW_ENTRY_UNIQUE_AT: usize = 0x2200;
    const OW_FRAMES_SHARED_AT: usize = 0x2300;
    const OW_FRAMES_UNIQUE_AT: usize = 0x2320;
    const OW_TILES_SHARED_AT: usize = 0x2400;
    const OW_TILES_UNIQUE_AT: usize = 0x2600;
    const OW_TAG_SHARED: u16 = 0x1100;
    const OW_TAG_UNIQUE: u16 = 0x1101;

    fn put16(rom: &mut [u8], at: usize, value: u16) {
        rom[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn point_to(rom: &mut [u8], at: usize, target: usize) {
        let addr = GBA_ROM_BASE_ADDR + u32::try_from(target).expect("offset");
        rom[at..at + 4].copy_from_slice(&addr.to_le_bytes());
    }

    fn base_palette_bytes() -> Vec<u8> {
        let mut raw = vec![0u8; 32];
        // Index 1 = red, 2 = green, 3 = blue.
        for (i, colour) in [0x001Fu16, 0x03E0, 0x7C00].into_iter().enumerate() {
            let off = 2 + i * 2;
            raw[off..off + 2].copy_from_slice(&colour.to_le_bytes());
        }
        raw
    }

    fn apply_patches(rom: &[u8], patches: &[BytePatch]) -> Vec<u8> {
        let mut out = rom.to_vec();
        for patch in patches {
            let end = patch.offset + patch.bytes.len();
            out[patch.offset..end].copy_from_slice(&patch.bytes);
        }
        out
    }

    fn base64_encode(input: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
        for chunk in input.chunks(3) {
            let b0 = u32::from(chunk[0]);
            let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
            let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
            let triple = (b0 << 16) | (b1 << 8) | b2;
            out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
            out.push(if chunk.len() > 1 {
                TABLE[((triple >> 6) & 0x3F) as usize] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                TABLE[(triple & 0x3F) as usize] as char
            } else {
                '='
            });
        }
        out
    }

    fn make_rgba_png_base64(width: u32, height: u32, rgba: &[u8]) -> String {
        let mut buf = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut buf, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().expect("png header");
            writer.write_image_data(rgba).expect("png data");
        }
        base64_encode(&buf)
    }

    fn sprite_fixture(with_free_space: bool) -> (Vec<u8>, Gen3Adapter, String) {
        let mut rom = vec![0u8; ROM_LEN];
        rom[0xA0..0xAC].copy_from_slice(b"SPRITE TEST ");
        rom[0xAC..0xB0].copy_from_slice(b"BSPT");
        rom[0xB0..0xB2].copy_from_slice(b"01");
        rom[0xB2] = 0x96;
        let sum = rom[0xA0..=0xBC]
            .iter()
            .fold(0u8, |acc, &b| acc.wrapping_add(b));
        rom[0xBD] = 0u8.wrapping_sub(sum.wrapping_add(0x19));
        rom[FREE_START..FREE_END].fill(DEFAULT_FREE_SPACE_FILL_BYTE);

        // Populate CompressedTiles ("trainers", 64x64, 3 entries; slots 1 & 2 share initial blobs).
        let pal_lz = compress_lz77(&base_palette_bytes(), true).expect("compress pal");
        let tiles_0 = compress_lz77(&encode_4bpp(&vec![1u8; 64 * 64], 64, 64).expect("t0"), true)
            .expect("lz t0");
        let tiles_12 = compress_lz77(
            &encode_4bpp(&vec![2u8; 64 * 64], 64, 64).expect("t12"),
            true,
        )
        .expect("lz t12");

        let mut cursor = TRAINER_DATA_AT;
        let pal_off = cursor;
        rom[cursor..cursor + pal_lz.len()].copy_from_slice(&pal_lz);
        cursor = (cursor + pal_lz.len() + 3) & !3;
        let t0_off = cursor;
        rom[cursor..cursor + tiles_0.len()].copy_from_slice(&tiles_0);
        cursor = (cursor + tiles_0.len() + 3) & !3;
        let t12_off = cursor;
        rom[cursor..cursor + tiles_12.len()].copy_from_slice(&tiles_12);

        for idx in 0..3usize {
            let pic_entry = TRAINER_PICS_AT + idx * 8;
            let pal_entry = TRAINER_PALS_AT + idx * 8;
            point_to(&mut rom, pic_entry, if idx == 0 { t0_off } else { t12_off });
            put16(&mut rom, pic_entry + 4, 2048);
            put16(&mut rom, pic_entry + 6, idx as u16);
            point_to(&mut rom, pal_entry, pal_off);
            put16(&mut rom, pal_entry + 4, idx as u16);
        }

        // Populate ObjectSprites ("map_people", 16x32, 3 entries; slots 0 & 1 share entry & frames).
        let base_pal = base_palette_bytes();
        rom[OW_PAL_DATA_AT..OW_PAL_DATA_AT + 32].copy_from_slice(&base_pal);
        rom[OW_PAL_DATA_AT + 32..OW_PAL_DATA_AT + 64].copy_from_slice(&base_pal);
        point_to(&mut rom, OW_PALS_AT, OW_PAL_DATA_AT);
        put16(&mut rom, OW_PALS_AT + 4, OW_TAG_SHARED);
        point_to(&mut rom, OW_PALS_AT + 8, OW_PAL_DATA_AT + 32);
        put16(&mut rom, OW_PALS_AT + 12, OW_TAG_UNIQUE);

        let ow_tiles_shared = encode_4bpp(&vec![1u8; 16 * 32], 16, 32).expect("ow shared");
        let ow_tiles_unique = encode_4bpp(&vec![3u8; 16 * 32], 16, 32).expect("ow unique");
        rom[OW_TILES_SHARED_AT..OW_TILES_SHARED_AT + ow_tiles_shared.len()]
            .copy_from_slice(&ow_tiles_shared);
        rom[OW_TILES_UNIQUE_AT..OW_TILES_UNIQUE_AT + ow_tiles_unique.len()]
            .copy_from_slice(&ow_tiles_unique);

        point_to(&mut rom, OW_FRAMES_SHARED_AT, OW_TILES_SHARED_AT);
        put16(&mut rom, OW_FRAMES_SHARED_AT + 4, 256);
        point_to(&mut rom, OW_FRAMES_UNIQUE_AT, OW_TILES_UNIQUE_AT);
        put16(&mut rom, OW_FRAMES_UNIQUE_AT + 4, 256);

        for (entry_at, tag, frames_at) in [
            (OW_ENTRY_SHARED_AT, OW_TAG_SHARED, OW_FRAMES_SHARED_AT),
            (OW_ENTRY_UNIQUE_AT, OW_TAG_UNIQUE, OW_FRAMES_UNIQUE_AT),
        ] {
            put16(&mut rom, entry_at, 0xFFFF);
            put16(&mut rom, entry_at + 2, tag);
            put16(&mut rom, entry_at + 8, 16);
            put16(&mut rom, entry_at + 10, 32);
            point_to(&mut rom, entry_at + 28, frames_at);
        }

        // Slots 0 and 1 share OW_ENTRY_SHARED_AT; slot 2 uses OW_ENTRY_UNIQUE_AT.
        point_to(&mut rom, OW_SPRITES_AT, OW_ENTRY_SHARED_AT);
        point_to(&mut rom, OW_SPRITES_AT + 4, OW_ENTRY_SHARED_AT);
        point_to(&mut rom, OW_SPRITES_AT + 8, OW_ENTRY_UNIQUE_AT);

        let header = GbaPlatformAdapter::new()
            .probe_header(&rom)
            .expect("probe header");

        let mut picture_sets = BTreeMap::new();
        picture_sets.insert(
            "trainers".to_string(),
            PictureSetConfig::CompressedTiles(CompressedTiles {
                pictures: TRAINER_PICS_AT,
                palettes: TRAINER_PALS_AT,
                count: 3,
                width: 64,
                height: 64,
            }),
        );
        picture_sets.insert(
            "map_people".to_string(),
            PictureSetConfig::ObjectSprites(ObjectSprites {
                sprites: OW_SPRITES_AT,
                count: 3,
                palettes: OW_PALS_AT,
                palette_count: 2,
            }),
        );

        let free_space = if with_free_space {
            vec![FreeSpaceRange {
                start: FREE_START,
                end: FREE_END,
                fill_byte: DEFAULT_FREE_SPACE_FILL_BYTE,
                guard_bytes: 16,
            }]
        } else {
            Vec::new()
        };

        let profile = Gen3Profile {
            id: "synthetic-sprite-import".into(),
            title: "Synthetic Sprite Import".into(),
            game_code: "BSPT".into(),
            base_sha256: header.sha256.clone(),
            signatures: crate::adapters::gen3_engine::Signatures {
                rom_size: ROM_LEN,
                checks: vec![
                    crate::adapters::gen3_engine::SignatureCheck {
                        name: "game_code".into(),
                        offset: 0xAC,
                        expected_hex: "42535054".into(),
                    },
                    crate::adapters::gen3_engine::SignatureCheck {
                        name: "fixed_value".into(),
                        offset: 0xB2,
                        expected_hex: "96".into(),
                    },
                ],
            },
            free_space,
            tables: crate::adapters::gen3_engine::ProfileTables {
                maps: None,
                map_events: None,
                records: BTreeMap::new(),
            },
            name_lists: BTreeMap::new(),
            picture_sets,
        };
        let adapter = Gen3Adapter::from_profile(profile).expect("build sprite adapter");
        (rom, adapter, header.sha256)
    }

    #[test]
    fn import_compressed_trainer_sprite_png_repoints_and_matches_preview() {
        let (base_rom, adapter, base_sha) = sprite_fixture(true);
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };
        let before_slot2 = adapter.picture(&base_rom, "trainers", 2).expect("slot 2");

        // 64x64 RGBA pattern with transparent border and 2 new opaque colors.
        let mut rgba = vec![0u8; 64 * 64 * 4];
        for y in 0..64usize {
            for x in 0..64usize {
                let off = (y * 64 + x) * 4;
                if x < 8 || y < 8 {
                    rgba[off..off + 4].copy_from_slice(&[0, 0, 0, 0]);
                } else if (x + y) % 2 == 0 {
                    rgba[off..off + 4].copy_from_slice(&[248, 128, 16, 255]);
                } else {
                    rgba[off..off + 4].copy_from_slice(&[32, 200, 240, 255]);
                }
            }
        }
        let spec = AssetSpec {
            input: AssetInput::PngBase64(make_rgba_png_base64(64, 64, &rgba)),
            palette_mode: PaletteMode::IndexedExact,
            vram_safe_lz77: true,
        };

        let plan = adapter
            .import_sprite(&base_rom, "trainers", 1, &spec, Some(prov))
            .expect("import compressed trainer sprite");

        assert!((FREE_START..FREE_END).contains(&plan.tiles_offset));
        assert_eq!(plan.tiles_offset % DEFAULT_FREE_SPACE_ALIGN, 0);
        let pal_off = plan.palette_offset.expect("new palette allocated");
        assert!((FREE_START..FREE_END).contains(&pal_off));
        assert_eq!(pal_off % DEFAULT_FREE_SPACE_ALIGN, 0);

        let patched = apply_patches(&base_rom, &plan.patches);
        let header = GbaPlatformAdapter::new()
            .probe_header(&patched)
            .expect("probe patched");
        assert!(adapter
            .match_rom_with_base(&header, &patched, Some(prov))
            .is_matched());

        // Exact hardware-quantized RGBA preview parity with ROM readback.
        let decoded = adapter.picture(&patched, "trainers", 1).expect("read back");
        assert_eq!(decoded, plan.preview);
        // Copy-on-move: slot 2 shared original data with slot 1 and must stay untouched.
        assert_eq!(
            adapter.picture(&patched, "trainers", 2).expect("slot 2"),
            before_slot2
        );

        // Second import into slot 0 allocates non-overlapping free space and preserves slot 1.
        let plan2 = adapter
            .import_sprite(&patched, "trainers", 0, &spec, Some(prov))
            .expect("second sprite import");
        let patched2 = apply_patches(&patched, &plan2.patches);
        assert_eq!(
            adapter.picture(&patched2, "trainers", 1).expect("slot 1"),
            plan.preview
        );
        assert_eq!(
            adapter.picture(&patched2, "trainers", 0).expect("slot 0"),
            plan2.preview
        );
    }

    #[test]
    fn import_overworld_object_sprite_uncompressed_with_copy_on_move_and_preserve_palette() {
        let (base_rom, adapter, base_sha) = sprite_fixture(true);
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };
        let before_slot1 = adapter.picture(&base_rom, "map_people", 1).expect("slot 1");

        // Read existing palette and edit slot 0 with PreservePalette.
        let existing_pal = adapter
            .picture_palette(&base_rom, "map_people", 0)
            .expect("read existing palette");
        assert_eq!(existing_pal.len(), 16);
        let pal_rgba = decode_bgr555_palette(&base_palette_bytes()).expect("decode base pal");

        let mut rgba = vec![0u8; 16 * 32 * 4];
        for y in 0..32usize {
            for x in 0..16usize {
                let off = (y * 16 + x) * 4;
                let color_idx = if y < 8 { 0 } else { ((x / 4 + y / 8) % 3) + 1 };
                rgba[off..off + 4].copy_from_slice(&pal_rgba[color_idx * 4..color_idx * 4 + 4]);
            }
        }
        let preserve_spec = AssetSpec {
            input: AssetInput::Rgba {
                width: 16,
                height: 32,
                bytes: rgba,
            },
            palette_mode: PaletteMode::PreservePalette {
                palette_bgr555: existing_pal,
            },
            vram_safe_lz77: true,
        };

        let plan = adapter
            .import_sprite(&base_rom, "map_people", 0, &preserve_spec, Some(prov))
            .expect("import overworld sprite with PreservePalette");

        // Uncompressed 16x32 4bpp tiles = 256 bytes, and unchanged palette is not repointed.
        assert_eq!(plan.palette_offset, None);
        let tile_patch = plan
            .patches
            .iter()
            .find(|p| p.offset == plan.tiles_offset)
            .expect("tile payload patch");
        assert_eq!(tile_patch.bytes.len(), 16 * 32 / 2);

        let patched = apply_patches(&base_rom, &plan.patches);
        let header = GbaPlatformAdapter::new()
            .probe_header(&patched)
            .expect("probe patched");
        assert!(adapter
            .match_rom_with_base(&header, &patched, Some(prov))
            .is_matched());

        // Slot 0 matches preview; slot 1 (which shared entry/frames) stays untouched.
        assert_eq!(
            adapter.picture(&patched, "map_people", 0).expect("slot 0"),
            plan.preview
        );
        assert_eq!(
            adapter.picture(&patched, "map_people", 1).expect("slot 1"),
            before_slot1
        );

        // Now import a new palette into slot 2 (unique palette tag) via Quantize.
        let mut new_rgba = vec![0u8; 16 * 32 * 4];
        for px in new_rgba.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[200, 40, 220, 255]);
        }
        let new_pal_spec = AssetSpec {
            input: AssetInput::PngBase64(make_rgba_png_base64(16, 32, &new_rgba)),
            palette_mode: PaletteMode::Quantize,
            vram_safe_lz77: true,
        };
        let plan2 = adapter
            .import_sprite(&patched, "map_people", 2, &new_pal_spec, Some(prov))
            .expect("import overworld sprite with new palette");
        let pal_off = plan2.palette_offset.expect("palette repointed");
        let pal_patch = plan2
            .patches
            .iter()
            .find(|p| p.offset == pal_off)
            .expect("palette payload patch");
        assert_eq!(pal_patch.bytes.len(), 32);

        let patched2 = apply_patches(&patched, &plan2.patches);
        assert_eq!(
            adapter.picture(&patched2, "map_people", 2).expect("slot 2"),
            plan2.preview
        );
    }

    #[test]
    fn import_sprite_rejects_dimension_mismatch_with_structured_diagnostic() {
        let (base_rom, adapter, base_sha) = sprite_fixture(true);
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };

        // 32x32 into 64x64 trainer slot.
        let wrong_trainer = AssetSpec {
            input: AssetInput::Rgba {
                width: 32,
                height: 32,
                bytes: vec![0u8; 32 * 32 * 4],
            },
            palette_mode: PaletteMode::IndexedExact,
            vram_safe_lz77: true,
        };
        let err = adapter
            .import_sprite(&base_rom, "trainers", 0, &wrong_trainer, Some(prov))
            .expect_err("reject 32x32 for 64x64 slot");
        let SpriteImportError::Diagnostics(diags) = err else {
            panic!("expected Diagnostics, got {err:?}");
        };
        assert_eq!(diags[0].code, "SPRITE_DIMENSION_MISMATCH");
        assert_eq!(diags[0].severity, DiagnosticSeverity::Error);
        assert!(diags[0].suggested_fix.is_some());
        assert_eq!(
            diags[0]
                .constraints
                .get("expected_width")
                .map(String::as_str),
            Some("64")
        );
        assert_eq!(
            diags[0].constraints.get("actual_width").map(String::as_str),
            Some("32")
        );

        // 16x16 into 16x32 overworld sprite slot.
        let wrong_ow = AssetSpec {
            input: AssetInput::Rgba {
                width: 16,
                height: 16,
                bytes: vec![0u8; 16 * 16 * 4],
            },
            palette_mode: PaletteMode::IndexedExact,
            vram_safe_lz77: true,
        };
        let err = adapter
            .import_sprite(&base_rom, "map_people", 0, &wrong_ow, Some(prov))
            .expect_err("reject 16x16 for 16x32 slot");
        let SpriteImportError::Diagnostics(diags) = err else {
            panic!("expected Diagnostics, got {err:?}");
        };
        assert_eq!(diags[0].code, "SPRITE_DIMENSION_MISMATCH");
        assert!(diags[0].suggested_fix.is_some());
    }

    #[test]
    fn import_sprite_fails_closed_on_unverified_rom_oob_pointers_and_unconfigured_free_space() {
        let (base_rom, adapter, base_sha) = sprite_fixture(true);
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };
        let valid_spec = AssetSpec {
            input: AssetInput::Rgba {
                width: 64,
                height: 64,
                bytes: vec![0u8; 64 * 64 * 4],
            },
            palette_mode: PaletteMode::IndexedExact,
            vram_safe_lz77: true,
        };

        // 1. Unverified ROM (mutated without BaseProvenance).
        let mut unverified = base_rom.clone();
        unverified[0x0100] ^= 0xFF;
        let err = adapter
            .import_sprite(&unverified, "trainers", 0, &valid_spec, None)
            .expect_err("reject unverified ROM");
        assert!(matches!(
            err,
            SpriteImportError::Adapter(AdapterError::DowngradedToLayer1(_))
        ));

        // 2. OOB pointer in picture table.
        let mut oob_rom = base_rom.clone();
        oob_rom[TRAINER_PICS_AT..TRAINER_PICS_AT + 4]
            .copy_from_slice(&0x09FF_FFF0u32.to_le_bytes());
        assert!(adapter
            .import_sprite(&oob_rom, "trainers", 0, &valid_spec, Some(prov))
            .is_err());

        // 3. Descendant pointer moved outside declared free_space (arbitrary repoint).
        let mut rogue_repoint = base_rom.clone();
        let rogue_off = 0x5000usize;
        let pal_lz = compress_lz77(&base_palette_bytes(), true).expect("lz");
        rogue_repoint[rogue_off..rogue_off + pal_lz.len()].copy_from_slice(&pal_lz);
        point_to(&mut rogue_repoint, TRAINER_PALS_AT, rogue_off);
        assert!(adapter
            .import_sprite(&rogue_repoint, "trainers", 0, &valid_spec, Some(prov))
            .is_err());

        // 4. Unknown picture set / out-of-range ID.
        assert!(matches!(
            adapter.import_sprite(&base_rom, "missing", 0, &valid_spec, Some(prov)),
            Err(SpriteImportError::Adapter(
                AdapterError::UnknownPicture { .. }
            ))
        ));
        assert!(matches!(
            adapter.import_sprite(&base_rom, "trainers", 99, &valid_spec, Some(prov)),
            Err(SpriteImportError::Adapter(
                AdapterError::UnknownPicture { .. }
            ))
        ));

        // 5. Unconfigured free_space fails closed with FREE_SPACE_UNCONFIGURED.
        let (no_fs_rom, no_fs_adapter, no_fs_sha) = sprite_fixture(false);
        let no_fs_prov = BaseProvenance {
            sha256: &no_fs_sha,
            rom: &no_fs_rom,
        };
        let err = no_fs_adapter
            .import_sprite(&no_fs_rom, "trainers", 0, &valid_spec, Some(no_fs_prov))
            .expect_err("reject unconfigured free space");
        let SpriteImportError::Diagnostics(diags) = err else {
            panic!("expected Diagnostics, got {err:?}");
        };
        assert_eq!(diags[0].code, "FREE_SPACE_UNCONFIGURED");
    }

    #[test]
    fn verify_rom_advertises_asset_import_only_when_picture_sets_and_free_space_configured() {
        let (rom_fs, adapter_fs, _) = sprite_fixture(true);
        let header_fs = GbaPlatformAdapter::new()
            .probe_header(&rom_fs)
            .expect("probe");
        let ProfileMatch::Matched { capabilities, .. } = adapter_fs.match_rom(&header_fs, &rom_fs)
        else {
            panic!("expected Matched");
        };
        assert!(capabilities
            .iter()
            .any(|c| c.kind == CapabilityKind::AssetImport && c.available));

        let (rom_no_fs, adapter_no_fs, _) = sprite_fixture(false);
        let header_no_fs = GbaPlatformAdapter::new()
            .probe_header(&rom_no_fs)
            .expect("probe");
        let ProfileMatch::Matched { capabilities, .. } =
            adapter_no_fs.match_rom(&header_no_fs, &rom_no_fs)
        else {
            panic!("expected Matched");
        };
        assert!(!capabilities
            .iter()
            .any(|c| c.kind == CapabilityKind::AssetImport));
    }

    #[test]
    fn import_object_sprite_rejects_palette_change_on_shared_palette_tag() {
        let (base_rom, adapter, base_sha) = sprite_fixture(true);
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };
        let mut new_rgba = vec![0u8; 16 * 32 * 4];
        for px in new_rgba.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[200, 40, 220, 255]);
        }
        let spec = AssetSpec {
            input: AssetInput::Rgba {
                width: 16,
                height: 32,
                bytes: new_rgba,
            },
            palette_mode: PaletteMode::Quantize,
            vram_safe_lz77: true,
        };

        // Slot 0 shares OW_TAG_SHARED with slot 1, so replacing its palette must fail closed.
        let err = adapter
            .import_sprite(&base_rom, "map_people", 0, &spec, Some(prov))
            .expect_err("reject palette replacement on shared palette tag");
        let SpriteImportError::Diagnostics(diags) = err else {
            panic!("expected Diagnostics, got {err:?}");
        };
        assert_eq!(diags[0].code, "SHARED_PALETTE_TAG");
        assert_eq!(diags[0].severity, DiagnosticSeverity::Error);
        assert!(diags[0]
            .suggested_fix
            .as_deref()
            .is_some_and(|fix| fix.contains("PreservePalette")));
    }

    #[test]
    fn import_shared_multiframe_object_sprite_preserves_remaining_frame_descriptors() {
        let (mut base_rom, mut adapter, _) = sprite_fixture(true);
        // Add frame 1 and frame 2 descriptors right after frame 0 at OW_FRAMES_SHARED_AT.
        let frame1_tiles = 0x2800usize;
        let frame2_tiles = 0x2A00usize;
        base_rom[frame1_tiles..frame1_tiles + 256].fill(0x22);
        base_rom[frame2_tiles..frame2_tiles + 256].fill(0x33);
        point_to(&mut base_rom, OW_FRAMES_SHARED_AT + 8, frame1_tiles);
        put16(&mut base_rom, OW_FRAMES_SHARED_AT + 12, 256);
        point_to(&mut base_rom, OW_FRAMES_SHARED_AT + 16, frame2_tiles);
        put16(&mut base_rom, OW_FRAMES_SHARED_AT + 20, 256);
        // Add a valid anims table referencing frames 0, 1, 2 terminated by 0xFFFF.
        let anims_table_at = 0x2C00usize;
        let anim0_at = 0x2C10usize;
        point_to(&mut base_rom, anims_table_at, anim0_at);
        put16(&mut base_rom, anim0_at, 0);
        put16(&mut base_rom, anim0_at + 4, 1);
        put16(&mut base_rom, anim0_at + 8, 2);
        put16(&mut base_rom, anim0_at + 12, 0xFFFF);
        point_to(&mut base_rom, OW_ENTRY_SHARED_AT + 24, anims_table_at);

        let base_sha = GbaPlatformAdapter::new()
            .probe_header(&base_rom)
            .expect("probe")
            .sha256;
        let mut profile = adapter.profile().clone();
        profile.base_sha256 = base_sha.clone();
        adapter = Gen3Adapter::from_profile(profile).expect("rebuild adapter");
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };

        let orig_frame1 = base_rom[OW_FRAMES_SHARED_AT + 8..OW_FRAMES_SHARED_AT + 16].to_vec();
        let orig_frame2 = base_rom[OW_FRAMES_SHARED_AT + 16..OW_FRAMES_SHARED_AT + 24].to_vec();
        let before_slot1 = adapter.picture(&base_rom, "map_people", 1).expect("slot 1");

        let existing_pal = adapter
            .picture_palette(&base_rom, "map_people", 0)
            .expect("palette");
        let pal_rgba = decode_bgr555_palette(&base_palette_bytes()).expect("decode pal");
        let mut rgba = vec![0u8; 16 * 32 * 4];
        for px in rgba.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&pal_rgba[8..12]);
        }
        let spec = AssetSpec {
            input: AssetInput::Rgba {
                width: 16,
                height: 32,
                bytes: rgba,
            },
            palette_mode: PaletteMode::PreservePalette {
                palette_bgr555: existing_pal,
            },
            vram_safe_lz77: true,
        };

        let plan = adapter
            .import_sprite(&base_rom, "map_people", 0, &spec, Some(prov))
            .expect("detach shared multi-frame sprite");
        let patched = apply_patches(&base_rom, &plan.patches);

        let header = GbaPlatformAdapter::new()
            .probe_header(&patched)
            .expect("probe patched");
        assert!(adapter
            .match_rom_with_base(&header, &patched, Some(prov))
            .is_matched());
        assert_eq!(
            adapter.picture(&patched, "map_people", 0).expect("slot 0"),
            plan.preview
        );
        assert_eq!(
            adapter.picture(&patched, "map_people", 1).expect("slot 1"),
            before_slot1
        );

        // Verify detached frame table preserved frame 1 and frame 2 descriptors byte-for-byte.
        let PictureSetConfig::ObjectSprites(ow_cfg) = &adapter.profile().picture_sets["map_people"]
        else {
            panic!("expected ObjectSprites");
        };
        let detached = ow_cfg
            .resolve_sprite(&patched, 0)
            .expect("resolve detached slot 0");
        assert_ne!(detached.entry_offset, OW_ENTRY_SHARED_AT);
        assert_ne!(detached.frames_offset, OW_FRAMES_SHARED_AT);
        assert_eq!(
            &patched[detached.frames_offset + 8..detached.frames_offset + 16],
            orig_frame1.as_slice()
        );
        assert_eq!(
            &patched[detached.frames_offset + 16..detached.frames_offset + 24],
            orig_frame2.as_slice()
        );
    }

    #[test]
    fn import_shared_object_sprite_fails_closed_when_frame_table_exceeds_safe_bound() {
        let (mut base_rom, mut adapter, _) = sprite_fixture(true);
        // Point shared entry's frames to a region with 65 valid frame descriptors (> 64 bound).
        let huge_frames_at = 0x3000usize;
        for k in 0..65usize {
            let at = huge_frames_at + k * 8;
            point_to(&mut base_rom, at, OW_TILES_SHARED_AT);
            put16(&mut base_rom, at + 4, 256);
        }
        point_to(&mut base_rom, OW_ENTRY_SHARED_AT + 28, huge_frames_at);

        let base_sha = GbaPlatformAdapter::new()
            .probe_header(&base_rom)
            .expect("probe")
            .sha256;
        let mut profile = adapter.profile().clone();
        profile.base_sha256 = base_sha.clone();
        adapter = Gen3Adapter::from_profile(profile).expect("rebuild adapter");
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };

        let existing_pal = adapter
            .picture_palette(&base_rom, "map_people", 0)
            .expect("palette");
        let spec = AssetSpec {
            input: AssetInput::Rgba {
                width: 16,
                height: 32,
                bytes: vec![0u8; 16 * 32 * 4],
            },
            palette_mode: PaletteMode::PreservePalette {
                palette_bgr555: existing_pal,
            },
            vram_safe_lz77: true,
        };
        let err = adapter
            .import_sprite(&base_rom, "map_people", 0, &spec, Some(prov))
            .expect_err("reject unbounded frame table");
        let SpriteImportError::Diagnostics(diags) = err else {
            panic!("expected Diagnostics, got {err:?}");
        };
        assert_eq!(diags[0].code, "SPRITE_FRAME_TABLE_UNVERIFIED");
        assert!(diags[0].suggested_fix.is_some());
    }

    #[test]
    fn import_detached_object_sprite_twice_in_a_row_succeeds_and_passes_provenance() {
        let (base_rom, adapter, base_sha) = sprite_fixture(true);
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };
        let before_slot1 = adapter.picture(&base_rom, "map_people", 1).expect("slot 1");
        let existing_pal = adapter
            .picture_palette(&base_rom, "map_people", 0)
            .expect("palette");
        let pal_rgba = decode_bgr555_palette(&base_palette_bytes()).expect("decode pal");

        let make_spec = |color_idx: usize| {
            let mut rgba = vec![0u8; 16 * 32 * 4];
            for px in rgba.as_chunks_mut::<4>().0 {
                px.copy_from_slice(&pal_rgba[color_idx * 4..color_idx * 4 + 4]);
            }
            AssetSpec {
                input: AssetInput::Rgba {
                    width: 16,
                    height: 32,
                    bytes: rgba,
                },
                palette_mode: PaletteMode::PreservePalette {
                    palette_bgr555: existing_pal.clone(),
                },
                vram_safe_lz77: true,
            }
        };

        // First import detaches shared slot 0 into free_space.
        let plan1 = adapter
            .import_sprite(&base_rom, "map_people", 0, &make_spec(2), Some(prov))
            .expect("first import into shared slot 0");
        let patched1 = apply_patches(&base_rom, &plan1.patches);
        let header1 = GbaPlatformAdapter::new()
            .probe_header(&patched1)
            .expect("probe patched1");
        assert!(adapter
            .match_rom_with_base(&header1, &patched1, Some(prov))
            .is_matched());
        assert_eq!(
            adapter
                .picture(&patched1, "map_people", 0)
                .expect("slot 0 v1"),
            plan1.preview
        );

        // Second import into the same already-detached slot 0 must also succeed cleanly.
        let plan2 = adapter
            .import_sprite(&patched1, "map_people", 0, &make_spec(3), Some(prov))
            .expect("second import into already-detached slot 0");
        let patched2 = apply_patches(&patched1, &plan2.patches);
        let header2 = GbaPlatformAdapter::new()
            .probe_header(&patched2)
            .expect("probe patched2");
        assert!(adapter
            .match_rom_with_base(&header2, &patched2, Some(prov))
            .is_matched());
        assert_eq!(
            adapter
                .picture(&patched2, "map_people", 0)
                .expect("slot 0 v2"),
            plan2.preview
        );
        assert_ne!(plan1.preview, plan2.preview);
        assert_eq!(
            adapter.picture(&patched2, "map_people", 1).expect("slot 1"),
            before_slot1
        );
    }

    #[test]
    fn import_compressed_multiframe_sprite_preserves_trailing_frames() {
        let (mut base_rom, mut adapter, _) = sprite_fixture(true);
        let frame0_orig = encode_4bpp(&vec![1u8; 64 * 64], 64, 64).expect("frame 0");
        let frame1_indices: Vec<u8> = (0..64 * 64).map(|i| ((i % 3) + 1) as u8).collect();
        let frame1_orig = encode_4bpp(&frame1_indices, 64, 64).expect("frame 1");
        let mut two_frames = Vec::with_capacity(frame0_orig.len() + frame1_orig.len());
        two_frames.extend_from_slice(&frame0_orig);
        two_frames.extend_from_slice(&frame1_orig);
        let two_frames_lz = compress_lz77(&two_frames, true).expect("compress 2 frames");

        let multiframe_off = 0x4000usize;
        base_rom[multiframe_off..multiframe_off + two_frames_lz.len()]
            .copy_from_slice(&two_frames_lz);
        point_to(&mut base_rom, TRAINER_PICS_AT, multiframe_off);

        let base_sha = GbaPlatformAdapter::new()
            .probe_header(&base_rom)
            .expect("probe")
            .sha256;
        let mut profile = adapter.profile().clone();
        profile.base_sha256 = base_sha.clone();
        adapter = Gen3Adapter::from_profile(profile).expect("rebuild adapter");
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };

        let mut new_frame0_rgba = vec![0u8; 64 * 64 * 4];
        for px in new_frame0_rgba.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[240, 80, 32, 255]);
        }
        let spec = AssetSpec {
            input: AssetInput::Rgba {
                width: 64,
                height: 64,
                bytes: new_frame0_rgba,
            },
            palette_mode: PaletteMode::IndexedExact,
            vram_safe_lz77: true,
        };

        let plan = adapter
            .import_sprite(&base_rom, "trainers", 0, &spec, Some(prov))
            .expect("import frame 0 of multi-frame compressed sprite");
        let patched = apply_patches(&base_rom, &plan.patches);
        assert_eq!(
            adapter.picture(&patched, "trainers", 0).expect("slot 0"),
            plan.preview
        );

        let decompressed =
            decompress_lz77(&patched, plan.tiles_offset).expect("decompress repointed tiles");
        assert_eq!(decompressed.len(), frame0_orig.len() + frame1_orig.len());
        assert_eq!(&decompressed[frame0_orig.len()..], frame1_orig.as_slice());
    }

    #[test]
    fn import_object_sprite_fails_closed_when_trailing_frame_pointer_is_tampered() {
        let (mut base_rom, mut adapter, _) = sprite_fixture(true);
        let frame1_tiles = 0x2800usize;
        base_rom[frame1_tiles..frame1_tiles + 256].fill(0x22);
        point_to(&mut base_rom, OW_FRAMES_SHARED_AT + 8, frame1_tiles);
        put16(&mut base_rom, OW_FRAMES_SHARED_AT + 12, 256);

        let base_sha = GbaPlatformAdapter::new()
            .probe_header(&base_rom)
            .expect("probe")
            .sha256;
        let mut profile = adapter.profile().clone();
        profile.base_sha256 = base_sha.clone();
        adapter = Gen3Adapter::from_profile(profile).expect("rebuild adapter");
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };

        // Tamper frame 1's tile pointer to an unrelated rev-0 offset outside free_space.
        let mut tampered = base_rom.clone();
        let rogue_tiles = 0x2E00usize;
        tampered[rogue_tiles..rogue_tiles + 256].fill(0x11);
        point_to(&mut tampered, OW_FRAMES_SHARED_AT + 8, rogue_tiles);

        let header = GbaPlatformAdapter::new()
            .probe_header(&tampered)
            .expect("probe tampered");
        assert!(!adapter
            .match_rom_with_base(&header, &tampered, Some(prov))
            .is_matched());

        let existing_pal = adapter
            .picture_palette(&base_rom, "map_people", 0)
            .expect("palette");
        let spec = AssetSpec {
            input: AssetInput::Rgba {
                width: 16,
                height: 32,
                bytes: vec![0u8; 16 * 32 * 4],
            },
            palette_mode: PaletteMode::PreservePalette {
                palette_bgr555: existing_pal,
            },
            vram_safe_lz77: true,
        };
        let err = adapter
            .import_sprite(&tampered, "map_people", 0, &spec, Some(prov))
            .expect_err("reject tampered trailing frame pointer");
        assert!(matches!(
            err,
            SpriteImportError::Adapter(AdapterError::DowngradedToLayer1(_))
        ));
    }

    #[test]
    fn import_object_sprite_rejects_frame_descriptor_size_mismatch() {
        let (mut base_rom, mut adapter, _) = sprite_fixture(true);
        // Declare 512 bytes in frame 0 descriptor for a 16x32 (256-byte) sprite.
        put16(&mut base_rom, OW_FRAMES_UNIQUE_AT + 4, 512);

        let base_sha = GbaPlatformAdapter::new()
            .probe_header(&base_rom)
            .expect("probe")
            .sha256;
        let mut profile = adapter.profile().clone();
        profile.base_sha256 = base_sha.clone();
        adapter = Gen3Adapter::from_profile(profile).expect("rebuild adapter");
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };

        let existing_pal = adapter
            .picture_palette(&base_rom, "map_people", 2)
            .expect("palette");
        let spec = AssetSpec {
            input: AssetInput::Rgba {
                width: 16,
                height: 32,
                bytes: vec![0u8; 16 * 32 * 4],
            },
            palette_mode: PaletteMode::PreservePalette {
                palette_bgr555: existing_pal,
            },
            vram_safe_lz77: true,
        };
        let err = adapter
            .import_sprite(&base_rom, "map_people", 2, &spec, Some(prov))
            .expect_err("reject declared frame size larger than 4bpp allocation");
        let SpriteImportError::Diagnostics(diags) = err else {
            panic!("expected Diagnostics, got {err:?}");
        };
        assert_eq!(diags[0].code, "SPRITE_FRAME_SIZE_MISMATCH");
        assert_eq!(diags[0].severity, DiagnosticSeverity::Error);
        assert!(diags[0].suggested_fix.is_some());
    }

    #[test]
    fn verify_rom_fails_closed_when_object_sprite_entry_anims_pointer_is_tampered() {
        let (base_rom, adapter, base_sha) = sprite_fixture(true);
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };

        // Tamper entry offset 24..28 (anims pointer) to another in-bounds table.
        let mut tampered = base_rom.clone();
        let rogue_anims_table = 0x2C00usize;
        let rogue_anim0 = 0x2C10usize;
        point_to(&mut tampered, rogue_anims_table, rogue_anim0);
        put16(&mut tampered, rogue_anim0, 0);
        put16(&mut tampered, rogue_anim0 + 4, 0xFFFF);
        point_to(&mut tampered, OW_ENTRY_UNIQUE_AT + 24, rogue_anims_table);

        let header = GbaPlatformAdapter::new()
            .probe_header(&tampered)
            .expect("probe tampered");
        assert!(!adapter
            .match_rom_with_base(&header, &tampered, Some(prov))
            .is_matched());

        let existing_pal = adapter
            .picture_palette(&base_rom, "map_people", 2)
            .expect("palette");
        let spec = AssetSpec {
            input: AssetInput::Rgba {
                width: 16,
                height: 32,
                bytes: vec![0u8; 16 * 32 * 4],
            },
            palette_mode: PaletteMode::PreservePalette {
                palette_bgr555: existing_pal,
            },
            vram_safe_lz77: true,
        };
        let err = adapter
            .import_sprite(&tampered, "map_people", 2, &spec, Some(prov))
            .expect_err("reject tampered anims pointer");
        assert!(matches!(
            err,
            SpriteImportError::Adapter(AdapterError::DowngradedToLayer1(_))
        ));
    }

    #[test]
    fn verify_rom_fails_closed_when_inplace_compressed_tiles_grow_past_base_span() {
        let (base_rom, adapter, base_sha) = sprite_fixture(true);
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };

        // Overwrite trainer slot 1's in-place LZ77 stream (the last blob in TRAINER_DATA_AT, so
        // PictureReader::open still succeeds) at the exact same rev-0 pointer with a longer stream.
        let PictureSetConfig::CompressedTiles(cfg) = &adapter.profile().picture_sets["trainers"]
        else {
            panic!("expected CompressedTiles");
        };
        let orig_tiles_off = cfg.tiles_at(&base_rom, 1).expect("orig tiles off");
        let (_, orig_len) = decompress_lz77_with_len(&base_rom, orig_tiles_off).expect("orig len");
        let noisy_indices: Vec<u8> = (0..64 * 64)
            .map(|i| (((i * 7) ^ (i >> 3)) & 0x0F) as u8)
            .collect();
        let noisy_tiles = encode_4bpp(&noisy_indices, 64, 64).expect("noisy 4bpp");
        let longer_lz = compress_lz77(&noisy_tiles, true).expect("longer lz77");
        assert!(longer_lz.len() > orig_len);

        let mut grown = base_rom.clone();
        grown[orig_tiles_off..orig_tiles_off + longer_lz.len()].copy_from_slice(&longer_lz);
        assert!(adapter.picture(&grown, "trainers", 1).is_ok());

        let header = GbaPlatformAdapter::new()
            .probe_header(&grown)
            .expect("probe grown");
        assert!(!adapter
            .match_rom_with_base(&header, &grown, Some(prov))
            .is_matched());

        let spec = AssetSpec {
            input: AssetInput::Rgba {
                width: 64,
                height: 64,
                bytes: vec![0u8; 64 * 64 * 4],
            },
            palette_mode: PaletteMode::IndexedExact,
            vram_safe_lz77: true,
        };
        let err = adapter
            .import_sprite(&grown, "trainers", 1, &spec, Some(prov))
            .expect_err("reject in-place compressed tile growth");
        assert!(matches!(
            err,
            SpriteImportError::Adapter(AdapterError::DowngradedToLayer1(_))
        ));
    }

    #[test]
    fn verify_rom_fails_closed_when_object_sprite_anim_table_entry_is_tampered() {
        let (mut base_rom, mut adapter, _) = sprite_fixture(true);
        let anims_table_at = 0x2C00usize;
        let anim0_at = 0x2C10usize;
        let rogue_anim_at = 0x2C40usize;
        point_to(&mut base_rom, anims_table_at, anim0_at);
        put16(&mut base_rom, anim0_at, 0);
        put16(&mut base_rom, anim0_at + 4, 0xFFFF);
        point_to(&mut base_rom, OW_ENTRY_UNIQUE_AT + 24, anims_table_at);

        let base_sha = GbaPlatformAdapter::new()
            .probe_header(&base_rom)
            .expect("probe")
            .sha256;
        let mut profile = adapter.profile().clone();
        profile.base_sha256 = base_sha.clone();
        adapter = Gen3Adapter::from_profile(profile).expect("rebuild adapter");
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };

        // Tamper the first pointer inside the animation table to another in-bounds stream.
        let mut tampered = base_rom.clone();
        put16(&mut tampered, rogue_anim_at, 0);
        put16(&mut tampered, rogue_anim_at + 4, 0xFFFF);
        point_to(&mut tampered, anims_table_at, rogue_anim_at);

        let header = GbaPlatformAdapter::new()
            .probe_header(&tampered)
            .expect("probe tampered");
        assert!(!adapter
            .match_rom_with_base(&header, &tampered, Some(prov))
            .is_matched());

        let existing_pal = adapter
            .picture_palette(&base_rom, "map_people", 2)
            .expect("palette");
        let spec = AssetSpec {
            input: AssetInput::Rgba {
                width: 16,
                height: 32,
                bytes: vec![0u8; 16 * 32 * 4],
            },
            palette_mode: PaletteMode::PreservePalette {
                palette_bgr555: existing_pal,
            },
            vram_safe_lz77: true,
        };
        let err = adapter
            .import_sprite(&tampered, "map_people", 2, &spec, Some(prov))
            .expect_err("reject tampered animation-table pointer");
        assert!(matches!(
            err,
            SpriteImportError::Adapter(AdapterError::DowngradedToLayer1(_))
        ));
    }

    #[test]
    fn verify_rom_fails_closed_when_one_sprite_loses_marker_and_another_repoints_outside_free_space(
    ) {
        let (base_rom, adapter, base_sha) = sprite_fixture(true);
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };

        // Damage slot 0/1's sprite marker while repointing slot 2 to unverified rev-0 data.
        let mut tampered = base_rom.clone();
        put16(&mut tampered, OW_ENTRY_SHARED_AT, 0x0000);
        let rogue_tiles = 0x2E00usize;
        tampered[rogue_tiles..rogue_tiles + 256].fill(0x11);
        point_to(&mut tampered, OW_FRAMES_UNIQUE_AT, rogue_tiles);

        let header = GbaPlatformAdapter::new()
            .probe_header(&tampered)
            .expect("probe tampered");
        assert!(!adapter
            .match_rom_with_base(&header, &tampered, Some(prov))
            .is_matched());

        let existing_pal = adapter
            .picture_palette(&base_rom, "map_people", 2)
            .expect("palette");
        let spec = AssetSpec {
            input: AssetInput::Rgba {
                width: 16,
                height: 32,
                bytes: vec![0u8; 16 * 32 * 4],
            },
            palette_mode: PaletteMode::PreservePalette {
                palette_bgr555: existing_pal,
            },
            vram_safe_lz77: true,
        };
        let err = adapter
            .import_sprite(&tampered, "map_people", 2, &spec, Some(prov))
            .expect_err("reject damaged set with unverified repoint");
        assert!(matches!(
            err,
            SpriteImportError::Adapter(AdapterError::DowngradedToLayer1(_))
        ));
    }

    #[test]
    fn import_overlapping_frame_table_sprite_detaches_without_modifying_other_sprites_frame() {
        let (mut base_rom, mut adapter, _) = sprite_fixture(true);
        // Give slot 0 a 2-frame table at OW_FRAMES_SHARED_AT (+0 = frame 0, +8 = frame 1),
        // and point slot 2 (unique entry) to OW_FRAMES_SHARED_AT + 8 (overlapping slot 0's frame 1).
        let shared_frame1_tiles = 0x2800usize;
        base_rom[shared_frame1_tiles..shared_frame1_tiles + 256].fill(0x22);
        point_to(&mut base_rom, OW_FRAMES_SHARED_AT + 8, shared_frame1_tiles);
        put16(&mut base_rom, OW_FRAMES_SHARED_AT + 12, 256);
        // Point slot 2's entry frames pointer to OW_FRAMES_SHARED_AT + 8.
        point_to(
            &mut base_rom,
            OW_ENTRY_UNIQUE_AT + 28,
            OW_FRAMES_SHARED_AT + 8,
        );

        let base_sha = GbaPlatformAdapter::new()
            .probe_header(&base_rom)
            .expect("probe")
            .sha256;
        let mut profile = adapter.profile().clone();
        profile.base_sha256 = base_sha.clone();
        adapter = Gen3Adapter::from_profile(profile).expect("rebuild adapter");
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };

        let orig_a_frame1 = base_rom[OW_FRAMES_SHARED_AT + 8..OW_FRAMES_SHARED_AT + 16].to_vec();
        let existing_pal = adapter
            .picture_palette(&base_rom, "map_people", 2)
            .expect("palette");
        let pal_rgba = decode_bgr555_palette(&base_palette_bytes()).expect("decode pal");
        let mut rgba = vec![0u8; 16 * 32 * 4];
        for px in rgba.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&pal_rgba[12..16]);
        }
        let spec = AssetSpec {
            input: AssetInput::Rgba {
                width: 16,
                height: 32,
                bytes: rgba,
            },
            palette_mode: PaletteMode::PreservePalette {
                palette_bgr555: existing_pal,
            },
            vram_safe_lz77: true,
        };

        let plan = adapter
            .import_sprite(&base_rom, "map_people", 2, &spec, Some(prov))
            .expect("import into overlapping slot 2 must detach");
        let patched = apply_patches(&base_rom, &plan.patches);

        // Slot 0's frame 1 descriptor at OW_FRAMES_SHARED_AT + 8 must be untouched.
        assert_eq!(
            &patched[OW_FRAMES_SHARED_AT + 8..OW_FRAMES_SHARED_AT + 16],
            orig_a_frame1.as_slice()
        );
        let PictureSetConfig::ObjectSprites(ow_cfg) = &adapter.profile().picture_sets["map_people"]
        else {
            panic!("expected ObjectSprites");
        };
        let slot2 = ow_cfg.resolve_sprite(&patched, 2).expect("resolve slot 2");
        assert_ne!(slot2.frames_offset, OW_FRAMES_SHARED_AT + 8);
        assert_eq!(
            adapter.picture(&patched, "map_people", 2).expect("slot 2"),
            plan.preview
        );
        let header = GbaPlatformAdapter::new()
            .probe_header(&patched)
            .expect("probe patched");
        assert!(adapter
            .match_rom_with_base(&header, &patched, Some(prov))
            .is_matched());
    }

    #[test]
    fn verify_rom_fails_closed_when_object_sprite_palette_tags_are_swapped() {
        let (base_rom, adapter, base_sha) = sprite_fixture(true);
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };

        // Swap palette tags at OW_PALS_AT + 4 and OW_PALS_AT + 12.
        let mut tampered = base_rom.clone();
        put16(&mut tampered, OW_PALS_AT + 4, OW_TAG_UNIQUE);
        put16(&mut tampered, OW_PALS_AT + 12, OW_TAG_SHARED);

        let header = GbaPlatformAdapter::new()
            .probe_header(&tampered)
            .expect("probe tampered");
        assert!(!adapter
            .match_rom_with_base(&header, &tampered, Some(prov))
            .is_matched());
    }

    #[test]
    fn verify_rom_fails_closed_when_non_default_anim_table_entry_is_tampered() {
        let (mut base_rom, mut adapter, _) = sprite_fixture(true);
        let anims_table_at = 0x2C00usize;
        let anim0_at = 0x2C20usize;
        let anim1_at = 0x2C30usize;
        let rogue_anim_at = 0x2C40usize;
        point_to(&mut base_rom, anims_table_at, anim0_at);
        point_to(&mut base_rom, anims_table_at + 4, anim1_at);
        put16(&mut base_rom, anim0_at, 0);
        put16(&mut base_rom, anim0_at + 4, 0xFFFF);
        put16(&mut base_rom, anim1_at, 0);
        put16(&mut base_rom, anim1_at + 4, 0xFFFF);
        point_to(&mut base_rom, OW_ENTRY_UNIQUE_AT + 24, anims_table_at);

        let base_sha = GbaPlatformAdapter::new()
            .probe_header(&base_rom)
            .expect("probe")
            .sha256;
        let mut profile = adapter.profile().clone();
        profile.base_sha256 = base_sha.clone();
        adapter = Gen3Adapter::from_profile(profile).expect("rebuild adapter");
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };

        // Tamper anims[1] to point to another in-bounds stream.
        let mut tampered = base_rom.clone();
        put16(&mut tampered, rogue_anim_at, 0);
        put16(&mut tampered, rogue_anim_at + 4, 0xFFFF);
        point_to(&mut tampered, anims_table_at + 4, rogue_anim_at);

        let header = GbaPlatformAdapter::new()
            .probe_header(&tampered)
            .expect("probe tampered");
        assert!(!adapter
            .match_rom_with_base(&header, &tampered, Some(prov))
            .is_matched());
    }

    #[test]
    fn import_sprite_with_adjacent_animation_table_does_not_spill_into_neighbor() {
        let (mut base_rom, mut adapter, _) = sprite_fixture(true);
        // Give shared slot 0/1 (Sprite A) 1 frame and a 1-entry anim table at 0x2C00..0x2C04.
        // Immediately adjacent at 0x2C04..0x2C08, put slot 2 (Sprite B)'s anim table referencing
        // frame 1 (Sprite B has 2 frames). Importing into Sprite A must NOT spill into 0x2C04.
        let frame1_b_tiles = 0x2800usize;
        base_rom[frame1_b_tiles..frame1_b_tiles + 256].fill(0x22);
        point_to(&mut base_rom, OW_FRAMES_UNIQUE_AT + 8, frame1_b_tiles);
        put16(&mut base_rom, OW_FRAMES_UNIQUE_AT + 12, 256);

        let anims_a = 0x2C00usize;
        let anims_b = 0x2C04usize;
        let anim_a0 = 0x2C20usize;
        let anim_b0 = 0x2C30usize;
        point_to(&mut base_rom, anims_a, anim_a0);
        point_to(&mut base_rom, anims_b, anim_b0);
        put16(&mut base_rom, anim_a0, 0);
        put16(&mut base_rom, anim_a0 + 4, 0xFFFF);
        put16(&mut base_rom, anim_b0, 1);
        put16(&mut base_rom, anim_b0 + 4, 0xFFFF);
        point_to(&mut base_rom, OW_ENTRY_SHARED_AT + 24, anims_a);
        point_to(&mut base_rom, OW_ENTRY_UNIQUE_AT + 24, anims_b);

        let base_sha = GbaPlatformAdapter::new()
            .probe_header(&base_rom)
            .expect("probe")
            .sha256;
        let mut profile = adapter.profile().clone();
        profile.base_sha256 = base_sha.clone();
        adapter = Gen3Adapter::from_profile(profile).expect("rebuild adapter");
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };

        let existing_pal = adapter
            .picture_palette(&base_rom, "map_people", 0)
            .expect("palette");
        let spec = AssetSpec {
            input: AssetInput::Rgba {
                width: 16,
                height: 32,
                bytes: vec![0u8; 16 * 32 * 4],
            },
            palette_mode: PaletteMode::PreservePalette {
                palette_bgr555: existing_pal,
            },
            vram_safe_lz77: true,
        };
        let plan = adapter
            .import_sprite(&base_rom, "map_people", 0, &spec, Some(prov))
            .expect("sprite A with adjacent anim table imports cleanly");
        let patched = apply_patches(&base_rom, &plan.patches);
        let header = GbaPlatformAdapter::new()
            .probe_header(&patched)
            .expect("probe patched");
        assert!(adapter
            .match_rom_with_base(&header, &patched, Some(prov))
            .is_matched());
    }

    #[test]
    fn verify_rom_fails_closed_when_unverified_frame_table_descriptor_mutates() {
        let (mut base_rom, mut adapter, _) = sprite_fixture(true);
        // Point slot 2 to a >64-frame table so verified_frame_table_len(base) returns Err.
        let huge_frames_at = 0x3000usize;
        for k in 0..65usize {
            let at = huge_frames_at + k * 8;
            point_to(&mut base_rom, at, OW_TILES_UNIQUE_AT);
            put16(&mut base_rom, at + 4, 256);
        }
        point_to(&mut base_rom, OW_ENTRY_UNIQUE_AT + 28, huge_frames_at);

        let base_sha = GbaPlatformAdapter::new()
            .probe_header(&base_rom)
            .expect("probe")
            .sha256;
        let mut profile = adapter.profile().clone();
        profile.base_sha256 = base_sha.clone();
        adapter = Gen3Adapter::from_profile(profile).expect("rebuild adapter");
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };

        // Enlarge frame 0's declared size in a descendant ROM: must fail closed.
        let mut tampered = base_rom.clone();
        put16(&mut tampered, huge_frames_at + 4, 512);
        let header = GbaPlatformAdapter::new()
            .probe_header(&tampered)
            .expect("probe tampered");
        assert!(!adapter
            .match_rom_with_base(&header, &tampered, Some(prov))
            .is_matched());
    }

    #[test]
    fn import_object_sprite_detects_sharing_across_multiple_picture_sets() {
        let (base_rom, base_adapter, base_sha) = sprite_fixture(true);
        // Split map_people into two separate 1-sprite ObjectSprites sets that both reference
        // OW_ENTRY_SHARED_AT (and OW_TAG_SHARED).
        let mut profile = base_adapter.profile().clone();
        profile.picture_sets.remove("map_people");
        profile.picture_sets.insert(
            "overworld_a".to_string(),
            PictureSetConfig::ObjectSprites(ObjectSprites {
                sprites: OW_SPRITES_AT,
                count: 1,
                palettes: OW_PALS_AT,
                palette_count: 2,
            }),
        );
        profile.picture_sets.insert(
            "overworld_b".to_string(),
            PictureSetConfig::ObjectSprites(ObjectSprites {
                sprites: OW_SPRITES_AT + 4,
                count: 1,
                palettes: OW_PALS_AT,
                palette_count: 2,
            }),
        );
        let adapter = Gen3Adapter::from_profile(profile).expect("rebuild split sets adapter");
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };

        let before_b = adapter.picture(&base_rom, "overworld_b", 0).expect("set b");

        // Changing palette on overworld_a must fail closed because overworld_b shares the tag.
        let mut new_pal_rgba = vec![0u8; 16 * 32 * 4];
        for px in new_pal_rgba.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[200, 40, 220, 255]);
        }
        let err = adapter
            .import_sprite(
                &base_rom,
                "overworld_a",
                0,
                &AssetSpec {
                    input: AssetInput::Rgba {
                        width: 16,
                        height: 32,
                        bytes: new_pal_rgba,
                    },
                    palette_mode: PaletteMode::Quantize,
                    vram_safe_lz77: true,
                },
                Some(prov),
            )
            .expect_err("reject palette change shared with another picture set");
        let SpriteImportError::Diagnostics(diags) = err else {
            panic!("expected Diagnostics, got {err:?}");
        };
        assert_eq!(diags[0].code, "SHARED_PALETTE_TAG");

        // PreservePalette import into overworld_a must detach without modifying overworld_b.
        let existing_pal = adapter
            .picture_palette(&base_rom, "overworld_a", 0)
            .expect("palette");
        let pal_rgba = decode_bgr555_palette(&base_palette_bytes()).expect("decode pal");
        let mut rgba = vec![0u8; 16 * 32 * 4];
        for px in rgba.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&pal_rgba[8..12]);
        }
        let plan = adapter
            .import_sprite(
                &base_rom,
                "overworld_a",
                0,
                &AssetSpec {
                    input: AssetInput::Rgba {
                        width: 16,
                        height: 32,
                        bytes: rgba,
                    },
                    palette_mode: PaletteMode::PreservePalette {
                        palette_bgr555: existing_pal,
                    },
                    vram_safe_lz77: true,
                },
                Some(prov),
            )
            .expect("detach overworld_a across sets");
        let patched = apply_patches(&base_rom, &plan.patches);
        assert_eq!(
            adapter.picture(&patched, "overworld_a", 0).expect("set a"),
            plan.preview
        );
        assert_eq!(
            adapter.picture(&patched, "overworld_b", 0).expect("set b"),
            before_b
        );
    }

    #[test]
    fn import_unshared_object_sprite_fails_closed_when_frame_table_exceeds_safe_bound() {
        let (mut base_rom, mut adapter, _) = sprite_fixture(true);
        // Point unique slot 2 to a >64-frame table: direct-repoint path must also fail closed.
        let huge_frames_at = 0x3000usize;
        for k in 0..65usize {
            let at = huge_frames_at + k * 8;
            point_to(&mut base_rom, at, OW_TILES_UNIQUE_AT);
            put16(&mut base_rom, at + 4, 256);
        }
        point_to(&mut base_rom, OW_ENTRY_UNIQUE_AT + 28, huge_frames_at);

        let base_sha = GbaPlatformAdapter::new()
            .probe_header(&base_rom)
            .expect("probe")
            .sha256;
        let mut profile = adapter.profile().clone();
        profile.base_sha256 = base_sha.clone();
        adapter = Gen3Adapter::from_profile(profile).expect("rebuild adapter");
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };

        let existing_pal = adapter
            .picture_palette(&base_rom, "map_people", 2)
            .expect("palette");
        let spec = AssetSpec {
            input: AssetInput::Rgba {
                width: 16,
                height: 32,
                bytes: vec![0u8; 16 * 32 * 4],
            },
            palette_mode: PaletteMode::PreservePalette {
                palette_bgr555: existing_pal,
            },
            vram_safe_lz77: true,
        };
        let err = adapter
            .import_sprite(&base_rom, "map_people", 2, &spec, Some(prov))
            .expect_err("reject unshared >64-frame sprite");
        let SpriteImportError::Diagnostics(diags) = err else {
            panic!("expected Diagnostics, got {err:?}");
        };
        assert_eq!(diags[0].code, "SPRITE_FRAME_TABLE_UNVERIFIED");
        assert!(diags[0].suggested_fix.is_some());
    }

    #[test]
    fn game_adapter_stage_asset_imports_sprite_and_surfaces_structured_diagnostics() {
        use crate::sdk::EntityId;

        let (base_rom, adapter, base_sha) = sprite_fixture(true);
        let prov = BaseProvenance {
            sha256: &base_sha,
            rom: &base_rom,
        };

        // 1. Valid 64x64 trainer sprite import through GameAdapter::stage_asset.
        let mut rgba = vec![0u8; 64 * 64 * 4];
        for px in rgba.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[240, 120, 16, 255]);
        }
        let spec = AssetSpec {
            input: AssetInput::PngBase64(make_rgba_png_base64(64, 64, &rgba)),
            palette_mode: PaletteMode::IndexedExact,
            vram_safe_lz77: true,
        };
        let expected_preview = adapter
            .import_sprite(&base_rom, "trainers", 1, &spec, Some(prov))
            .expect("import_sprite")
            .preview;

        let staged = GameAdapter::stage_asset(
            &adapter,
            &base_rom,
            "trainers",
            Some(&EntityId::from("1")),
            &spec,
            Some(prov),
        )
        .expect("stage_asset succeeds");
        assert_eq!(staged.resolved_id, "1");
        assert!(staged.diagnostics.is_empty());
        assert!(!staged.patches.is_empty());

        let patched = apply_patches(&base_rom, &staged.patches);
        let header = GbaPlatformAdapter::new()
            .probe_header(&patched)
            .expect("probe patched");
        assert!(adapter
            .match_rom_with_base(&header, &patched, Some(prov))
            .is_matched());
        assert_eq!(
            adapter.picture(&patched, "trainers", 1).expect("read back"),
            expected_preview
        );

        // 2. Dimension mismatch surfaces structured SPRITE_DIMENSION_MISMATCH in diagnostics.
        let bad_dim = AssetSpec {
            input: AssetInput::Rgba {
                width: 32,
                height: 32,
                bytes: vec![0u8; 32 * 32 * 4],
            },
            palette_mode: PaletteMode::IndexedExact,
            vram_safe_lz77: true,
        };
        let mismatch = GameAdapter::stage_asset(
            &adapter,
            &base_rom,
            "trainers",
            Some(&EntityId::from("1")),
            &bad_dim,
            Some(prov),
        )
        .expect("returns structured diagnostics");
        assert!(mismatch.patches.is_empty());
        assert_eq!(mismatch.diagnostics[0].code, "SPRITE_DIMENSION_MISMATCH");

        // 3. Missing or non-canonical slot id returns INVALID_ASSET_ID diagnostic.
        for bad_id in [
            None,
            Some(EntityId::from("01")),
            Some(EntityId::from("abc")),
        ] {
            let res = GameAdapter::stage_asset(
                &adapter,
                &base_rom,
                "trainers",
                bad_id.as_ref(),
                &spec,
                Some(prov),
            )
            .expect("returns INVALID_ASSET_ID diagnostic");
            assert!(res.patches.is_empty());
            assert_eq!(res.diagnostics[0].code, "INVALID_ASSET_ID");
        }

        // 4. Adapter without free_space fails closed with UnsupportedCapability(AssetImport).
        let (no_fs_rom, no_fs_adapter, no_fs_sha) = sprite_fixture(false);
        let no_fs_prov = BaseProvenance {
            sha256: &no_fs_sha,
            rom: &no_fs_rom,
        };
        let err = GameAdapter::stage_asset(
            &no_fs_adapter,
            &no_fs_rom,
            "trainers",
            Some(&EntityId::from("0")),
            &spec,
            Some(no_fs_prov),
        )
        .expect_err("reject when AssetImport capability is not configured");
        assert!(matches!(
            err,
            AdapterError::UnsupportedCapability {
                capability: CapabilityKind::AssetImport,
                ..
            }
        ));
    }
}
