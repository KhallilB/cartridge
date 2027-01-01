//! Uses of a place some way into something, which moves when what is before it changes.

use std::collections::{BTreeMap, BTreeSet};

use super::commands::Commands;
use super::labels::{mask, mask_uses, words};
use super::macro_calls::{Found, Macros};
use super::macro_text::without_macros;
use super::source::Source;
use super::write_out::Writer;
use crate::sdk::WorkspaceResult;

/// A use such as `NAME + 4` or `NAME[4]`, also through a macro or another name, and its file.
pub(super) fn at_offset<'n>(
    source: &Source<'_>,
    names: &BTreeSet<&'n str>,
) -> WorkspaceResult<Option<(&'n str, String)>> {
    let (texts, macros) = (source.texts()?, source.macros()?);
    let mut all = Names::new();
    for name in names {
        for other in macros.other_names(name) {
            all.entry(other).or_insert(name);
        }
    }
    for file in &texts.scripts.files {
        if !is_in(&all, &file.text) {
            continue;
        }
        let shown = mask_uses(&file.text);
        let found = moved(&shown, &all, false);
        if let Some(name) = found.or_else(|| in_commands(macros, &file.path, &shown, &all)) {
            return Ok(Some((name, file.path.clone())));
        }
    }
    for (path, text) in texts.c.iter().filter(|(path, _)| !path.ends_with(".json")) {
        if !is_in(&all, text) {
            continue;
        }
        let shown = mask(text, &["//"]);
        let found = moved(&shown, &all, true);
        if let Some(name) = found.or_else(|| in_code(macros, path, &shown, &all)) {
            return Ok(Some((name, path.clone())));
        }
    }
    Ok(None)
}

/// Each name to look for, and which of the wanted ones it stands for.
type Names<'n> = BTreeMap<String, &'n str>;

/// Whether a text may have one of these. Looking for each of many would read it as often.
fn is_in(all: &Names<'_>, text: &str) -> bool {
    match all.len() {
        0..=8 => all.keys().any(|name| text.contains(name.as_str())),
        _ => words(text).any(|word| all.contains_key(word)),
    }
}

/// The first of these names with a place some way into it.
fn moved<'n>(text: &str, all: &Names<'n>, in_c: bool) -> Option<&'n str> {
    words(text).find_map(|word| {
        let name = all.get(word)?;
        let at = word.as_ptr() as usize - text.as_ptr() as usize;
        let before = text.get(..at).unwrap_or_default();
        let after = text.get(at + word.len()..).unwrap_or_default();
        let after = after.trim_start_matches([' ', '\t', ')']);
        let index = after.strip_prefix('[').map(str::trim_start);
        let index = index.is_some_and(|rest| in_c && !rest.starts_with(']'));
        let before = before.trim_end_matches([' ', '\t', '(', '&']);
        let is_moved = index || after.starts_with(['+', '-']) || before.ends_with('+');
        is_moved.then_some(*name)
    })
}

/// A command that a macro turns into such a use, or that couldn't be written out to its end.
fn in_commands<'n>(macros: &Macros, path: &str, shown: &str, all: &Names<'n>) -> Option<&'n str> {
    let (text, _) = Writer::file(macros, path, &without_macros(shown));
    Commands::read(path, &text).all.iter().find_map(|command| {
        let mut given = command.args.iter().flat_map(|arg| words(arg));
        let own = given.find_map(|word| all.get(word))?;
        let found = macros.any(command, false, &mut |call| {
            let mut args = call.args.iter();
            args.any(|arg| moved(arg, all, false).is_some())
                .then_some(true)
        });
        (found != Found::No).then_some(*own)
    })
}

/// The same for each item in C.
fn in_code<'n>(macros: &Macros, path: &str, shown: &str, all: &Names<'n>) -> Option<&'n str> {
    items(shown).find_map(|item| {
        let own = words(item).find_map(|word| all.get(word))?;
        macros.budget.start();
        let mut writer = Writer::new(macros, path, false);
        let ways = writer.in_c(item);
        let is_moved = |way: &String| moved(way, all, true).is_some();
        (writer.unclear || ways.iter().any(is_moved)).then_some(*own)
    })
}

/// Each part of C code that nothing outside brackets divides, so what is beside it doesn't count.
fn items(shown: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0_usize;
    shown.split(move |letter| {
        match letter {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ';' => depth = 0,
            _ => {}
        }
        depth == 0 && matches!(letter, ';' | ',' | '{' | '}')
    })
}
