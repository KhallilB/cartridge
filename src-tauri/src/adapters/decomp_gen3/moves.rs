//! Moves, kept in the expansion's `gMovesInfo` or in the older games' separate tables.

use std::collections::{BTreeMap, BTreeSet};

use super::battle_anims::{self, Anims};
use super::c_scan::{CSource, Token, TokenKind};
use super::c_table::{append, find_entry, List, Table};
use super::c_uses;
use super::c_value;
use super::commands::Commands;
use super::constants;
use super::edit::{indent_at, newline, Edits};
use super::layout::Flavor;
use super::moves_old;
use super::numbers::{parse_number, Numbers};
use super::problem::{keep, line_of, problem, unreadable, Details};
use super::script_write::text_lines;
use super::source::{scan, whole_file, Source};
use super::symbols::{Symbols, CONSTANTS_DIR};
use super::text::decode;
use super::values::*;
use super::write_out::Writer;
use crate::sdk::*;

pub(super) const NUMBERS: &str = "include/constants/moves.h";
pub(super) const COUNT: &str = "MOVES_COUNT";
pub(super) const INFO: &str = "src/data/moves_info.h";
const NAME_LENGTH: i64 = 12;
const LONGEST_DESCRIPTION: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Name,
    Description,
    Symbol(&'static [&'static str]),
    Number(i64, i64),
    /// `FLAG_` names joined with `|`.
    Flags,
    /// Fields of their own that are each `TRUE` or `FALSE`.
    Switches,
    Animation,
}

#[derive(Debug)]
pub(super) struct MoveField {
    pub name: &'static str,
    label: &'static str,
    pub key: &'static str,
    pub kind: Kind,
    /// What a new move has when it isn't given; it must be given when this is empty.
    default: &'static [&'static str],
}

const fn of(
    name: &'static str,
    label: &'static str,
    key: &'static str,
    kind: Kind,
    default: &'static [&'static str],
) -> MoveField {
    MoveField {
        name,
        label,
        key,
        kind,
        default,
    }
}

const NAME: MoveField = of("name", "Name", "name", Kind::Name, &[]);
const DESCRIPTION: MoveField = of(
    "description",
    "Description",
    "description",
    Kind::Description,
    &[],
);
const EFFECT: MoveField = of(
    "effect",
    "Effect",
    "effect",
    Kind::Symbol(&["EFFECT_"]),
    &[],
);
const POWER: MoveField = of("power", "Power", "power", Kind::Number(0, 255), &[]);
const TYPE: MoveField = of("move_type", "Type", "type", Kind::Symbol(&["TYPE_"]), &[]);
const ACCURACY: MoveField = of(
    "accuracy",
    "Accuracy",
    "accuracy",
    Kind::Number(0, 100),
    &[],
);
/// PP Up adds 3/5, and the game shows two digits.
const PP: MoveField = of("pp", "PP", "pp", Kind::Number(1, 61), &[]);
const TARGET: MoveField = of(
    "target",
    "Target",
    "target",
    Kind::Symbol(&["MOVE_TARGET_", "TARGET_"]),
    &["MOVE_TARGET_SELECTED", "TARGET_SELECTED"],
);
const PRIORITY: MoveField = of(
    "priority",
    "Priority",
    "priority",
    Kind::Number(-7, 7),
    &["0"],
);

/// In the order a new move is written.
const NEW: &[MoveField] = &[
    NAME,
    DESCRIPTION,
    EFFECT,
    POWER,
    TYPE,
    ACCURACY,
    PP,
    TARGET,
    PRIORITY,
    of(
        "category",
        "Category",
        "category",
        Kind::Symbol(&["DAMAGE_CATEGORY_"]),
        &[],
    ),
    of("flags", "Flags", "", Kind::Switches, &[""]),
    of(
        "animation",
        "Animation",
        "battleAnimScript",
        Kind::Animation,
        &[],
    ),
];

const OLD: &[MoveField] = &[
    NAME,
    DESCRIPTION,
    EFFECT,
    POWER,
    TYPE,
    ACCURACY,
    PP,
    of(
        "effect_chance",
        "Effect chance",
        "secondaryEffectChance",
        Kind::Number(0, 100),
        &["0"],
    ),
    TARGET,
    PRIORITY,
    of("flags", "Flags", "flags", Kind::Flags, &["0"]),
    of("animation", "Animation", "", Kind::Animation, &[]),
];

