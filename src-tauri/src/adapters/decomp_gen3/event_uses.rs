//! What still uses a person or a door, and what a search for that can't see.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use super::c_uses;
use super::commands::{Command, Commands};
use super::event_calls::{Here, People, Use};
use super::event_edits::{ids_for_events, names_people};
use super::labels::{words, ScriptFile};
use super::macro_calls::Found;
use super::macro_text::without_macros;
use super::map_scripts;
use super::numbers::parse_number;
use super::problem::{problem, Details};
use super::source::{MapFile, Source};
use super::write_out::Writer;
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
        if words(&file.masked).any(|word| word == name) {
            users.push(file.path.clone());
        }
    }
    Ok(users)
}

/// C code can use a person's name too, and only a build would show that it's gone.
pub(super) fn c_warnings(
    source: &Source<'_>,
    name: &str,
) -> WorkspaceResult<Vec<AuthoringDiagnostic>> {
    let (texts, names) = (source.texts()?, [name].into());
    let files = c_uses::find(texts, &names).join(", ");
    let mut all = Vec::new();
    if !files.is_empty() {
        let message = format!("{files} uses the name {name}, and wouldn't build without it.");
        let used = problem("PERSON_USED_IN_C", None, message, "Change the C code too.");
        all.push(
            used.with("used_by", files)
                .severity(DiagnosticSeverity::Warning),
        );
    }
    all.extend(c_uses::unseen(source, &names)?);
    Ok(all)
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
    notes.extend(by_number.unsure.note("this person"));
    let what = "people by their number";
    notes.push(c_not_checked(source, &ids_for_events(source, map)?, what)?);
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

/// Commands Cartridge can't follow that name a map or a number, and the files they are in.
#[derive(Default)]
struct Unsure(BTreeSet<(String, String)>);

impl Unsure {
    /// The answer for `Macros::any`, after noting a command nobody can follow.
    fn decide(&mut self, found: Use, file: &ScriptFile, command: &Command<'_>) -> Option<bool> {
        if found == Use::Unsure {
            self.add(file, command);
        }
        (found != Use::LookInside).then_some(found == Use::Yes)
    }

    /// The text with its lists written out, after noting one that couldn't be.
    fn written_out(&mut self, here: &Here<'_>, file: &ScriptFile, text: &str) -> String {
        let (text, whole) = Writer::file(here.macros, &file.path, text);
        if !whole && !here.macros.budget.ran_out() {
            self.0.insert((file.path.clone(), "a list".into()));
        }
        text
    }

    fn add(&mut self, file: &ScriptFile, command: &Command<'_>) {
        self.0.insert((file.path.clone(), command.name.into()));
    }

    /// Whether the command is a use. One that couldn't be written out is noted, unless the
    /// whole edit is said to be unclear anyway.
    fn uses(&mut self, found: Found, source: &Source<'_>, at: (&ScriptFile, &Command<'_>)) -> bool {
        if found == Found::Unclear && !source.budget.ran_out() {
            self.add(at.0, at.1);
        }
        found == Found::Yes
    }

    fn note(self, what: &str) -> Option<AuthoringDiagnostic> {
        let files: BTreeSet<_> = self.0.iter().map(|(file, _)| file.as_str()).collect();
        let commands: BTreeSet<_> = self.0.iter().map(|(_, name)| name.as_str()).collect();
        let files = files.into_iter().collect::<Vec<_>>().join(", ");
        let commands = commands.into_iter().collect::<Vec<_>>().join(", ");
        let message = format!("Cartridge can't tell whether {commands} in {files} uses {what}.");
        let fix = format!("Look at {commands} there, and change it first if it does.");
        let note = problem("SCRIPT_USE_NOT_CHECKED", None, message, fix);
        let note = note.with("used_by", files).with("commands", commands);
        (!self.0.is_empty()).then(|| note.severity(DiagnosticSeverity::Warning))
    }
}

#[derive(Default)]
struct ByNumber {
    /// The files that use one of these people, or may do.
    sure: Vec<String>,
    /// A file, and the variable that says who it means.
    held: BTreeSet<(String, String)>,
    unsure: Unsure,
}

/// Which scripts move or change one of these people by number, or by a name for it.
fn number_users(
    source: &Source<'_>,
    map: &MapFile,
    numbers: RangeInclusive<usize>,
) -> WorkspaceResult<ByNumber> {
    let (here, runs) = (Here::of(source, map)?, map_scripts::run_on(source, map)?);
    let names = people_names(source)?;
    let people = People { numbers, names };
    loop {
        let found = number_users_once(source, &here, &runs, &people)?;
        // A variable found to hold who was talked to may have been asked about before that.
        if !here.talked_to.follow_copies(here.macros) {
            return Ok(found);
        }
    }
}

