//! Makes, changes and removes the people, doors, triggers and signs on a map.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use serde_json::Value;

use super::c_scan::{Built, CSource};
use super::c_uses;
use super::commands::{Command, Commands};
use super::edit::Edits;
use super::events::{field_alias, Check, EventField, EventList, Shape, WhenUnset};
use super::json::Object;
use super::labels::mask_uses;
use super::layout::Flavor;
use super::numbers::parse_number;
use super::problem::{keep, problem, Details};
use super::source::{whole_file, MapFile, Source};
use super::values::{
    as_int, as_text, cannot_place, map_id, path, script, symbol, unknown_entity, unknown_field,
};
use crate::sdk::*;

type Changes = BTreeMap<String, FieldValue>;

pub(super) fn stage(
    source: &Source<'_>,
    list: &EventList,
    mutation: &AuthoringMutation,
) -> WorkspaceResult<StagedFiles> {
    match mutation {
        AuthoringMutation::Create {
            id: None, fields, ..
        } => create(source, list, fields),
        AuthoringMutation::Update { id, changes, .. } => update(source, list, id, changes),
        AuthoringMutation::Delete { id, .. } => delete(source, list, id),
        AuthoringMutation::Create { .. } => Err(vec![problem(
            "ID_NOT_CHOSEN",
            Some("/id"),
            "A new record's id is its place on the map, so it can't be chosen.",
            "Leave id out.",
        )]),
        AuthoringMutation::Upsert { .. } => Err(vec![AuthoringDiagnostic::unsupported_capability(
            CapabilityKind::EntityCreate,
            list.schema,
        )]),
    }
}

