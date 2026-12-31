//! What still uses a person or a door, and what a search for that can't see.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use super::c_uses;
use super::commands::{Command, Commands};
use super::event_edits::{ids_for_events, names_people};
use super::labels::{mask_uses, ScriptFile};
use super::macro_calls::{without_macros, Call, Macros};
use super::map_scripts;
use super::numbers::parse_number;
use super::problem::{problem, Details};
use super::source::{MapFile, Source};
use crate::sdk::*;

/// Made by the map tool, and only gives each map its number.
const MAP_NUMBERS: &str = "include/constants/map_groups.h";

/// The files that use a person's name.
pub(super) fn name_users(
    source: &Source<'_>,
    map: &MapFile,
    name: &str,
) -> WorkspaceResult<Vec<String>> {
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
        if words(&mask_uses(&file.text)).any(|word| word == name) {
            users.push(file.path.clone());
        }
    }
    Ok(users)
}

/// C code can use a person's name too, and only a build would show that it's gone.
pub(super) fn c_warnings(source: &Source<'_>, name: &str) -> Vec<AuthoringDiagnostic> {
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
pub(super) fn person_can_go(
    source: &Source<'_>,
    map: &MapFile,
    items: &[&str],
    index: usize,
) -> WorkspaceResult<Vec<AuthoringDiagnostic>> {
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
    let own = items.get(index).map(name).transpose()?.flatten();
    let mut users = clones_of(source, map, |to| to >= number)?;
    if let Some(own) = own {
        users.extend(name_users(source, map, &own)?);
    }
    let by_number = number_users(source, map, number..=items.len())?;
    if !after.is_empty() {
        users.extend(by_number.sure.iter().cloned());
    }
    in_use("PERSON_IN_USE", "This person, or one after it,", users)?;
    let mut notes = Vec::new();
    if !by_number.sure.is_empty() {
        let files = by_number.sure.join(", ");
        let message =
            format!("{files} uses person {number} by number, and nobody would be left there.");
        let fix = "Take those steps out of the script too.";
        let used = problem("PERSON_USED_BY_NUMBER", None, message, fix);
        notes.push(used.with("used_by", files));
    }
    for (file, variable) in by_number.held {
        let message = format!(
            "{file} moves or changes whoever {variable} holds. Cartridge didn't check who that is."
        );
        let fix = format!("Look for what sets {variable}, and make sure it isn't this person.");
        let unknown = problem("SCRIPT_PERSON_UNKNOWN", None, message, fix);
        notes.push(unknown.with("used_by", file).with("variable", variable));
    }
    let what = "people by their number";
    notes.push(c_not_checked(source, &ids_for_events(source, map)?, what));
    let warn = |note: AuthoringDiagnostic| note.severity(DiagnosticSeverity::Warning);
    Ok(notes.into_iter().map(warn).collect())
}

/// The maps with a clone of someone here whose number passes, or may do.
fn clones_of(
    source: &Source<'_>,
    map: &MapFile,
    counts: impl Fn(usize) -> bool,
) -> WorkspaceResult<Vec<String>> {
    let here = ids_for_events(source, map)?;
    let (symbols, names) = (source.symbols()?, people_names(source)?);
    let mut users = Vec::new();
    for other in source.maps()? {
        let json = other.json();
        for raw in json.array(json.root()?.raw("object_events").unwrap_or("[]"))? {
            let item = json.object(raw)?;
            let on_this_map = item
                .text("target_map")
                .is_some_and(|m| here.contains(&m.as_str()));
            let Some(target) = item.text("target_local_id").filter(|_| on_this_map) else {
                continue;
            };
            let number = parse_number(&target).or_else(|| symbols.number(&target));
            let number = number.map(|n| usize::try_from(n).is_ok_and(&counts));
            if !names.contains(&target) && number != Some(false) {
                users.push(other.path.clone());
            }
        }
    }
    Ok(users)
}

/// Every name the map tool gives a person's number.
fn people_names(source: &Source<'_>) -> WorkspaceResult<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    if !names_people(source)? {
        return Ok(names);
    }
    for map in source.maps()? {
        let json = map.json();
        for raw in json.array(json.root()?.raw("object_events").unwrap_or("[]"))? {
            names.extend(json.object(raw)?.text("local_id"));
        }
    }
    Ok(names)
}