/// A value that has passed its checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Checked {
    /// Encoded for a C string.
    Text(String),
    Code(String),
    Switches(BTreeSet<String>),
}

pub(super) type Change = (&'static MoveField, Checked);

fn is_expansion(source: &Source<'_>) -> bool {
    source.layout.flavor == Flavor::Expansion
}

fn longest_name(source: &Source<'_>) -> WorkspaceResult<usize> {
    let set = source.symbols()?.number("MOVE_NAME_LENGTH");
    Ok(usize::try_from(set.unwrap_or(NAME_LENGTH)).unwrap_or_default())
}

fn fields_of(source: &Source<'_>) -> &'static [MoveField] {
    if is_expansion(source) {
        NEW
    } else {
        OLD
    }
}

pub(super) fn schema(source: &Source<'_>, can_edit: bool) -> EntitySchema {
    let descriptor = |f: &MoveField| {
        let kind = match f.kind {
            Kind::Name => FieldType::Text {
                max_len: longest_name(source).unwrap_or_default(),
            },
            Kind::Description => FieldType::Text {
                max_len: LONGEST_DESCRIPTION,
            },
            Kind::Symbol(_) => names(),
            Kind::Number(min, _) if min < 0 => FieldType::I8,
            Kind::Number(..) => FieldType::U8,
            Kind::Flags | Kind::Switches => name_list(32),
            Kind::Animation => link("battle_anims"),
        };
        let mut descriptor = field(f.name, f.label, kind);
        if let Kind::Number(min, max) = f.kind {
            (descriptor.constraints.min, descriptor.constraints.max) = (Some(min), Some(max));
        }
        descriptor
    };
    let mut fields: Vec<_> = fields_of(source).iter().map(descriptor).collect();
    let decided = FieldType::Text { max_len: 4096 };
    fields.push(read_only(field(
        "set_by_config",
        "Decided by a build setting",
        decided,
    )));
    let mut operations = vec![SchemaOperation::Read];
    if can_edit {
        operations.extend([SchemaOperation::Update, SchemaOperation::Create]);
    }
    EntitySchema {
        id: "moves".into(),
        label: "Moves".into(),
        fields,
        operations,
        creation_template: can_edit.then(|| {
            [
                ("priority".to_string(), FieldValue::I8(0)),
                ("flags".to_string(), FieldValue::List(Vec::new())),
            ]
            .into()
        }),
        members: None,
    }
}

fn table_of(source: &Source<'_>) -> (&'static str, &'static str) {
    if is_expansion(source) {
        (INFO, "gMovesInfo")
    } else {
        (moves_old::STATS, "gBattleMoves")
    }
}

pub(super) fn list(source: &Source<'_>) -> WorkspaceResult<Vec<EntitySummary>> {
    let (path, name) = table_of(source);
    let text = source.read(path)?;
    let c = scan(path, &text)?;
    let table = Table::find(&c, name)?;
    let labels = if is_expansion(source) {
        BTreeMap::new()
    } else {
        moves_old::names(source)?
    };
    let summary = |entry: &super::c_table::Entry| {
        let id = entry.key.clone()?;
        let list = table.fields(entry).ok();
        let own = list.and_then(|l| Some(decode(table.text(find_entry(&c, &l, "name").ok()??))));
        let label = own
            .or_else(|| labels.get(&id).cloned())
            .unwrap_or_else(|| id.clone());
        Some(EntitySummary {
            id: EntityId(id),
            label,
        })
    };
    Ok(table.list.entries.iter().filter_map(summary).collect())
}

pub(super) fn read(source: &Source<'_>, id: &EntityId) -> WorkspaceResult<EntityRecord> {
    let found = records(source, Some(id.as_str()))?.pop();
    found.ok_or_else(|| unknown_entity("moves", id.as_str()))
}

/// One move or all of them, reading each file once.
pub(super) fn records(
    source: &Source<'_>,
    only: Option<&str>,
) -> WorkspaceResult<Vec<EntityRecord>> {
    let (path, name) = table_of(source);
    let text = source.read(path)?;
    let c = scan(path, &text)?;
    let table = Table::find(&c, name)?;
    let ids: Vec<&str> = match only {
        Some(id) => vec![id],
        None => {
            let keys = table.list.entries.iter();
            keys.filter_map(|e| e.key.as_deref()).collect()
        }
    };
    let known = known_switches(source, &table);
    let mut elsewhere = if is_expansion(source) {
        BTreeMap::new()
    } else {
        moves_old::read(source, &ids)?
    };
    let mut all = Vec::with_capacity(ids.len());
    for id in ids {
        let Some(entry) = table.entry(id)? else {
            continue;
        };
        let mut fields = read_fields(source, &table, &table.fields(entry)?, &known);
        fields.extend(elsewhere.remove(id).unwrap_or_default());
        all.push(EntityRecord {
            schema_id: "moves".into(),
            id: id.into(),
            fields,
        });
    }
    Ok(all)
}

fn read_fields(
    source: &Source<'_>,
    table: &Table<'_, '_>,
    list: &List,
    known: &BTreeSet<String>,
) -> Fields {
    let (mut fields, mut decided) = (Fields::new(), Vec::new());
    for field in fields_of(source).iter().filter(|f| !f.key.is_empty()) {
        match find_entry(table.source, list, field.key) {
            Ok(None) => {}
            Err(why) => decided.extend(why.into_iter().map(|p| p.message)),
            Ok(Some(found)) => match read_value(table.source, table.value_tokens(found), field) {
                Some(value) => drop(fields.insert(field.name.to_string(), value)),
                None => decided.push(format!("{} = {}", field.name, table.text(found))),
            },
        }
    }
    if is_expansion(source) {
        let mut on = Vec::new();
        for field in &list.entries {
            let Some(switch) = field.key.as_ref().filter(|key| known.contains(*key)) else {
                continue;
            };
            match table.text(field) {
                "FALSE" => {}
                "TRUE" if field.is_plain_in(list) => on.push(FieldValue::Text(switch.clone())),
                other => decided.push(format!("{switch} = {other}")),
            }
        }
        fields.insert("flags".into(), FieldValue::List(on));
    }
    if !decided.is_empty() {
        let decided = FieldValue::Text(decided.join("\n"));
        fields.insert("set_by_config".into(), decided);
    }
    fields
}

/// `None` for an expression, whose value only a build knows.
fn read_value(c: &CSource<'_>, tokens: &[Token], field: &MoveField) -> Option<FieldValue> {
    let raw = c_value::whole(c, tokens)?;
    let name = || c_value::name(c, tokens).map(String::from);
    Some(match field.kind {
        Kind::Name | Kind::Description => FieldValue::Text(decode(c_value::text(c, tokens)?.1)),
        Kind::Symbol(_) => FieldValue::Text(name()?),
        Kind::Animation => FieldValue::EntityRef(name()?),
        Kind::Number(min, _) if min < 0 => FieldValue::I8(raw.parse().ok()?),
        Kind::Number(..) => FieldValue::U8(parse_number(raw)?.try_into().ok()?),
        Kind::Flags => {
            let names = c_value::names(c, tokens)?.into_iter();
            FieldValue::List(names.map(|n| FieldValue::Text(n.into())).collect())
        }
        Kind::Switches => return None,
    })
}

/// The `_` or `COMPOUND_STRING` of a value that is only text.
pub(super) fn text_function<'a>(c: &CSource<'a>, tokens: &[Token]) -> Option<&'a str> {
    c_value::text(c, tokens).map(|(function, _)| function)
}