fn create(source: &Source<'_>, list: &EventList, fields: &Changes) -> WorkspaceResult<StagedFiles> {
    let mut fields = one_spelling(fields)?;
    let missing = |name: &str| {
        problem(
            "MISSING_FIELD",
            Some(&path(name)),
            format!("A new record in {} needs {name}.", list.schema),
            format!("Add {name}."),
        )
    };
    let map = fields
        .remove("map_id")
        .ok_or_else(|| vec![missing("map_id")])?;
    let map = as_text("map_id", &map)?;
    map_id(source, "map_id", map)?;
    let map = source
        .map(map)?
        .ok_or_else(|| unknown_entity("maps", map))?;
    let warnings = sharing(source, map)?;

    let kind = match fields.remove("kind") {
        Some(kind) => Some(as_text("kind", &kind)?.to_string()),
        None => None,
    };
    let shape = list
        .shape(kind.as_deref())
        .filter(|s| s.can_create && (kind.is_none() || list.has_kinds()));
    let shape = shape.ok_or_else(|| {
        let kinds: Vec<_> = list
            .shapes
            .iter()
            .filter(|s| s.can_create)
            .map(|s| s.kind)
            .collect();
        let message = format!(
            "Cartridge can't make this kind of record in {}.",
            list.schema
        );
        let fix = if list.has_kinds() {
            format!("Use {}.", kinds.join(" or "))
        } else {
            format!(
                "Leave out kind; {} has only one kind of record.",
                list.schema
            )
        };
        vec![problem(
            "UNSUPPORTED_KIND",
            Some("/fields/kind"),
            message,
            fix,
        )]
    })?;

    let json = map.json();
    let root = json.root()?;
    let array = root.raw(list.json).ok_or_else(|| cannot_place(&map.path))?;
    let items = json.array(array)?;
    if items.len() >= list.most {
        let message = format!(
            "{} already has {} of these, the most a map can hold.",
            map.id,
            items.len()
        );
        let full = problem(
            "MAP_LIST_FULL",
            Some("/fields/map_id"),
            message,
            "Use another map, or change one already there.",
        );
        return Err(vec![full.with("max", list.most)]);
    }

    let place = Place {
        source,
        map,
        dest_map: fields.get("dest_map").cloned(),
    };
    let mut problems = unknown_names(list, shape, &fields);
    let mut members = Vec::new();
    let first = items.first().and_then(|raw| json.object(raw).ok());
    let says_type = first.map_or(source.layout.flavor == Flavor::FireRed, |item| {
        item.raw("type").is_some()
    });
    if list.has_kinds() && (list.schema != "map_events" || says_type) {
        members.push(("type", Value::from(shape.kind)));
    }
    for field in shape.fields {
        let value = match (fields.get(field.name), field.default) {
            (Some(value), _) => keep(&mut problems, place.check(field, value)),
            (None, WhenUnset::Required) => {
                problems.push(missing(field.name));
                None
            }
            (None, WhenUnset::Absent) => None,
            // A default can name something this folder doesn't have.
            (None, WhenUnset::Text(text)) => keep(
                &mut problems,
                place.check(field, &FieldValue::Text(text.into())),
            ),
            (None, WhenUnset::Number(number)) => Some(Checked::Number(number)),
        };
        members.extend(value.map(|value| (field.json, value.new_json(field))));
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let mut edits = Edits::default();
    json.append(&mut edits, array, &members)
        .ok_or_else(|| cannot_place(&map.path))?;
    finish(map, edits, format!("{}:{}", map.id, items.len()), warnings)
}

fn update(
    source: &Source<'_>,
    list: &EventList,
    id: &EntityId,
    changes: &Changes,
) -> WorkspaceResult<StagedFiles> {
    let changes = one_spelling(changes)?;
    let unknown = || unknown_entity(list.schema, id.as_str());
    let (map, index) = list.locate(source, id)?.ok_or_else(unknown)?;
    let warnings = sharing(source, map)?;
    let json = map.json();
    let items = json.array(json.root()?.raw(list.json).unwrap_or("[]"))?;
    let item = json.object(items.get(index).ok_or_else(unknown)?)?;
    let shape = list.shape(item.text("type").as_deref());
    let shape = shape.ok_or_else(|| cannot_place(&map.path))?;

    let dest_map = changes.get("dest_map").cloned();
    let dest_map = dest_map.or_else(|| item.text("dest_map").map(FieldValue::Text));
    let place = Place {
        source,
        map,
        dest_map,
    };
    let mut problems = unknown_names(list, shape, &changes);
    let mut warnings = warnings;
    let mut edits = Edits::default();
    for field in shape.fields {
        let door_moves = matches!(field.check, Check::Door) && changes.contains_key("dest_map");
        let kept = (door_moves && !changes.contains_key(field.name))
            .then(|| item.text(field.json).map(FieldValue::Text))
            .flatten();
        let Some(value) = changes.get(field.name).or(kept.as_ref()) else {
            continue;
        };
        let Some(value) = keep(&mut problems, place.check_change(field, value, &item)) else {
            continue;
        };
        if item.raw(field.json).is_none() && field.default != WhenUnset::Absent {
            problems.push(unknown_field(list.schema, field.name));
            continue;
        }
        if matches!(field.check, Check::LocalId) {
            let old = item.text(field.json).filter(|old| match &value {
                Checked::Text(new) => old != new,
                Checked::Number(_) => true,
            });
            let users = old.as_ref().map(|old| name_users(source, map, old));
            let users = users.transpose()?;
            warnings.extend(old.iter().flat_map(|old| c_warnings(source, old)));
            let free = in_use("PERSON_IN_USE", "This name", users.unwrap_or_default());
            keep(&mut problems, free);
        }
        let old = item.value(field.json);
        let value = value.like(old.as_ref(), field);
        if old.as_ref() != Some(&value) {
            json.set(&mut edits, &item, field.json, &value)
                .ok_or_else(|| cannot_place(&map.path))?;
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    finish(map, edits, id.0.clone(), warnings)
}

fn delete(source: &Source<'_>, list: &EventList, id: &EntityId) -> WorkspaceResult<StagedFiles> {
    let unknown = || unknown_entity(list.schema, id.as_str());
    let (map, index) = list.locate(source, id)?.ok_or_else(unknown)?;
    let mut notes = sharing(source, map)?;
    let json = map.json();
    let array = json.root()?.raw(list.json).ok_or_else(unknown)?;
    let items = json.array(array)?;
    items.get(index).ok_or_else(unknown)?;
    match list.schema {
        "map_events" => {
            notes.extend(person_can_go(source, map, &items, index)?);
            let own = json
                .object(items.get(index).ok_or_else(unknown)?)?
                .text("local_id");
            notes.extend(own.iter().flat_map(|own| c_warnings(source, own)));
        }
        "map_warps" => door_can_go(source, map, index)?,
        _ => {}
    }
    if index + 1 < items.len() {
        let message = format!("The records after {id} on this map each move up by one.");
        let note = problem(
            "IDS_MOVED",
            None,
            message,
            "Read their ids again before changing them.",
        );
        notes.push(note.severity(DiagnosticSeverity::Info));
    }
    let mut edits = Edits::default();
    json.remove(&mut edits, array, index)
        .ok_or_else(|| cannot_place(&map.path))?;
    finish(map, edits, id.0.clone(), notes)
}

fn finish(
    map: &MapFile,
    edits: Edits,
    id: String,
    diagnostics: Vec<AuthoringDiagnostic>,
) -> WorkspaceResult<StagedFiles> {
    let text = edits
        .apply(&map.text)
        .ok_or_else(|| cannot_place(&map.path))?;
    let changed = text != map.text;
    Ok(StagedFiles {
        resolved_id: id,
        patches: changed
            .then(|| whole_file(&map.path, text))
            .into_iter()
            .collect(),
        diagnostics,
    })
}

/// Refuses a map that borrows its events, and warns when other maps borrow this one's.
fn sharing(source: &Source<'_>, map: &MapFile) -> WorkspaceResult<Vec<AuthoringDiagnostic>> {
    if let Some(owner) = &map.shares {
        let owner = source
            .maps()?
            .iter()
            .find(|m| &m.folder == owner)
            .map_or(owner, |m| &m.id);
        let message = format!(
            "{} uses everything on {owner}, so changing it would change {owner} too.",
            map.id
        );
        return Err(vec![problem(
            "SHARED_MAP_EVENTS",
            Some("/id"),
            message,
            format!("To change both, edit {owner}."),
        )
        .with("owner", owner)]);
    }
    let borrowers = source
        .maps()?
        .iter()
        .filter(|m| m.shares.as_ref() == Some(&map.folder));
    let borrowers: Vec<_> = borrowers.map(|m| m.id.as_str()).collect();
    if borrowers.is_empty() {
        return Ok(Vec::new());
    }
    let borrowers = borrowers.join(", ");
    let message = format!(
        "This also changes {borrowers}, which use everything on {}.",
        map.id
    );
    let warning = problem(
        "SHARED_MAP_EVENTS",
        None,
        message,
        "Go on only if they should all change.",
    );
    Ok(vec![warning
        .with("also_changes", borrowers)
        .severity(DiagnosticSeverity::Warning)])
}

/// Older folders have a map tool that ignores `local_id`.
pub(super) fn names_people(source: &Source<'_>) -> WorkspaceResult<bool> {
    let tool = source.read_if_any("tools/mapjson/mapjson.cpp")?;
    let reads_it = |text: &str| {
        let c = CSource::scan(text).ok()?;
        Some(
            c.tokens
                .iter()
                .any(|t| t.built != Built::Never && c.str(t) == "\"local_id\""),
        )
    };
    Ok(tool.is_some_and(|text| reads_it(&text) == Some(true)))
}

/// This map and every one that uses its events, since a name for any of them means these.
fn ids_for_events<'s>(source: &'s Source<'_>, map: &MapFile) -> WorkspaceResult<Vec<&'s str>> {
    let maps = source.maps()?.iter();
    let same = maps.filter(|m| m.id == map.id || m.shares.as_ref() == Some(&map.folder));
    Ok(same.map(|m| m.id.as_str()).collect())
}

fn one_spelling(fields: &Changes) -> WorkspaceResult<Changes> {
    let mut all = Changes::new();
    for (name, value) in fields {
        let same = |old: &FieldValue| as_text(name, old).ok() == as_text(name, value).ok();
        if all
            .insert(field_alias(name).into(), value.clone())
            .is_some_and(|old| !same(&old))
        {
            let message = format!(
                "{name} and {} are the same value, given twice.",
                field_alias(name)
            );
            return Err(vec![problem(
                "CONFLICTING_FIELDS",
                Some(&path(name)),
                message,
                "Send only one of them.",
            )]);
        }
    }
    Ok(all)
}

fn unknown_names(list: &EventList, shape: &Shape, fields: &Changes) -> Vec<AuthoringDiagnostic> {
    let known = |name: &str| shape.fields.iter().any(|f| f.name == name);
    let unknown = fields.keys().filter(|name| !known(name));
    unknown
        .map(|name| unknown_field(list.schema, name))
        .collect()
}

enum Checked {
    Text(String),
    Number(i64),
}

impl Checked {
    fn new_json(self, field: &EventField) -> Value {
        match (self, field.default) {
            (Self::Number(number), _) => number.into(),
            (Self::Text(text), _) => text.into(),
        }
    }

    /// Keeps a value a number or a string, whichever the file has now.
    fn like(self, old: Option<&Value>, field: &EventField) -> Value {
        match (self, old) {
            (Self::Number(number), Some(Value::String(_))) => number.to_string().into(),
            (Self::Text(text), Some(Value::Number(_))) => {
                let number = text.parse().ok().or_else(|| parse_number(&text));
                number.map_or_else(|| text.clone().into(), Value::from)
            }
            (value, _) => value.new_json(field),
        }
    }
}

/// Where the record stands, which its values are checked against.
struct Place<'s, 'f> {
    source: &'s Source<'f>,
    map: &'s MapFile,
    dest_map: Option<FieldValue>,
}

impl Place<'_, '_> {
    /// A value already in the file is never refused.
    fn check_change(
        &self,
        field: &EventField,
        value: &FieldValue,
        item: &Object<'_>,
    ) -> WorkspaceResult<Checked> {
        let same = match value {
            FieldValue::Text(text) | FieldValue::EntityRef(text) | FieldValue::Enum(text) => {
                text.clone()
            }
            other => as_int(field.name, other, i64::MIN, i64::MAX)
                .map_or_else(|_| String::new(), |n| n.to_string()),
        };
        let kept = item.text(field.json).filter(|old| *old == same);
        match kept {
            Some(old) if !matches!(field.check, Check::Door) => Ok(Checked::Text(old)),
            _ => self.check(field, value),
        }
    }

    fn check(&self, field: &EventField, value: &FieldValue) -> WorkspaceResult<Checked> {
        let name = field.name;
        Ok(match field.check {
            Check::Across | Check::Down => {
                let number = as_int(name, value, i16::MIN.into(), i16::MAX.into())?;
                let (width, height) = self.source.map_size(self.map)?;
                let side = if matches!(field.check, Check::Across) {
                    width
                } else {
                    height
                };
                if !(0..side).contains(&number) {
                    let message = format!(
                        "{name} {number} is outside {}, which is {width} by {height}.",
                        self.map.id
                    );
                    let outside = problem(
                        "OUTSIDE_THE_MAP",
                        Some(&path(name)),
                        message,
                        format!("Use 0 to {}.", side - 1),
                    );
                    return Err(vec![outside.with("max", side - 1).with("actual", number)]);
                }
                Checked::Number(number)
            }
            Check::Number(min, max) => Checked::Number(as_int(name, value, min, max)?),
            Check::Symbol(prefixes) => Checked::Text(symbol(self.source, name, value, prefixes)?),
            Check::SymbolOrNumber(prefixes, max) => match value {
                FieldValue::Text(text) | FieldValue::EntityRef(text) | FieldValue::Enum(text) => {
                    let number = text.parse::<i64>().ok().filter(|n| n.to_string() == *text);
                    match number {
                        Some(number) if (0..=max).contains(&number) => Checked::Text(text.clone()),
                        _ => Checked::Text(symbol(self.source, name, value, prefixes)?),
                    }
                }
                _ => Checked::Text(as_int(name, value, 0, max)?.to_string()),
            },
            Check::Map => {
                let id = as_text(name, value)?;
                if !self.is_open_ended(id)? {
                    map_id(self.source, name, id)?;
                }
                Checked::Text(id.into())
            }
            Check::Door => Checked::Text(self.check_door(name, value)?),
            Check::Script => Checked::Text(script(self.source, name, value)?),
            Check::LocalId => Checked::Text(self.check_local_id(name, value)?),
            Check::OneOf(names) => {
                let text = as_text(name, value)?;
                if !names.contains(&text) {
                    let message = format!("{name} can't be {text:?}.");
                    let fix = format!("Use {}.", names.join(", "));
                    return Err(vec![problem(
                        "CONSTRAINT_VIOLATION",
                        Some(&path(name)),
                        message,
                        fix,
                    )]);
                }
                Checked::Text(text.into())
            }
        })
    }

    /// The game itself fills in where this one leads, so there is no door to check.
    fn is_open_ended(&self, id: &str) -> WorkspaceResult<bool> {
        Ok(id == "MAP_DYNAMIC" && self.source.symbols()?.has(id))
    }

    fn check_door(&self, name: &str, value: &FieldValue) -> WorkspaceResult<String> {
        // A door's record id works too, since a bundle's $ref gives one.
        let (on, door) = match value {
            FieldValue::Text(text) | FieldValue::EntityRef(text) => match text.rsplit_once(':') {
                Some((map, n)) => (Some(map), n.to_string()),
                None => (None, text.clone()),
            },
            _ => (None, as_int(name, value, 0, 254)?.to_string()),
        };
        let Some(FieldValue::Text(map) | FieldValue::EntityRef(map) | FieldValue::Enum(map)) =
            &self.dest_map
        else {
            return Ok(door);
        };
        let elsewhere = |on: &str| {
            let message = format!("This door is on {on}, and dest_map is {map}.");
            let fix = "Make dest_map the map the door is on.";
            let code = "WARP_ON_ANOTHER_MAP";
            vec![problem(code, Some(&path(name)), message, fix).with("map", on)]
        };
        if self.is_open_ended(map)? {
            if let Some(on) = on {
                return Err(elsewhere(on));
            }
            if door.parse::<u8>().is_err() {
                self.source
                    .symbols()?
                    .check(&path(name), &door, &["WARP_ID_"])?;
            }
            return Ok(door);
        }
        let maps = self.source.maps()?;
        let Some(to) = maps.iter().find(|m| &m.id == map) else {
            // The map's own check names this problem.
            return Ok(door);
        };
        let owner = to
            .shares
            .as_ref()
            .and_then(|folder| maps.iter().find(|m| &m.folder == folder));
        let owner = owner.unwrap_or(to);
        if let Some(on) = on.filter(|on| *on != to.id && *on != owner.id) {
            return Err(elsewhere(on));
        }
        let json = owner.json();
        let doors = json
            .array(json.root()?.raw("warp_events").unwrap_or("[]"))?
            .len();
        if door
            .parse::<usize>()
            .is_ok_and(|n| n < doors && n.to_string() == door)
        {
            return Ok(door);
        }
        let message = format!("{map} has no door {door:?}; it has {doors}, counted from 0.");
        Err(vec![problem(
            "WARP_NOT_FOUND",
            Some(&path(name)),
            message,
            "Use a door that map has, or add one there first.",
        )
        .with("doors", doors)])
    }

    fn check_local_id(&self, name: &str, value: &FieldValue) -> WorkspaceResult<String> {
        let id = as_text(name, value)?;
        if !names_people(self.source)? {
            let message =
                "This folder's map tool doesn't read local_id, so scripts couldn't use it.";
            let fix = "Leave local_id out; scripts here count people from 1.";
            let code = "LOCAL_ID_UNSUPPORTED";
            return Err(vec![problem(code, Some(&path(name)), message, fix)]);
        }
        let refuse = |message: String| {
            let fix = "Use a new name such as LOCALID_GUARD.";
            Err(vec![problem(
                "INVALID_LOCAL_ID",
                Some(&path(name)),
                message,
                fix,
            )])
        };
        if !id
            .strip_prefix("LOCALID_")
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(super::c_scan::is_word))
        {
            return refuse(format!("{id:?} isn't a name scripts can use."));
        }
        let quoted = Value::from(id).to_string();
        let used = self
            .source
            .maps()?
            .iter()
            .any(|map| map.text.contains(&quoted));
        if used || self.source.symbols()?.may_have(id) {
            return refuse(format!("{id} is already in use."));
        }
        Ok(id.into())
    }
}

/// The files that use a person's name.
fn name_users(source: &Source<'_>, map: &MapFile, name: &str) -> WorkspaceResult<Vec<String>> {
    let here = ids_for_events(source, map)?;
    let mut users = Vec::new();
    for other in source.maps()? {
        let json = other.json();
        for raw in json.array(json.root()?.raw("object_events").unwrap_or("[]"))? {
            let item = json.object(raw)?;
            let on_this_map = item
                .text("target_map")
                .is_some_and(|m| here.contains(&m.as_str()));
            if on_this_map && item.text("target_local_id").as_deref() == Some(name) {
                users.push(other.path.clone());
            }
        }
    }
    for file in &source.scripts()?.files {
        let masked = mask_uses(&file.text);
        let mut words = masked.split(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        if words.any(|word| word == name) {
            users.push(file.path.clone());
        }
    }
    Ok(users)
}

/// C code can use a person's name too, and only a build would show that it's gone.
fn c_warnings(source: &Source<'_>, name: &str) -> Vec<AuthoringDiagnostic> {
    let uses = c_uses::find(source, &[name].into());
    let mut all = Vec::new();
    if !uses.files.is_empty() {
        let files = uses.files.join(", ");
        let message = format!("{files} uses the name {name}, and wouldn't build without it.");
        let used = problem("PERSON_USED_IN_C", None, message, "Change the C code too.");
        all.push(
            used.with("used_by", files)
                .severity(DiagnosticSeverity::Warning),
        );
    }
    all.extend(uses.incomplete.then(|| c_uses::incomplete(name)));
    all
}

/// Scripts count people from 1, so removing one can make them move the wrong person.
fn person_can_go(
    source: &Source<'_>,
    map: &MapFile,
    items: &[&str],
    index: usize,
) -> WorkspaceResult<Option<AuthoringDiagnostic>> {
    let json = map.json();
    let name = |raw: &&str| json.object(raw).map(|item| item.text("local_id"));
    let after = items.get(index + 1..).unwrap_or_default();
    let named = names_people(source)?;
    for person in after {
        if !named || name(person)?.is_none() {
            let message = format!(
                "Scripts count the people on {} in order, and there are others after this one.",
                map.id
            );
            return Err(vec![problem(
                "LOCAL_IDS_WOULD_CHANGE",
                Some("/id"),
                message,
                "Hide this person with flag_id instead, or delete from the end of the list.",
            )]);
        }
    }
    let number = index + 1;
    let here = ids_for_events(source, map)?;
    let own = items.get(index).map(name).transpose()?.flatten();
    let mut users = Vec::new();
    for other in source.maps()? {
        let json = other.json();
        for raw in json.array(json.root()?.raw("object_events").unwrap_or("[]"))? {
            let item = json.object(raw)?;
            let target = item.text("target_local_id").filter(|_| {
                item.text("target_map")
                    .is_some_and(|m| here.contains(&m.as_str()))
            });
            let later = |t: &String| t.parse::<usize>().is_ok_and(|n| n >= number);
            if target.is_some_and(|t| later(&t)) {
                users.push(other.path.clone());
            }
        }
    }
    if let Some(own) = own {
        users.extend(name_users(source, map, &own)?);
    }
    let by_number = number_users(source, map, number..=items.len())?;
    if !after.is_empty() {
        users.extend(by_number.iter().cloned());
    }
    in_use("PERSON_IN_USE", "This person, or one after it,", users)?;
    Ok((!by_number.is_empty()).then(|| {
        let files = by_number.join(", ");
        let message =
            format!("{files} uses person {number} by number, and nobody would be left there.");
        problem(
            "PERSON_USED_BY_NUMBER",
            None,
            message,
            "Take those steps out of the script too.",
        )
        .with("used_by", files)
        .severity(DiagnosticSeverity::Warning)
    }))
}

/// The files whose scripts move or change one of these people by number, or by a name for it.
fn number_users(
    source: &Source<'_>,
    map: &MapFile,
    people: RangeInclusive<usize>,
) -> WorkspaceResult<Vec<String>> {
    let here = ids_for_events(source, map)?;
    let folders: Vec<_> = source
        .maps()?
        .iter()
        .filter(|m| here.contains(&m.id.as_str()))
        .map(|m| format!("data/maps/{}/", m.folder))
        .collect();
    let symbols = source.symbols()?;
    let made = names_people(source)?;
    let mut names = BTreeSet::new();
    for map in source.maps()? {
        let json = map.json();
        for raw in json.array(json.root()?.raw("object_events").unwrap_or("[]"))? {
            names.extend(json.object(raw)?.text("local_id"));
        }
    }
    let mut users = Vec::new();
    for file in &source.scripts()?.files {
        let masked = mask_uses(&file.text);
        let commands = Commands::read(&file.path, &masked);
        let own = folders.iter().any(|folder| file.path.starts_with(folder));
        let uses = |command: &Command<'_>| {
            let kinds = ["object", "movement"];
            let Some((who, rest)) = command.args.split_first() else {
                return false;
            };
            if !kinds.iter().any(|c| command.name.contains(c)) {
                return false;
            }
            let means = |word| commands.meaning(word).unwrap_or(word);
            let who = means(who);
            // The map tool gives this name a new number when it builds.
            if made && names.contains(who) {
                return false;
            }
            // A name nothing explains could be any of them.
            let these = match commands.number(symbols, who) {
                Some(n) => usize::try_from(n).is_ok_and(|n| people.contains(&n)),
                None => !names.contains(who),
            };
            these && (own || rest.iter().any(|a| here.contains(&means(a))))
        };
        if commands.all.iter().any(uses) {
            users.push(file.path.clone());
        }
    }
    Ok(users)
}

fn door_can_go(source: &Source<'_>, map: &MapFile, index: usize) -> WorkspaceResult<()> {
    let here = ids_for_events(source, map)?;
    let mut users = Vec::new();
    for other in source.maps()? {
        let json = other.json();
        for (n, raw) in json
            .array(json.root()?.raw("warp_events").unwrap_or("[]"))?
            .into_iter()
            .enumerate()
        {
            let door = json.object(raw)?;
            let leads_here = door
                .text("dest_map")
                .is_some_and(|m| here.contains(&m.as_str()));
            let itself = other.id == map.id && n == index;
            let to = door
                .text("dest_warp_id")
                .and_then(|to| to.parse::<usize>().ok());
            if leads_here && !itself && to.is_none_or(|to| to >= index) {
                users.push(format!("{}:{n}", other.id));
            }
        }
    }
    let symbols = source.symbols()?;
    for file in &source.scripts()?.files {
        let masked = mask_uses(&file.text);
        let commands = Commands::read(&file.path, &masked);
        let leads_here = |command: &Command<'_>| {
            let door = scripted_door(&commands, command, &here);
            door.is_some_and(|door| match commands.number(symbols, door) {
                // 255 means the two numbers after it are the place.
                Some(to) => to != 255 && usize::try_from(to).is_ok_and(|to| to >= index),
                None => true,
            })
        };
        if commands.all.iter().any(leads_here) {
            users.push(file.path.clone());
        }
    }
    in_use("DOOR_STILL_USED", "This door, or one after it,", users)
}

/// The door in a command such as `warp MAP_X, 2` or `warp MAP_X, 2, 5, 5`, when it is on `maps`.
fn scripted_door<'a>(
    commands: &Commands<'a>,
    command: &Command<'a>,
    maps: &[&str],
) -> Option<&'a str> {
    // A macro's own argument could be any map.
    let leads_here = |to: &str| {
        let to = commands.meaning(to);
        to.is_none_or(|to| to.starts_with('\\') || maps.contains(&to))
    };
    match command.args.as_slice() {
        // Three are a map and a place.
        [_, _, _] => None,
        [to, door, ..] if command.name.contains("warp") && leads_here(to) => Some(door),
        _ => None,
    }
}

fn in_use(code: &str, what: &str, users: Vec<String>) -> WorkspaceResult<()> {
    if users.is_empty() {
        return Ok(());
    }
    let users = users.join(", ");
    let message = format!("{what} is used by {users}.");
    Err(vec![problem(
        code,
        Some("/id"),
        message,
        "Change those first.",
    )
    .with("used_by", users)])
}