#[derive(Default)]
struct ByNumber {
    /// The files that use one of these people, or may do.
    sure: Vec<String>,
    /// A file, and the variable that says who it means.
    held: BTreeSet<(String, String)>,
}

/// Numbers from here on are the game's variables.
const FIRST_VARIABLE: i64 = 0x4000;
/// Whoever runs the script, who is there while it runs.
const TALKED_TO: &str = "VAR_LAST_TALKED";

/// Which scripts move or change one of these people by number, or by a name for it.
fn number_users(
    source: &Source<'_>,
    map: &MapFile,
    people: RangeInclusive<usize>,
) -> WorkspaceResult<ByNumber> {
    let here = ids_for_events(source, map)?;
    let (symbols, names) = (source.symbols()?, people_names(source)?);
    let scripts = source.scripts()?;
    let (macros, runs) = (
        Macros::of(&scripts.files),
        map_scripts::run_on(source, map)?,
    );
    let mut found = ByNumber::default();
    for file in &scripts.files {
        let masked = without_macros(&mask_uses(&file.text));
        let whole = Commands::read(&file.path, &masked);
        let mut check = |command: &Command<'_>, own: bool| {
            let means = |word: &str| whole.meaning(word).unwrap_or(word).to_string();
            macros.any(command, &mut |call| {
                let people_in = people_in(call);
                if people_in.is_empty() {
                    return None;
                }
                let mut on = call.args.iter().filter(|arg| !people_in.contains(arg));
                if !own && !on.any(|arg| here.contains(&means(arg).as_str())) {
                    return Some(false);
                }
                let is_one = |who: &&String| {
                    let who = means(who);
                    // The map tool gives this name a new number when it builds.
                    if names.contains(&who) || who == TALKED_TO {
                        return false;
                    }
                    let number = whole.number(symbols, &who);
                    if who.starts_with("VAR_") || number.is_some_and(|n| n >= FIRST_VARIABLE) {
                        found.held.insert((file.path.clone(), who));
                        return false;
                    }
                    // A name nothing explains could be any of them.
                    let one = |n| usize::try_from(n).is_ok_and(|n| people.contains(&n));
                    number.is_none_or(one)
                };
                Some(people_in.into_iter().filter(is_one).count() > 0)
            })
        };
        let own = runs.whole(file);
        let mut used = whole.all.iter().filter(|c| check(c, own)).count() > 0;
        for block in runs.parts(file).filter(|_| !own) {
            let text = masked.get(block.span.clone()).unwrap_or_default();
            let part = Commands::read(&file.path, text);
            used |= part.all.iter().filter(|c| check(c, true)).count() > 0;
        }
        found.sure.extend(used.then(|| file.path.clone()));
    }
    Ok(found)
}

/// The arguments that say which people a command moves or changes.
fn people_in(call: &Call) -> Vec<&String> {
    let is_person = |name: &str| {
        name.to_ascii_lowercase()
            .replace('_', "")
            .contains("localid")
    };
    let named = call.names.iter().zip(&call.args);
    let named: Vec<_> = named.filter(|(name, _)| is_person(name)).collect();
    if !named.is_empty() {
        return named.into_iter().map(|(_, arg)| arg).collect();
    }
    let by_place = if ["object", "movement"].iter().any(|k| call.name.contains(k)) {
        call.args.first()
    } else {
        let is_battle = call.name == "trainerbattle" && call.names.is_empty();
        call.args.get(2).filter(|_| is_battle)
    };
    by_place.into_iter().collect()
}