/// Text as C, with a line of source for each line of the game when there are several.
pub(super) fn text_call(function: &str, encoded: &str, wrap: bool) -> String {
    let lines = text_lines(encoded);
    if !wrap && lines.len() < 2 {
        return format!("{function}(\"{encoded}\")");
    }
    let lines: Vec<_> = lines
        .iter()
        .map(|line| format!("\n    \"{line}\""))
        .collect();
    format!("{function}({})", lines.concat())
}

/// Every field some move here sets to `TRUE`.
fn switches(table: &Table<'_, '_>) -> BTreeSet<String> {
    let lists = table
        .list
        .entries
        .iter()
        .filter_map(|entry| table.as_written(entry));
    let on = lists
        .flat_map(|list| list.entries)
        .filter(|field| table.text(field) == "TRUE");
    on.filter_map(|field| field.key).collect()
}

fn known_switches(source: &Source<'_>, table: &Table<'_, '_>) -> BTreeSet<String> {
    if is_expansion(source) {
        switches(table)
    } else {
        BTreeSet::new()
    }
}

/// What `flags` may hold: story flags also start with `FLAG_`, so the name alone says too little.
fn known_flags(source: &Source<'_>, table: &Table<'_, '_>) -> WorkspaceResult<BTreeSet<String>> {
    if is_expansion(source) {
        return Ok(switches(table));
    }
    let entries = table.list.entries.iter();
    let lists = entries.filter_map(|entry| table.as_written(entry));
    let values = lists.flat_map(|list| list.entries);
    let values: Vec<_> = values
        .filter(|field| field.key.as_deref() == Some("flags"))
        .collect();
    let names = values.iter().flat_map(|field| table.value_tokens(field));
    let names = names.map(|token| table.source.str(token));
    let used: BTreeSet<String> = names
        .filter(|name| name.starts_with("FLAG_"))
        .map(String::from)
        .collect();
    let mut known = used.clone();
    for file in source.files.list(CONSTANTS_DIR)? {
        let path = format!("{CONSTANTS_DIR}/{file}");
        let text = source.read_if_any(&path)?.unwrap_or_default();
        let Ok(c) = CSource::scan(&path, &text) else {
            continue;
        };
        let beside = Symbols::of(&c);
        let flags = || beside.starting_with("FLAG_");
        if flags().any(|name| used.contains(name)) {
            known.extend(flags().map(String::from));
        }
    }
    Ok(known)
}

