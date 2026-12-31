//! Uses of a place some way into something, which moves when what is before it changes.

use std::collections::BTreeSet;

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
    let mut all = Vec::new();
    for name in names {
        let others = macros.other_names(name).into_iter();
        all.extend(others.map(|other| (other, *name)));
    }
    for file in &texts.scripts.files {
        let some = in_text(&all, &file.text);
        if some.is_empty() {
            continue;
        }
        let shown = mask_uses(&file.text);
        let found = some.iter().find(|(name, _)| moves(&shown, name, false));
        let found = found.or_else(|| in_commands(macros, &file.path, &shown, &some));
        if let Some((_, name)) = found {
            return Ok(Some((name, file.path.clone())));
        }
    }
    for (path, text) in texts.c.iter().filter(|(path, _)| !path.ends_with(".json")) {
        let some = in_text(&all, text);
        if some.is_empty() {
            continue;
        }
        let shown = mask(text, &["//"]);
        let found = some.iter().find(|(name, _)| moves(&shown, name, true));
        if let Some((_, name)) = found.or_else(|| in_code(macros, path, &shown, &some)) {
            return Ok(Some((name, path.clone())));
        }
    }
    Ok(None)
}

/// A name to look for, and which of the wanted ones it stands for.
type Name<'n> = (String, &'n str);

fn in_text<'n>(all: &[Name<'n>], text: &str) -> Vec<Name<'n>> {
    let some = all.iter().filter(|(name, _)| text.contains(name.as_str()));
    some.cloned().collect()
}

fn moves(text: &str, name: &str, in_c: bool) -> bool {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices(name).any(|(at, _)| {
        let before = text.get(..at).unwrap_or_default();
        let after = text.get(at + name.len()..).unwrap_or_default();
        let whole = !before.ends_with(is_word) && !after.starts_with(is_word);
        let after = after.trim_start_matches([' ', '\t', ')']);
        let index = after.strip_prefix('[').map(str::trim_start);
        let index = index.is_some_and(|rest| in_c && !rest.starts_with(']'));
        let before = before.trim_end_matches([' ', '\t', '(', '&']);
        whole && (index || after.starts_with(['+', '-']) || before.ends_with('+'))
    })
}

/// A command that a macro turns into such a use, or that couldn't be written out to its end.
fn in_commands<'a, 'n>(
    macros: &Macros,
    path: &str,
    shown: &str,
    some: &'a [Name<'n>],
) -> Option<&'a Name<'n>> {
    let mut writer = Writer::new(macros, path, false);
    let text = writer.unrolled(&without_macros(shown)).into_owned();
    let all = Commands::read(path, &text).all;
    all.iter().find_map(|command| {
        let mut given = command.args.iter().flat_map(|arg| words(arg));
        let own = some
            .iter()
            .find(|(name, _)| given.any(|word| word == name))?;
        let found = macros.any(command, false, &mut |call| {
            let mut args = call.args.iter();
            args.any(|arg| some.iter().any(|(name, _)| moves(arg, name, false)))
                .then_some(true)
        });
        (found != Found::No).then_some(own)
    })
}

/// The same for each item in C.
fn in_code<'a, 'n>(
    macros: &Macros,
    path: &str,
    shown: &str,
    some: &'a [Name<'n>],
) -> Option<&'a Name<'n>> {
    items(shown).find_map(|item| {
        let own = |(name, _): &&Name<'_>| words(item).any(|word| word == name);
        let own = some.iter().find(own)?;
        macros.budget.start();
        let mut writer = Writer::new(macros, path, false);
        let ways = writer.in_c(item);
        let moved = |way: &String| some.iter().any(|(name, _)| moves(way, name, true));
        (writer.unclear || ways.iter().any(moved)).then_some(own)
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
