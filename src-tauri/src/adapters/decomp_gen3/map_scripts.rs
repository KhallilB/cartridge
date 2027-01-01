//! Which scripts a map runs: the one answer every other part asks for.

use std::collections::{BTreeMap, BTreeSet};

use super::commands::Commands;
use super::event_edits::ids_for_events;
use super::labels::{words, Block, ScriptFile};
use super::layout::ALL_SCRIPTS;
use super::macro_calls::Found;
use super::problem::unreadable;
use super::run_ons::run_ons;
use super::script_order::Order;
use super::source::{MapFile, Source};
use super::write_out::Writer;
use crate::sdk::WorkspaceResult;

/// The scripts a map can run, in its own files and in others.
pub(super) struct RunOn {
    folders: BTreeSet<String>,
    /// The text of each script in another file its own lead to, by file.
    reached: BTreeMap<String, Vec<String>>,
    /// Lines that couldn't be written out, so where they lead isn't known, with their files.
    pub unclear: BTreeSet<(String, String)>,
}

impl RunOn {
    /// Whether every script in the file is one of the map's own, or of the map it borrows from.
    pub fn whole(&self, path: &str) -> bool {
        let end = path.match_indices('/').nth(2).map(|(at, _)| at + 1);
        end.and_then(|end| path.get(..end))
            .is_some_and(|folder| self.folders.contains(folder))
    }

    /// The other scripts of a file that the map can get to.
    pub fn parts(&self, file: &ScriptFile) -> &[String] {
        self.reached.get(&file.path).map_or(&[], Vec::as_slice)
    }
}

/// The scripts run on this map, or on one that uses its people.
pub(super) fn run_on(source: &Source<'_>, map: &MapFile) -> WorkspaceResult<RunOn> {
    let here = ids_for_events(source, map)?;
    let maps = source.maps()?.iter();
    let maps: Vec<_> = maps.filter(|m| here.contains(&m.id.as_str())).collect();
    let mut folders = BTreeSet::new();
    for map in &maps {
        let owner = owner(source, map)?;
        if let Some(missing) = map.scripts_from.as_ref().filter(|_| owner.is_none()) {
            let why = format!("this map runs the scripts of {missing}, which isn't a map here");
            return Err(vec![unreadable(&map.path, 1, why)]);
        }
        let own = [Some(map.folder.as_str()), owner.map(|m| m.folder.as_str())];
        folders.extend(own.into_iter().flatten().map(|f| format!("data/maps/{f}/")));
    }
    let mut runs = RunOn {
        folders,
        reached: BTreeMap::new(),
        unclear: BTreeSet::new(),
    };
    let (scripts, macros) = (source.scripts()?, source.macros()?);
    let order = Order::read(scripts, ALL_SCRIPTS);
    let all = &order.all;
    let mut into = BTreeMap::<&str, Vec<&str>>::new();
    for (above, below) in run_ons(all, &|name| macros.stops(name)) {
        into.entry(above).or_default().push(below);
    }
    // Files built on their own can use one label twice, so each of those counts.
    let mut blocks = BTreeMap::<&str, Vec<&Block>>::new();
    let mut next: Vec<&str> = maps.iter().flat_map(|m| words(&m.text)).collect();
    for block in &all.blocks {
        blocks.entry(&block.label).or_default().push(block);
        if runs.whole(order.file_at(block.span.start)) {
            next.push(&block.label);
        }
    }
    let mut seen = BTreeSet::new();
    let mut reached = Vec::new();
    while let Some(label) = next.pop() {
        if !seen.insert(label) {
            continue;
        }
        next.extend(into.get(label).into_iter().flatten());
        for block in blocks.get(label).into_iter().flatten() {
            let path = order.file_at(block.span.start);
            let text = order.script(block);
            let (shown, whole) = Writer::file(macros, path, &text);
            if !whole && !source.budget.ran_out() {
                runs.unclear.insert((path.into(), label.into()));
            }
            let commands = Commands::read(path, &shown);
            let mut looked_up = BTreeSet::new();
            let mut visit = |word: &str| {
                if looked_up.contains(word) {
                    return;
                }
                looked_up.insert(word.to_string());
                let is_label = |word: &str| blocks.contains_key(word);
                for meaning in macros.meanings(&commands, word, &is_label) {
                    let labels = words(meaning).filter_map(|w| blocks.get_key_value(w));
                    next.extend(labels.map(|(label, _)| *label));
                }
            };
            for command in &commands.all {
                macros.budget.start();
                command
                    .args
                    .iter()
                    .flat_map(|arg| words(arg))
                    .for_each(&mut visit);
                let found = macros.any(command, true, &mut |call| {
                    let args = call.args.iter();
                    args.flat_map(|arg| words(arg)).for_each(&mut visit);
                    None
                });
                if found == Found::Unclear && !source.budget.ran_out() {
                    let at = (path.to_string(), command.name.to_string());
                    runs.unclear.insert(at);
                }
            }
            if !runs.whole(path) {
                reached.push((path, text));
            }
        }
    }
    for (path, text) in reached {
        runs.reached.entry(path.into()).or_default().push(text);
    }
    Ok(runs)
}

/// The map whose scripts this one runs in place of its own.
pub(super) fn owner<'s>(
    source: &'s Source<'_>,
    map: &MapFile,
) -> WorkspaceResult<Option<&'s MapFile>> {
    let Some(owner) = &map.scripts_from else {
        return Ok(None);
    };
    let mut maps = source.maps()?.iter();
    Ok(maps.find(|m| m.is_called(owner)))
}