fn unknown_flags(at: &str, unknown: &[&str], known: &BTreeSet<String>) -> AuthoringDiagnostic {
    let message = format!("No move here uses {}.", unknown.join(" or "));
    let all: Vec<_> = known.iter().map(String::as_str).collect();
    let fix = format!("Use any of: {}.", all.join(", "));
    problem("UNKNOWN_MOVE_FLAG", Some(at), message, fix)
}

fn check(
    source: &Source<'_>,
    anims: &Anims,
    known: &BTreeSet<String>,
    field: &'static MoveField,
    value: &FieldValue,
) -> WorkspaceResult<Checked> {
    let at = path(field.name);
    Ok(match field.kind {
        Kind::Name => {
            let longest = longest_name(source)?;
            let name = as_text(field.name, value)?;
            Checked::Text(source.charmap()?.encode_name(&at, name, longest)?)
        }
        Kind::Description => {
            let text = as_text(field.name, value)?;
            let length = text.chars().count();
            if !(1..=LONGEST_DESCRIPTION).contains(&length) {
                let message = format!(
                    "A description has 1 to {LONGEST_DESCRIPTION} letters, and this has {length}."
                );
                let fix = "Use about two short lines.";
                return Err(vec![problem(
                    "CONSTRAINT_VIOLATION",
                    Some(&at),
                    message,
                    fix,
                )]);
            }
            Checked::Text(source.charmap()?.encode(&at, text)?)
        }
        Kind::Symbol(prefixes) => Checked::Code(symbol(source, field.name, value, prefixes)?),
        Kind::Number(min, max) => Checked::Code(as_int(field.name, value, min, max)?.to_string()),
        Kind::Animation => {
            let label = as_text(field.name, value)?;
            anims.check(source, &at, label)?;
            Checked::Code(label.into())
        }
        Kind::Flags => {
            let names = as_names(field.name, value)?;
            let unknown: Vec<_> = names
                .iter()
                .copied()
                .filter(|n| !known.contains(*n))
                .collect();
            if !unknown.is_empty() {
                return Err(vec![unknown_flags(&at, &unknown, known)]);
            }
            for name in &names {
                source.symbols()?.uses(name);
            }
            Checked::Code(if names.is_empty() {
                "0".into()
            } else {
                names.join(" | ")
            })
        }
        Kind::Switches => {
            let wanted: BTreeSet<_> = as_names(field.name, value)?
                .into_iter()
                .map(String::from)
                .collect();
            let unknown: Vec<_> = wanted.difference(known).map(String::as_str).collect();
            if !unknown.is_empty() {
                return Err(vec![unknown_flags(&at, &unknown, known)]);
            }
            Checked::Switches(wanted)
        }
    })
}