fn number_users_once(
    source: &Source<'_>,
    here: &Here<'_>,
    runs: &map_scripts::RunOn,
    people: &People,
) -> WorkspaceResult<ByNumber> {
    let mut found = ByNumber::default();
    found.unsure.0.extend(here.macros.unmade.iter().cloned());
    found.unsure.0.extend(runs.unclear.iter().cloned());
    for file in &source.scripts()?.files {
        let text = found
            .unsure
            .written_out(here, file, &without_macros(&file.masked));
        let parts = runs.parts(file).iter();
        let parts: Vec<_> = parts
            .map(|text| found.unsure.written_out(here, file, text))
            .collect();
        let whole = Commands::read(&file.path, &text);
        let ByNumber { held, unsure, .. } = &mut found;
        let mut check = |command: &Command<'_>, ours: bool| {
            let mut held = |variable: &str| {
                held.insert((file.path.clone(), variable.into()));
            };
            let found = here.macros.any(command, false, &mut |call| {
                let answer = here.person(&whole, call, people, ours, &mut held);
                unsure.decide(answer, file, command)
            });
            unsure.uses(found, source, (file, command))
        };
        let ours = runs.whole(&file.path);
        let mut used = whole.all.iter().filter(|c| check(c, ours)).count() > 0;
        for text in &parts {
            let part = Commands::read(&file.path, text);
            used |= part.all.iter().filter(|c| check(c, true)).count() > 0;
        }
        found.sure.extend(used.then(|| file.path.clone()));
    }
    Ok(found)
}

/// Refuses a door something leads to, and says where nobody looked.
pub(super) fn door_can_go(
    source: &Source<'_>,
    map: &MapFile,
    index: usize,
) -> WorkspaceResult<Vec<AuthoringDiagnostic>> {
    let ids = ids_for_events(source, map)?;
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
                .is_some_and(|m| ids.contains(&m.as_str()));
            let itself = other.id == map.id && n == index;
            let to = door
                .text("dest_warp_id")
                .and_then(|to| to.parse::<usize>().ok());
            if leads_here && !itself && to.is_none_or(|to| to >= index) {
                users.push(format!("{}:{n}", other.id));
            }
        }
    }
    let here = Here::of(source, map)?;
    let mut unsure = Unsure(here.macros.unmade.clone());
    for file in &source.scripts()?.files {
        let text = unsure.written_out(&here, file, &without_macros(&file.masked));
        let commands = Commands::read(&file.path, &text);
        let mut leads_here = |command: &&Command<'_>| {
            let found = here.macros.any(command, false, &mut |call| {
                unsure.decide(here.door(&commands, call, index), file, command)
            });
            unsure.uses(found, source, (file, command))
        };
        let used = commands.all.iter().filter(&mut leads_here).count() > 0;
        users.extend(used.then(|| file.path.clone()));
    }
    in_use("DOOR_STILL_USED", "This door, or one after it,", users)?;
    let mut notes: Vec<_> = unsure.note("this door").into_iter().collect();
    let note = c_not_checked(source, &ids, "doors")?;
    notes.push(note.severity(DiagnosticSeverity::Warning));
    Ok(notes)
}

/// C code can name a door or a person by number alone, which nothing here can follow.
fn c_not_checked(
    source: &Source<'_>,
    maps: &[&str],
    what: &str,
) -> WorkspaceResult<AuthoringDiagnostic> {
    // Older code writes `MAP_GROUP(PLACE)`, without the `MAP_`.
    let short = maps.iter().filter_map(|m| m.strip_prefix("MAP_"));
    let texts = source.texts()?;
    let files = c_uses::find(texts, &maps.iter().copied().chain(short).collect());
    let is_code = |path: &String| !path.ends_with(".json") && path != MAP_NUMBERS;
    let files: Vec<_> = files.into_iter().filter(is_code).collect();
    let mut message = format!(
        "C code and data files can use {what} too, and so can a script line that writes only \
         plain numbers or hands one to C code. Cartridge can't follow those, so check them by hand."
    );
    let on = maps.join(" or ");
    if !files.is_empty() {
        message += &format!(" These name {on}: {}.", files.join(", "));
    }
    if texts.incomplete {
        message += " Not every file could be searched either.";
    }
    let fix = format!("Look in data, src and include for what uses {what} on {on}.");
    let note = problem("C_CODE_NOT_CHECKED", None, message, fix);
    if files.is_empty() {
        return Ok(note);
    }
    Ok(note.with("used_by", files.join(", ")))
}

/// Whether anything here already has a name. One nobody can rule out counts.
pub(super) fn is_taken(source: &Source<'_>, name: &str) -> WorkspaceResult<bool> {
    let in_scripts = |file: &ScriptFile| words(&file.masked).any(|word| word == name);
    Ok(source.symbols()?.may_have(name)
        || source.scripts()?.files.iter().any(in_scripts)
        || !c_uses::taken(source, &[name].into())?.is_empty())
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
