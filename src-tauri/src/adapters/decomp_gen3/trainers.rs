//! Trainers, kept in a C table (`trainers.h`) or in the expansion's `trainers.party`.

use std::collections::BTreeMap;

use super::c_table::{find_entry, List, Table};
use super::c_value;
use super::edit::Edits;
use super::problem::{keep, line_of, unreadable};
use super::source::{scan, whole_file, Source};
use super::text::decode;
use super::trainer_party;
use super::values::*;
use crate::sdk::*;

const TABLE: &str = "src/data/trainers.h";
const NAME_LENGTH: i64 = 10;

/// How a value is written in both layouts.
#[derive(Debug, Clone, Copy)]
pub(super) enum Kind {
    Name,
    Symbol(&'static [&'static str]),
    Symbols(&'static [&'static str], usize),
    Switch,
    /// Shown, never changed.
    Shown,
}

pub(super) struct TrainerField {
    pub name: &'static str,
    label: &'static str,
    pub kind: Kind,
    /// The C field, or the line's key in a `.party` file.
    pub key: &'static str,
}

const fn of(
    name: &'static str,
    label: &'static str,
    kind: Kind,
    key: &'static str,
) -> TrainerField {
    TrainerField {
        name,
        label,
        kind,
        key,
    }
}

const MUSIC: &[&str] = &["TRAINER_ENCOUNTER_MUSIC_", "F_TRAINER_FEMALE"];
const AI: &[&str] = &["AI_SCRIPT_", "AI_FLAG_"];

const C_FIELDS: &[TrainerField] = &[
    of("trainer_name", "Name", Kind::Name, "trainerName"),
    of(
        "trainer_class",
        "Class",
        Kind::Symbol(&["TRAINER_CLASS_"]),
        "trainerClass",
    ),
    of(
        "trainer_pic",
        "Picture",
        Kind::Symbol(&["TRAINER_PIC_"]),
        "trainerPic",
    ),
    of(
        "encounter_music_gender",
        "Music and gender",
        Kind::Symbols(MUSIC, 2),
        "encounterMusic_gender",
    ),
    of("items", "Bag items", Kind::Symbols(&["ITEM_"], 4), "items"),
    of(
        "double_battle",
        "Double battle",
        Kind::Switch,
        "doubleBattle",
    ),
    of("ai_flags", "Battle AI", Kind::Symbols(AI, 32), "aiFlags"),
    of("party", "Party", Kind::Shown, "party"),
];

const PARTY_FIELDS: &[TrainerField] = &[
    of("trainer_name", "Name", Kind::Name, "Name"),
    of(
        "trainer_class",
        "Class",
        Kind::Symbol(&["TRAINER_CLASS_"]),
        "Class",
    ),
    of(
        "trainer_pic",
        "Picture",
        Kind::Symbol(&["TRAINER_PIC_", "TRAINER_PIC_FRONT_"]),
        "Pic",
    ),
    of(
        "encounter_music",
        "Encounter music",
        Kind::Symbol(&["TRAINER_ENCOUNTER_MUSIC_"]),
        "Music",
    ),
    of("items", "Bag items", Kind::Symbols(&["ITEM_"], 4), "Items"),
    of(
        "double_battle",
        "Double battle",
        Kind::Switch,
        "Double Battle",
    ),
    of("ai_flags", "Battle AI", Kind::Symbols(AI, 32), "AI"),
];

fn uses_party_file(source: &Source<'_>) -> bool {
    source.files.exists(trainer_party::PATH)
}