/// An expansion folder whose moves name no animation keeps them in a list Cartridge doesn't follow.
fn animation_elsewhere(
    source: &Source<'_>,
    table: &Table<'_, '_>,
    values: &Fields,
) -> Option<AuthoringDiagnostic> {
    if !is_expansion(source) || !values.contains_key("animation") {
        return None;
    }
    let mut lists = table
        .list
        .entries
        .iter()
        .filter_map(|e| table.as_written(e));
    let is_animation = |f: &super::c_table::Entry| f.key.as_deref() == Some("battleAnimScript");
    let why = "no move here names its animation in this list";
    (!lists.any(|list| list.entries.iter().any(is_animation))).then(|| unreadable(INFO, 1, why))
}

type Fields = BTreeMap<String, FieldValue>;

fn check_all(
    source: &Source<'_>,
    anims: &Anims,
    known: &BTreeSet<String>,
    values: &Fields,
    problems: &mut Vec<AuthoringDiagnostic>,
) -> Vec<Change> {
    let all = fields_of(source);
    let unknown = values
        .keys()
        .filter(|name| !all.iter().any(|f| f.name == **name));
    problems.extend(unknown.map(|name| unknown_field("moves", name)));
    let given = all.iter().filter_map(|f| Some((f, values.get(f.name)?)));
    given
        .filter_map(|(f, value)| Some((f, keep(problems, check(source, anims, known, f, value))?)))
        .collect()
}

/// The files one request changes.
#[derive(Default)]
pub(super) struct Patches(pub Vec<FilePatch>);

impl Patches {
    pub fn add(&mut self, path: &str, before: &str, edits: Edits) -> WorkspaceResult<()> {
        let after = edits.apply(before).ok_or_else(|| cannot_place(path))?;
        if after != before {
            self.0.push(whole_file(path, after));
        }
        Ok(())
    }
}

