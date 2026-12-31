//! Which scripts a map runs: the one answer every other part asks for.

use std::collections::{BTreeMap, BTreeSet};

use super::commands::statements;
use super::event_edits::ids_for_events;
use super::labels::{first_word, mask_uses, Block, ScriptFile};
use super::source::{MapFile, Source};
use crate::sdk::WorkspaceResult;

/// The scripts a map can run, in its own files and in others.
pub(super) struct RunOn<'s> {
    folders: Vec<String>,
    /// Scripts of other files its own lead to, by file.
    reached: BTreeMap<&'s str, BTreeSet<usize>>,
}

impl RunOn<'_> {
    /// Whether every script in the file is one of the map's own, or of the map it borrows from.
    pub fn whole(&self, file: &ScriptFile) -> bool {
        self.folders.iter().any(|f| file.path.starts_with(f))
    }

    /// The other scripts of a file that the map can get to.
    pub fn parts<'f>(&'f self, file: &'f ScriptFile) -> impl Iterator<Item = &'f Block> {
        let here = self.reached.get(file.path.as_str());
        let all = here.into_iter().flatten();
        all.filter_map(|at| file.blocks.get(*at))
    }
}

/// The scripts run on this map, or on one that uses its people.
pub(super) fn run_on<'s>(source: &'s Source<'_>, map: &MapFile) -> WorkspaceResult<RunOn<'s>> {
    let here = ids_for_events(source, map)?;
    let maps = source.maps()?.iter();
    let maps: Vec<_> = maps.filter(|m| here.contains(&m.id.as_str())).collect();
    let mut folders = Vec::new();
    for map in &maps {
        let own = [
            Some(map.folder.as_str()),
            owner(source, map)?.map(|m| m.folder.as_str()),
        ];
        folders.extend(own.into_iter().flatten().map(|f| format!("data/maps/{f}/")));
    }
    let mut runs = RunOn {
        folders,
        reached: BTreeMap::new(),
    };
    let scripts = source.scripts()?;
    let texts: BTreeMap<&str, String> = scripts
        .files
        .iter()
        .map(|f| (f.path.as_str(), mask_uses(&f.text)))
        .collect();
    let own = scripts.files.iter().filter(|f| runs.whole(f));
    let own = own.filter_map(|f| texts.get(f.path.as_str()).map(String::as_str));
    let mut next: Vec<&str> = maps.iter().map(|m| m.text.as_str()).chain(own).collect();
    while let Some(text) = next.pop() {
        for word in text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
            let Some((file, block)) = scripts.find(word).filter(|(f, _)| !runs.whole(f)) else {
                continue;
            };
            let first = file.blocks.iter().position(|b| b.label == block.label);
            // One that doesn't end goes on into the script below it.
            for (at, block) in file.blocks.iter().enumerate().skip(first.unwrap_or(0)) {
                if !runs.reached.entry(&file.path).or_default().insert(at) {
                    break;
                }
                let text = texts.get(file.path.as_str());
                let text = text
                    .and_then(|t| t.get(block.span.clone()))
                    .unwrap_or_default();
                next.push(text);
                if stops(text) {
                    break;
                }
            }
        }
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

fn stops(text: &str) -> bool {
    const ENDS: &[&str] = &["end", "return", "goto", "gotostd", "step_end"];
    let words = statements(text).map(first_word).map(|(word, _)| word);
    let last = words.filter(|word| !word.is_empty()).last();
    last.is_none_or(|word| word.starts_with('.') || ENDS.contains(&word))
        && !text.trim().ends_with(':')
}