/// Refuses a door something leads to, and says where nobody looked.
pub(super) fn door_can_go(
    source: &Source<'_>,
    map: &MapFile,
    index: usize,
) -> WorkspaceResult<Vec<AuthoringDiagnostic>> {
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
    let (symbols, scripts) = (source.symbols()?, source.scripts()?);
    let macros = Macros::of(&scripts.files);
    for file in &scripts.files {
        let masked = without_macros(&mask_uses(&file.text));
        let commands = Commands::read(&file.path, &masked);
        let leads_here = |command: &Command<'_>| {
            macros.any(command, &mut |call| {
                let door = scripted_door(&commands, call, &here)?;
                Some(
                    door.is_some_and(|door| match commands.number(symbols, door) {
                        // 255 means the two numbers after it are the place.
                        Some(to) => to != 255 && usize::try_from(to).is_ok_and(|to| to >= index),
                        None => true,
                    }),
                )
            })
        };
        if commands.all.iter().any(leads_here) {
            users.push(file.path.clone());
        }
    }
    in_use("DOOR_STILL_USED", "This door, or one after it,", users)?;
    let note = c_not_checked(source, &here, "doors");
    Ok(vec![note.severity(DiagnosticSeverity::Warning)])
}

/// The door in a command such as `warp MAP_X, 2` or `warp MAP_X, 2, 5, 5`, when it is on `maps`.
/// `None` for a command that doesn't itself say where it leads.
fn scripted_door<'c>(
    commands: &Commands<'_>,
    call: &'c Call,
    maps: &[&str],
) -> Option<Option<&'c str>> {
    // An argument nobody filled in could be any map.
    let leads_here = |to: &str| {
        let to = commands.meaning(to);
        to.is_none_or(|to| to.starts_with('\\') || maps.contains(&to))
    };
    if !call.name.contains("warp") {
        return None;
    }
    match call.args.as_slice() {
        // Three are a map and a place.
        [_, _, _] => Some(None),
        [to, door, ..] => Some(leads_here(to).then_some(door.as_str())),
        _ => None,
    }
}

/// C code can name a door or a person by number alone, which nothing here can follow.
fn c_not_checked(source: &Source<'_>, maps: &[&str], what: &str) -> AuthoringDiagnostic {
    // Older code writes `MAP_GROUP(PLACE)`, without the `MAP_`.
    let short = maps.iter().filter_map(|m| m.strip_prefix("MAP_"));
    let uses = c_uses::find(source, &maps.iter().copied().chain(short).collect());
    let is_code = |path: &String| !path.ends_with(".json") && path != MAP_NUMBERS;
    let files: Vec<_> = uses.files.into_iter().filter(is_code).collect();
    let mut message = format!(
        "Cartridge checked the maps and scripts, but not C code or data files, which can use {what}."
    );
    let on = maps.join(" or ");
    if !files.is_empty() {
        message += &format!(" These name {on}: {}.", files.join(", "));
    }
    if uses.incomplete {
        message += " Not every C file could be searched either.";
    }
    let fix = format!("Look in src and include for code that uses {what} on {on}.");
    let note = problem("C_CODE_NOT_CHECKED", None, message, fix);
    if files.is_empty() {
        return note;
    }
    note.with("used_by", files.join(", "))
}

/// Whether anything here already has a name. One nobody can rule out counts.
pub(super) fn is_taken(source: &Source<'_>, name: &str) -> WorkspaceResult<bool> {
    let in_scripts = |file: &ScriptFile| words(&mask_uses(&file.text)).any(|word| word == name);
    Ok(source.symbols()?.may_have(name)
        || source.scripts()?.files.iter().any(in_scripts)
        || !c_uses::is_free(source, name))
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
}

pub(super) fn in_use(code: &str, what: &str, users: Vec<String>) -> WorkspaceResult<()> {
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