pub(super) fn update(
    source: &Source<'_>,
    id: &EntityId,
    changes: &Fields,
) -> WorkspaceResult<StagedFiles> {
    let (path, name) = table_of(source);
    let text = source.read(path)?;
    let c = scan(path, &text)?;
    let table = Table::find_to_edit(source, &c, name)?;
    let entry = table
        .entry_to_edit(source.symbols()?, id.as_str())?
        .ok_or_else(|| unknown_entity("moves", id.as_str()))?;
    let list = table.fields(entry)?;
    let anims = Anims::load(source)?;
    let known = known_flags(source, &table)?;
    let mut problems = Vec::new();
    let checked = check_all(source, &anims, &known, changes, &mut problems);
    problems.extend(animation_elsewhere(source, &table, changes));
    if !problems.is_empty() {
        return Err(problems);
    }
    let (here, elsewhere): (Vec<_>, Vec<_>) =
        checked.into_iter().partition(|(f, _)| in_table(source, f));
    let mut patches = Patches::default();
    let mut notes = Vec::new();
    let edits = edit_fields(id.as_str(), &table, &list, &here, &mut notes);
    keep(
        &mut problems,
        edits.and_then(|edits| patches.add(path, &text, edits)),
    );
    if !elsewhere.is_empty() {
        moves_old::update(
            source,
            &anims,
            id.as_str(),
            &elsewhere,
            &mut patches,
            &mut problems,
        );
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(StagedFiles {
        resolved_id: id.0.clone(),
        patches: patches.0,
        diagnostics: notes,
    })
}

/// The older games keep names, descriptions and animations apart from the numbers.
fn in_table(source: &Source<'_>, field: &MoveField) -> bool {
    is_expansion(source) || !matches!(field.kind, Kind::Name | Kind::Description | Kind::Animation)
}

fn edit_fields(
    id: &str,
    table: &Table<'_, '_>,
    list: &List,
    changes: &[Change],
    notes: &mut Vec<AuthoringDiagnostic>,
) -> WorkspaceResult<Edits> {
    let c = table.source;
    let (mut edits, mut problems, mut missing) = (Edits::default(), Vec::new(), Vec::new());
    let mut wanted: Vec<(&MoveField, String)> = Vec::new();
    for (field, value) in changes {
        let old = || find_entry(c, list, field.key);
        match value {
            Checked::Code(code) => wanted.push((field, code.clone())),
            Checked::Text(encoded) => {
                let Some(old) = keep(&mut problems, old()) else {
                    continue;
                };
                let tokens = old.map(|old| table.value_tokens(old)).unwrap_or_default();
                let function = match (text_function(c, tokens), tokens) {
                    (Some(function), _) => function,
                    // A shared description: this move gets its own text instead.
                    (None, [one])
                        if one.kind == TokenKind::Name && field.kind == Kind::Description =>
                    {
                        "COMPOUND_STRING"
                    }
                    _ => {
                        let why = match old {
                            Some(_) => format!("the {} isn't just text in quotes", field.name),
                            None => format!("{id} has no {} to change", field.name),
                        };
                        let at = old.or(list.entries.first()).map_or(0, |o| o.start);
                        problems.push(unreadable(c.path, line_of(c.text, at), why));
                        continue;
                    }
                };
                wanted.push((field, text_call(function, encoded, false)));
            }
            Checked::Switches(on) => {
                for switch in switches(table) {
                    let Some(old) = keep(&mut problems, find_entry(c, list, &switch)) else {
                        continue;
                    };
                    let on = on.contains(&switch);
                    let new = if on { "TRUE" } else { "FALSE" };
                    match old {
                        None if on => missing.push(format!(".{switch} = TRUE")),
                        None => {}
                        Some(old) => {
                            let raw = table.text(old);
                            if c_value::whole(c, table.value_tokens(old)).is_none() {
                                let why = format!("{switch} has a comment inside its value");
                                problems.push(unreadable(c.path, line_of(c.text, old.start), why));
                                continue;
                            }
                            if !matches!(raw, "TRUE" | "FALSE") {
                                notes.push(replaced(&switch, raw));
                            }
                            edits.replace(old.value.clone(), new);
                        }
                    }
                }
            }
        }
    }
    for (field, new) in wanted {
        let key = field.key;
        let Some(old) = keep(&mut problems, find_entry(c, list, key)) else {
            continue;
        };
        let Some(old) = old else {
            missing.push(format!(".{key} = {new}"));
            continue;
        };
        if new == table.text(old) {
            continue;
        }
        let tokens = table.value_tokens(old);
        // Flags written any other way than by name would be dropped without a word.
        let known = read_value(c, tokens, field).is_some();
        if c_value::whole(c, tokens).is_none() || (!known && field.kind == Kind::Flags) {
            let why = match field.kind {
                Kind::Flags => "flags isn't just a list of names".into(),
                _ => format!("{} has a comment inside its value", field.name),
            };
            problems.push(unreadable(c.path, line_of(c.text, old.start), why));
            continue;
        }
        let is_text = matches!(field.kind, Kind::Name | Kind::Description);
        if !known && !is_text {
            notes.push(replaced(key, table.text(old)));
        }
        let indent = indent_at(c.text, old.start);
        edits.replace(
            old.value.clone(),
            new.replace('\n', &format!("{}{indent}", newline(c.text))),
        );
    }
    if !missing.is_empty() {
        keep(
            &mut problems,
            append(c, list, &mut edits, &missing.join(",\n")),
        );
    }
    problems.is_empty().then_some(edits).ok_or(problems)
}

fn replaced(name: &str, raw: &str) -> AuthoringDiagnostic {
    let message =
        format!("{name} was {raw}, which may follow a build setting, and would now be fixed.");
    let fix = "Leave it out to keep it as it is.";
    problem("CONFIG_VALUE_REPLACED", None, message, fix)
        .with("field", name)
        .with("before", raw)
        .severity(DiagnosticSeverity::Warning)
}

pub(super) fn create(
    source: &Source<'_>,
    id: Option<&EntityId>,
    values: &Fields,
) -> WorkspaceResult<StagedFiles> {
    let id = new_id(source, id)?;
    let (path, name) = table_of(source);
    let text = source.read(path)?;
    let c = scan(path, &text)?;
    let table = Table::find_to_edit(source, &c, name)?;
    let anims = Anims::load(source)?;
    let known = known_flags(source, &table)?;
    let mut problems = Vec::new();
    let mut checked = check_all(source, &anims, &known, values, &mut problems);
    problems.extend(animation_elsewhere(source, &table, values));
    for field in fields_of(source)
        .iter()
        .filter(|f| !values.contains_key(f.name))
    {
        let symbols = source.symbols()?;
        let usable = |d: &&&str| !matches!(field.kind, Kind::Symbol(_)) || symbols.uses(d);
        match (field.default.iter().find(usable), field.kind) {
            (Some(_), Kind::Switches) => {}
            (Some(default), _) => checked.push((field, Checked::Code((*default).into()))),
            (None, _) => problems.push(problem(
                "MISSING_FIELD",
                Some(&super::values::path(field.name)),
                format!("A new move needs {}.", field.name),
                format!("Add {}.", field.name),
            )),
        }
    }
    let added = keep(&mut problems, constants::add(source, NUMBERS, COUNT, &id));
    if !problems.is_empty() {
        return Err(problems);
    }
    let Some(mut added) = added else {
        return Err(problems);
    };
    c_uses::add_numbered(source, &["MOVE_"], &mut added.symbols)?;
    let number = added.number;
    let mut unknown = same_number(source, &added)?;
    unknown.extend(table.clash(&added.symbols, &id)?.map(String::from));
    let mut patches = Patches(vec![whole_file(NUMBERS, added.text)]);
    let place = |f: &MoveField| fields_of(source).iter().position(|o| o.name == f.name);
    checked.sort_by_key(|(f, _)| place(f));
    let (here, elsewhere): (Vec<_>, Vec<_>) =
        checked.into_iter().partition(|(f, _)| in_table(source, f));

    let function = table.list.entries.iter().find_map(|entry| {
        let list = table.as_written(entry)?;
        let mut fields = list.entries.iter();
        let name = fields.find(|field| field.key.as_deref() == Some("name"))?;
        text_function(&c, table.value_tokens(name))
    });
    if is_expansion(source) && function.is_none() {
        let why = "no move's name is written as plain text";
        problems.push(unreadable(path, 1, why));
    }
    let mut lines = String::new();
    for (field, value) in &here {
        match value {
            Checked::Code(code) => lines.push_str(&format!("    .{} = {code},\n", field.key)),
            Checked::Switches(on) => lines.extend(on.iter().map(|s| format!("    .{s} = TRUE,\n"))),
            Checked::Text(encoded) => {
                let call =
                    text_call(function.unwrap_or_default(), encoded, false).replace('\n', "\n    ");
                lines.push_str(&format!("    .{} = {call},\n", field.key));
            }
        }
    }
    let mut edits = Edits::default();
    let item = format!("[{id}] =\n{{\n{lines}}}");
    let placed = table
        .append(&mut edits, &item)
        .and_then(|()| patches.add(path, &text, edits));
    keep(&mut problems, placed);
    if !elsewhere.is_empty() {
        moves_old::create(
            source,
            &anims,
            (&id, number, &added.symbols),
            &elsewhere,
            &mut patches,
            &mut problems,
        );
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let unknown = (!unknown.is_empty()).then(|| number_unknown(&some_of(&unknown), number));
    let contest = problem(
        "CONTEST_DATA_NOT_SET",
        None,
        "Cartridge doesn't set how this move does in contests.",
        "Add its contest values by hand if the game uses them.",
    )
    .severity(DiagnosticSeverity::Info);
    Ok(StagedFiles {
        resolved_id: id,
        patches: patches.0,
        diagnostics: unknown.into_iter().chain([contest]).collect(),
    })
}

pub(super) fn number_unknown(name: &str, number: i64) -> AuthoringDiagnostic {
    let message = format!("{name} may be move {number}, the number the new move gets.");
    let fix = format!("Check that nothing else is move {number}.");
    problem("MOVE_NUMBER_UNKNOWN", Some("/id"), message, fix)
        .with("symbol", name)
        .severity(DiagnosticSeverity::Warning)
}

/// The first few names, and how many more there are.
fn some_of(names: &[String]) -> String {
    const MOST: usize = 5;
    let shown = names.get(..MOST).unwrap_or(names).join(", ");
    match names.len().saturating_sub(MOST) {
        0 => shown,
        more => format!("{shown} or one of {more} more"),
    }
}

/// Refuses a number another move has. Gives the names that may have it, in any file:
/// `MOVE_` names elsewhere aren't always moves.
fn same_number(source: &Source<'_>, added: &constants::Added) -> WorkspaceResult<Vec<String>> {
    let c = scan(NUMBERS, &added.text)?;
    let (moves, all) = (Symbols::of(&c), &added.symbols);
    let mut unsure: Vec<_> = all.unread_with("MOVE_").map(String::from).collect();
    for name in all.starting_with("MOVE_").filter(|n| *n != added.name) {
        match (all.are_same(name, &added.name), moves.has(name)) {
            (Some(true), true) => {
                let why =
                    format!("{name} has the number a new move would get, at least in some builds");
                return Err(vec![unreadable(NUMBERS, 1, why)]);
            }
            (Some(true), false) => unsure.push(name.into()),
            (Some(false), _) => {}
            (None, _) => {
                let is_other =
                    written_out(source, all, name)?.is_some_and(|n| !n.has(added.number));
                unsure.extend((!is_other).then(|| name.into()));
            }
        }
    }
    let own = Commands::read("", "");
    let macros = source.macros()?;
    let not_known = |name: &str| !all.has(name) && name != added.name;
    for (name, _) in macros.values_with("MOVE_").filter(|(n, _)| not_known(n)) {
        macros.budget.start();
        let numbers = macros.numbers(&own, all, name);
        let is_other = numbers.is_some_and(|all| !all.contains(&added.number));
        unsure.extend((!is_other).then(|| name.into()));
    }
    // Nobody can tell what number a name made in an `enum` has.
    let made = source.made_names()?.starting_with("MOVE_");
    let made = made.filter(|name| not_known(name) && !macros.has(name));
    unsure.extend(made.map(String::from));
    unsure.sort();
    unsure.dedup();
    Ok(unsure)
}

/// Every number a name can have once the macros in it are written out.
fn written_out(
    source: &Source<'_>,
    symbols: &Symbols,
    name: &str,
) -> WorkspaceResult<Option<Numbers>> {
    let macros = source.macros()?;
    macros.budget.start();
    let mut writer = Writer::new(macros, "", false);
    let mut all = Vec::new();
    for way in writer.in_c(name) {
        all.push(symbols.numbers_in(way.trim()));
    }
    let known = all.into_iter().filter(|_| !writer.unclear);
    Ok(known.reduce(|a, b| a?.or(b?)).flatten())
}

fn new_id(source: &Source<'_>, id: Option<&EntityId>) -> WorkspaceResult<String> {
    let id = id.map(EntityId::as_str).unwrap_or_default();
    let plain = |b: u8| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_';
    let name = id.strip_prefix("MOVE_").unwrap_or_default();
    let fix = "Give an id such as MOVE_NEW_NAME that isn't used yet.";
    let words = name.split('_').all(|word| !word.is_empty());
    if name.len() > 40 || !words || !name.bytes().all(plain) {
        let message = format!("{id:?} can't be a move's id.");
        return Err(vec![problem("INVALID_MOVE_ID", Some("/id"), message, fix)]);
    }
    let symbols = source.symbols()?;
    if symbols.may_have(id) {
        let message = match symbols.has(id) {
            true => format!("{id} is already defined."),
            false => format!("{id} may be defined already, in a file that can't be followed."),
        };
        return Err(vec![problem("MOVE_NAME_TAKEN", Some("/id"), message, fix)]);
    }
    if let Some((_, path)) = c_uses::first_taken(source, &[id].into())? {
        let message = format!("{path} already uses the name {id}.");
        let taken = problem("MOVE_NAME_TAKEN", Some("/id"), message, fix);
        return Err(vec![taken.with("file", path)]);
    }
    Ok(id.into())
}

/// How many times moves use any of these animations.
pub(super) fn users(
    source: &Source<'_>,
    anims: &Anims,
    labels: &BTreeSet<&str>,
) -> WorkspaceResult<usize> {
    if !is_expansion(source) {
        let rows = battle_anims::table(&anims.file)?;
        let used = rows.iter().filter(|row| labels.contains(&*row.label));
        return Ok(used.count());
    }
    let Some(text) = source.read_if_any(INFO)? else {
        return Ok(0);
    };
    let c = scan(INFO, &text)?;
    // A macro for a label, or for another such macro, stands for it too.
    let mut macros = BTreeMap::<&str, Vec<&str>>::new();
    for line in c.tokens.iter().filter(|t| t.kind == TokenKind::Directive) {
        if let ["define", name, text @ ..] = c.names_in(line).as_slice() {
            for word in text {
                macros.entry(word).or_default().push(name);
            }
        }
    }
    let (mut names, mut next) = (labels.clone(), labels.iter().copied().collect::<Vec<_>>());
    while let Some(name) = next.pop() {
        let more = macros.remove(name).into_iter().flatten();
        next.extend(more.filter(|name| names.insert(name)));
    }
    let used = c.tokens.iter().filter(|t| names.contains(c.str(t)));
    Ok(used.count())
}
