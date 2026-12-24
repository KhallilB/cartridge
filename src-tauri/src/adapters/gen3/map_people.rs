//! What can be changed about a person on a map, and how far.

use std::collections::BTreeMap;

use crate::adapters::gen3::events::{
    parse_map_event_id, read_map_event, resolve_object_events, MapEventsConfig, OBJECT_EVENT_SIZE,
};
use crate::adapters::gen3::locate::OBJECT_EVENT_FIELDS;
use crate::adapters::gen3::map::*;
use crate::adapters::gen3::pictures::PictureSetConfig;
use crate::adapters::gen3_engine::{check_int_bounds, require_changes};
use crate::sdk::*;

/// The highest sprite number someone can be given, or `None` when the profile doesn't say.
fn last_look(cfg: &MapEventsConfig, sets: &BTreeMap<String, PictureSetConfig>) -> Option<i64> {
    let count = sets.get(cfg.sprite_picture.as_ref()?)?.count();
    let first_taken = cfg.runtime_sprites_from.map_or(256, usize::from);
    let last = count.min(first_taken).min(256).checked_sub(1)?;
    i64::try_from(last).ok()
}

pub(crate) fn map_events_schema(
    cfg: &MapEventsConfig,
    sets: &BTreeMap<String, PictureSetConfig>,
) -> EntitySchema {
    use FieldType::{EntityRef, Pointer, Text, U16, U32, U8};
    let open = |name, label, field_type, max| {
        let mut field = ro(name, label, field_type);
        field.constraints = FieldConstraints {
            min: Some(0),
            max,
            readonly: false,
        };
        field.display.group = Some("On the map".into());
        field
    };
    let last_look = last_look(cfg, sets);
    let mut look = open("graphics_id", "Look", U8, last_look);
    look.constraints.readonly = last_look.is_none();
    look.display.names = cfg.sprite_names.clone();
    look.display.picture = cfg.sprite_picture.clone();
    let mut fields = vec![
        look,
        // How far across and down depends on the map.
        open("x", "Across", U16, None),
        open("y", "Down", U16, None),
        open("trainer_range", "Sees", U16, Some(cfg.max_sight.into())),
    ];
    let target_schema = cfg.linked_trainer_schema.clone();
    let closed = [
        ("map_id", "Map ID", Text { max_len: 16 }),
        ("bank", "Map Bank", U8),
        ("map_index", "Map Index", U8),
        ("local_id", "Local ID", U8),
        ("elevation", "Elevation", U8),
        ("movement_type", "Movement Type", U8),
        ("trainer_type", "Trainer Type", U16),
        ("flag_id", "Flag ID", U16),
        ("script_ptr", "Script Pointer", Pointer),
        ("script_offset", "Script Offset", U32),
        (
            "linked_trainer",
            "Linked Trainer",
            EntityRef { target_schema },
        ),
    ];
    fields.extend(closed.map(|(name, label, field_type)| {
        let mut field = ro(name, label, field_type);
        field.display.technical = true;
        field
    }));
    EntitySchema {
        id: "map_events".into(),
        label: cfg.label.clone(),
        fields,
        operations: vec![SchemaOperation::Update],
        creation_template: None,
    }
}

/// The limits one person adds: their map's edges, and a sprite nobody can pick for them.
/// A map whose size can't be read adds no edges, and `stage_person` then refuses a move.
pub(crate) fn person_limits(
    rom: &[u8],
    maps: &MapTableConfig,
    cfg: &MapEventsConfig,
    person: &EntityRecord,
) -> BTreeMap<String, FieldLimit> {
    let up_to = |max: u32| FieldLimit {
        min: Some(0),
        max: Some(max.into()),
        reason: None,
    };
    let mut limits = BTreeMap::new();
    let layout = parse_map_event_id(&person.id, maps)
        .and_then(|(bank, index, _)| read_layout(rom, map_header(rom, maps, bank, index)?));
    if let Ok(layout) = layout {
        limits.insert("x".into(), up_to(layout.width.saturating_sub(1)));
        limits.insert("y".into(), up_to(layout.height.saturating_sub(1)));
    }
    if let Some(&FieldValue::U8(sprite)) = person.fields.get("graphics_id") {
        if cfg.runtime_sprites_from.is_some_and(|from| sprite >= from) {
            let only = Some(i64::from(sprite));
            let limit = FieldLimit {
                min: only,
                max: only,
                reason: Some("The game picks this while running".into()),
            };
            limits.insert("graphics_id".into(), limit);
        }
    }
    limits
}