fn fields_of(source: &Source<'_>) -> &'static [TrainerField] {
    if uses_party_file(source) {
        PARTY_FIELDS
    } else {
        C_FIELDS
    }
}

pub(super) fn schema(source: &Source<'_>, can_edit: bool) -> EntitySchema {
    let descriptor = |f: &TrainerField| match f.kind {
        Kind::Name => field(
            f.name,
            f.label,
            FieldType::Text {
                max_len: NAME_LENGTH as usize,
            },
        ),
        Kind::Symbol(_) => field(f.name, f.label, names()),
        Kind::Symbols(_, most) => field(f.name, f.label, name_list(most)),
        Kind::Switch => field(f.name, f.label, FieldType::Bool),
        Kind::Shown => read_only(field(f.name, f.label, FieldType::Text { max_len: 256 })),
    };
    let mut operations = vec![SchemaOperation::Read];
    operations.extend(can_edit.then_some(SchemaOperation::Update));
    EntitySchema {
        id: "trainers".into(),
        label: "Trainers".into(),
        fields: fields_of(source).iter().map(descriptor).collect(),
        operations,
        creation_template: None,
        members: None,
    }
}

pub(super) fn list(source: &Source<'_>) -> WorkspaceResult<Vec<EntitySummary>> {
    let ids = if uses_party_file(source) {
        trainer_party::ids(&source.read(trainer_party::PATH)?)
    } else {
        let text = source.read(TABLE)?;
        let c = scan(TABLE, &text)?;
        let table = Table::find(&c, "gTrainers")?;
        table
            .list
            .entries
            .into_iter()
            .filter_map(|e| e.key)
            .collect()
    };
    let summary = |id: String| EntitySummary {
        label: id.clone(),
        id: EntityId(id),
    };
    Ok(ids.into_iter().map(summary).collect())
}

pub(super) fn read(source: &Source<'_>, id: &EntityId) -> WorkspaceResult<EntityRecord> {
    let found = records(source, vec![id.0.clone()])?.pop();
    found.ok_or_else(|| unknown_entity("trainers", id.as_str()))
}

/// Reads several trainers, and their file once.
pub(super) fn records(source: &Source<'_>, ids: Vec<String>) -> WorkspaceResult<Vec<EntityRecord>> {
    let mut all = Vec::with_capacity(ids.len());
    let mut add = |id: String, fields| {
        all.push(EntityRecord {
            schema_id: "trainers".into(),
            id: EntityId(id),
            fields,
        });
    };
    if uses_party_file(source) {
        let text = source.read(trainer_party::PATH)?;
        let parts = trainer_party::by_id(&text);
        for id in ids {
            let found = parts.get(&id).map_or(&[][..], Vec::as_slice);
            if let Some(fields) = trainer_party::read(source, &text, found, PARTY_FIELDS)? {
                add(id, fields);
            }
        }
        return Ok(all);
    }
    let text = source.read(TABLE)?;
    let c = scan(TABLE, &text)?;
    let table = Table::find(&c, "gTrainers")?;
    for id in ids {
        if let Some(entry) = table.entry(&id)? {
            let list = table.fields(entry)?;
            let value = |f: &TrainerField| Some((f.name.to_string(), read_c(&table, &list, f)?));
            add(id, C_FIELDS.iter().filter_map(value).collect());
        }
    }
    Ok(all)
}

pub(super) fn update(
    source: &Source<'_>,
    id: &EntityId,
    changes: &BTreeMap<String, FieldValue>,
) -> WorkspaceResult<StagedFiles> {
    let mut problems = Vec::new();
    let mut checked = Vec::new();
    for (name, value) in changes {
        let known = fields_of(source).iter().find(|f| f.name == name);
        let Some(field) = known.filter(|f| !matches!(f.kind, Kind::Shown)) else {
            problems.push(unknown_field("trainers", name));
            continue;
        };
        checked
            .extend(keep(&mut problems, check(source, field, value)).map(|value| (field, value)));
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let unknown = || unknown_entity("trainers", id.as_str());
    let (path, before, after) = if uses_party_file(source) {
        let text = source.read(trainer_party::PATH)?;
        let edits =
            trainer_party::update(source, &text, id.as_str(), &checked)?.ok_or_else(unknown)?;
        let after = edits.apply(&text);
        (trainer_party::PATH, text, after)
    } else {
        let text = source.read(TABLE)?;
        let edits = update_c(source, &text, id, &checked)?;
        let after = edits.apply(&text);
        (TABLE, text, after)
    };
    let after = after.ok_or_else(|| cannot_place(path))?;
    let changed = after != before;
    Ok(StagedFiles {
        resolved_id: id.0.clone(),
        patches: changed
            .then(|| whole_file(path, after))
            .into_iter()
            .collect(),
        diagnostics: Vec::new(),
    })
}

/// A value that has passed its checks and can be written in either layout.
pub(super) enum Checked {
    Name(String),
    Symbol(String),
    Symbols(Vec<String>),
    Switch(bool),
}

fn check(
    source: &Source<'_>,
    field: &TrainerField,
    value: &FieldValue,
) -> WorkspaceResult<Checked> {
    Ok(match field.kind {
        Kind::Name => {
            let longest = source
                .symbols()?
                .number("TRAINER_NAME_LENGTH")
                .unwrap_or(NAME_LENGTH);
            let longest = usize::try_from(longest).unwrap_or_default();
            let name = as_text(field.name, value)?;
            Checked::Name(
                source
                    .charmap()?
                    .encode_name(&path(field.name), name, longest)?,
            )
        }
        Kind::Symbol(prefixes) => Checked::Symbol(symbol(source, field.name, value, prefixes)?),
        Kind::Symbols(prefixes, most) => {
            let names = as_names(field.name, value)?;
            as_int(
                field.name,
                &FieldValue::U32(names.len() as u32),
                0,
                most as i64,
            )?;
            let (mut problems, mut all) = (Vec::new(), Vec::new());
            for name in names {
                let name = FieldValue::Text(name.into());
                all.extend(keep(
                    &mut problems,
                    symbol(source, field.name, &name, prefixes),
                ));
            }
            if !problems.is_empty() {
                return Err(problems);
            }
            Checked::Symbols(all)
        }
        Kind::Switch => Checked::Switch(as_bool(field.name, value)?),
        Kind::Shown => return Err(vec![unknown_field("trainers", field.name)]),
    })
}

fn read_c(table: &Table<'_, '_>, list: &List, field: &TrainerField) -> Option<FieldValue> {
    let entry = find_entry(table.source, list, field.key).ok()??;
    let (c, tokens) = (table.source, table.value_tokens(entry));
    Some(match field.kind {
        Kind::Name => FieldValue::Text(decode(c_value::text(c, tokens)?.1)),
        Kind::Symbol(_) => FieldValue::Text(c_value::name(c, tokens)?.into()),
        Kind::Shown => FieldValue::Text(table.text(entry).into()),
        Kind::Symbols(..) => {
            let names = c_value::names(c, tokens)?.into_iter();
            FieldValue::List(names.map(|n| FieldValue::Text(n.into())).collect())
        }
        Kind::Switch => FieldValue::Bool(c_value::switch(c, tokens)?),
    })
}

fn update_c(
    source: &Source<'_>,
    text: &str,
    id: &EntityId,
    changes: &[(&TrainerField, Checked)],
) -> WorkspaceResult<Edits> {
    let c = scan(TABLE, text)?;
    let table = Table::find_to_edit(source, &c, "gTrainers")?;
    let entry = table.entry_to_edit(source.symbols()?, id.as_str())?;
    let entry = entry.ok_or_else(|| unknown_entity("trainers", id.as_str()))?;
    let list = table.fields(entry)?;
    let (mut edits, mut problems) = (Edits::default(), Vec::new());
    for (field, value) in changes {
        let old = match find_entry(&c, &list, field.key) {
            Ok(old) => old,
            Err(found) => {
                problems.extend(found);
                continue;
            }
        };
        let Some(old) = old else {
            let why = format!("{id} doesn't set .{}", field.key);
            problems.push(unreadable(TABLE, line_of(text, entry.value.start), why));
            continue;
        };
        let raw = text.get(old.value.clone()).unwrap_or_default();
        // An expression says more than its names, and writing over it would lose the rest.
        if read_c(&table, &list, field).is_none() {
            let only = match field.kind {
                Kind::Name => "text in quotes",
                Kind::Symbol(_) => "one name",
                Kind::Switch => "TRUE or FALSE",
                Kind::Symbols(..) | Kind::Shown => "a list of names",
            };
            let why = format!("{} of {id} isn't just {only}", field.name);
            problems.push(unreadable(TABLE, line_of(text, old.value.start), why));
            continue;
        }
        let new = match value {
            Checked::Name(name) => format!("_(\"{name}\")"),
            Checked::Symbol(name) => name.clone(),
            Checked::Symbols(names) if raw.starts_with('{') => format!("{{{}}}", names.join(", ")),
            Checked::Symbols(names) if names.is_empty() => "0".into(),
            Checked::Symbols(names) => names.join(" | "),
            Checked::Switch(on) => if *on { "TRUE" } else { "FALSE" }.into(),
        };
        if new != raw {
            edits.replace(old.value.clone(), new);
        }
    }
    problems.is_empty().then_some(edits).ok_or(problems)
}
