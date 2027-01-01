//! A map's own settings in `map.json`.

use std::collections::BTreeMap;

use serde_json::Value;

use super::edit::Edits;
use super::problem::keep;
use super::source::{whole_file, Source};
use super::values::{
    as_bool, cannot_place, field, names, read_only, symbol, unknown_entity, unknown_field,
};
use crate::sdk::*;

/// Field, `map.json` key, label, and the names it takes.
const SETTINGS: &[(&str, &str, &str, &[&str])] = &[
    ("music", "music", "Music", &["MUS_"]),
    (
        "region_map_section_id",
        "region_map_section",
        "Region section",
        &["MAPSEC_"],
    ),
    ("weather", "weather", "Weather", &["WEATHER_"]),
    ("map_type", "map_type", "Type", &["MAP_TYPE_"]),
    (
        "battle_scene",
        "battle_scene",
        "Battle scene",
        &["MAP_BATTLE_SCENE_"],
    ),
];

const SWITCHES: &[(&str, &str)] = &[
    ("requires_flash", "Dark"),
    ("allow_cycling", "Cycling allowed"),
    ("allow_escaping", "Escaping allowed"),
    ("allow_running", "Running allowed"),
    ("show_map_name", "Shows its name"),
];

pub(super) fn schema(can_edit: bool) -> EntitySchema {
    let mut fields = vec![
        read_only(field("folder", "Folder", names())),
        read_only(field("layout_id", "Layout", names())),
    ];
    fields.extend(
        SETTINGS
            .iter()
            .map(|(name, _, label, _)| field(name, label, names())),
    );
    fields.extend(
        SWITCHES
            .iter()
            .map(|(name, label)| field(name, label, FieldType::Bool)),
    );
    let mut operations = vec![SchemaOperation::Read];
    operations.extend(can_edit.then_some(SchemaOperation::Update));
    EntitySchema {
        id: "maps".into(),
        label: "Maps".into(),
        fields,
        operations,
        creation_template: None,
        members: None,
    }
}

pub(super) fn list(source: &Source<'_>) -> WorkspaceResult<Vec<EntitySummary>> {
    let summary = |map: &super::source::MapFile| EntitySummary {
        id: EntityId(map.id.clone()),
        label: map.folder.clone(),
    };
    Ok(source.maps()?.iter().map(summary).collect())
}

pub(super) fn read(source: &Source<'_>, id: &EntityId) -> WorkspaceResult<EntityRecord> {
    let map = source.map(id.as_str())?;
    let map = map.ok_or_else(|| unknown_entity("maps", id.as_str()))?;
    let root = map.json().root()?;
    let mut fields = BTreeMap::from([("folder".to_string(), FieldValue::Text(map.folder.clone()))]);
    let layout = map.layout.clone().map(FieldValue::Text);
    fields.extend(layout.map(|layout| ("layout_id".to_string(), layout)));
    for (name, key, ..) in SETTINGS {
        let value = root.text(key).map(FieldValue::Text);
        fields.extend(value.map(|value| (name.to_string(), value)));
    }
    for (name, _) in SWITCHES {
        if let Some(Value::Bool(on)) = root.value(name) {
            fields.insert(name.to_string(), FieldValue::Bool(on));
        }
    }
    Ok(EntityRecord {
        schema_id: "maps".into(),
        id: id.clone(),
        fields,
    })
}

pub(super) fn update(
    source: &Source<'_>,
    id: &EntityId,
    changes: &BTreeMap<String, FieldValue>,
) -> WorkspaceResult<StagedFiles> {
    let map = source.map(id.as_str())?;
    let map = map.ok_or_else(|| unknown_entity("maps", id.as_str()))?;
    let json = map.json();
    let root = json.root()?;
    let (mut edits, mut problems) = (Edits::default(), Vec::new());
    for (name, value) in changes {
        let setting = SETTINGS.iter().find(|(n, ..)| n == name);
        let switch = SWITCHES.iter().find(|(n, _)| n == name);
        let (key, new) = match (setting, switch) {
            (Some((_, key, _, prefixes)), _) => (
                *key,
                keep(&mut problems, symbol(source, name, value, prefixes)).map(Value::from),
            ),
            (_, Some((key, _))) => {
                let on = as_bool(name, value);
                (*key, keep(&mut problems, on).map(Value::from))
            }
            // A setting this layout's maps don't have is as unknown as any other name.
            _ => ("", None),
        };
        if root.raw(key).is_none() {
            problems.push(unknown_field("maps", name));
        } else if let Some(new) = new.filter(|new| root.value(key).as_ref() != Some(new)) {
            json.set(&mut edits, &root, key, &new)
                .ok_or_else(|| cannot_place(&map.path))?;
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let text = edits
        .apply(&map.text)
        .ok_or_else(|| cannot_place(&map.path))?;
    let changed = text != map.text;
    Ok(StagedFiles {
        resolved_id: id.0.clone(),
        patches: changed
            .then(|| whole_file(&map.path, text))
            .into_iter()
            .collect(),
        diagnostics: Vec::new(),
    })
}