/// Each change with its field, so the caller can name it. A value already there is never refused:
/// a map can borrow a bigger map's people, who then stand outside it.
pub(crate) fn stage_person<'e>(
    rom: &[u8],
    maps: &MapTableConfig,
    cfg: &MapEventsConfig,
    schema: &EntitySchema,
    trainer_count: usize,
    edit: &'e StagedEdit,
) -> Result<Vec<(&'e str, BytePatch)>, AdapterError> {
    require_changes(edit)?;
    let person = read_map_event(rom, maps, cfg, trainer_count, &edit.id)?;
    let (bank, index, nth) = parse_map_event_id(&edit.id, maps)?;
    let (first, _) = resolve_object_events(rom, maps, bank, index)?;
    let entry = add_off(first, nth.saturating_mul(OBJECT_EVENT_SIZE))?;
    let limits = person_limits(rom, maps, cfg, &person);

    let stage = |(name, value): (&'e String, &FieldValue)| {
        let refuse = |message: &str| AdapterError::ConstraintViolation {
            field: name.clone(),
            message: message.into(),
        };
        let unknown = || AdapterError::UnknownField {
            schema_id: edit.schema_id.clone(),
            field: name.clone(),
        };
        let field = schema.fields.iter().find(|f| f.name == *name);
        let field = field.ok_or_else(unknown)?;
        if field.constraints.readonly {
            return Err(refuse("can't be changed"));
        }
        let held = person.fields.get(name);
        let held = held.ok_or_else(|| refuse("only someone who fights on sight has this"))?;
        let (number, bytes) = match (&field.field_type, value) {
            (FieldType::U8, &FieldValue::U8(v)) => (i64::from(v), vec![v]),
            (FieldType::U16, &FieldValue::U16(v)) => (i64::from(v), v.to_le_bytes().to_vec()),
            (kind, _) => {
                return Err(AdapterError::TypeMismatch {
                    field: name.clone(),
                    expected: if *kind == FieldType::U8 { "u8" } else { "u16" },
                })
            }
        };
        if held != value {
            let limit = limits.get(name);
            if let Some(reason) = limit.and_then(|l| l.reason.as_ref()) {
                return Err(refuse(reason));
            }
            let bounds = &field.constraints;
            let (min, max) = limit.map_or((bounds.min, bounds.max), |l| (l.min, l.max));
            if max.is_none() {
                return Err(refuse("can't be changed, as this map's size can't be read"));
            }
            check_int_bounds(name, number, min, max)?;
        }
        let stored = OBJECT_EVENT_FIELDS.iter().find(|(f, ..)| f == name);
        let &(_, at, len) = stored.ok_or_else(unknown)?;
        if bytes.len() != len {
            return Err(codec(format!(
                "{name} is not stored in {} bytes",
                bytes.len()
            )));
        }
        let offset = add_off(entry, at)?;
        Ok((name.as_str(), BytePatch { offset, bytes }))
    };
    let mut patches = edit
        .changes
        .iter()
        .map(stage)
        .collect::<Result<Vec<_>, _>>()?;
    patches.sort_by_key(|(_, patch)| patch.offset);
    Ok(patches)
}

#[cfg(test)]
#[path = "map_people_test.rs"]
mod tests;
