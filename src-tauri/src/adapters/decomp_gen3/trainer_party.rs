//! The expansion's `trainers.party`: a `=== TRAINER_X ===` line, then `Key: value` lines.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use super::edit::{newline, Edits};
use super::labels::{after_define, first_word, words};
use super::problem::{line_of, unreadable};
use super::source::Source;
use super::symbols::Symbols;
use super::trainers::{Checked, Kind, TrainerField};
use crate::sdk::{FieldValue, WorkspaceResult};

pub(super) const PATH: &str = "src/data/trainers.party";
/// Another line that can say whether a battle is double.
const OTHER_WAY: &str = "Battle Type";

/// A trainer's own lines: from below its `===` line to the first blank line.
pub(super) struct Section {
    id: String,
    start: usize,
    lines: Vec<Range<usize>>,
    /// Just past the last of those lines.
    end: usize,
    /// Where something leaves it to the build which lines are this trainer's, and what.
    unclear: Option<(usize, &'static str)>,
}

fn sections(text: &str) -> Vec<Section> {
    let masked = mask_comments(text).0;
    let mut all: Vec<Section> = Vec::new();
    let (mut at, mut inside, mut conditions) = (0, false, 0_usize);
    for line in masked.split_inclusive('\n') {
        let end = at + line.len();
        let trimmed = line.trim();
        let raw = text.get(at..end).unwrap_or_default();
        let asks = trimmed.strip_prefix('#').map(str::trim_start);
        let asks = asks.filter(|l| ["if", "el", "endif"].iter().any(|w| l.starts_with(w)));
        match asks {
            Some(word) if word.starts_with("if") => conditions += 1,
            Some(word) if word.starts_with("endif") => conditions = conditions.saturating_sub(1),
            _ => {}
        }
        if let Some(id) = trimmed
            .strip_prefix("===")
            .and_then(|l| l.strip_suffix("==="))
        {
            inside = true;
            all.push(Section {
                id: id.trim().into(),
                start: at,
                lines: Vec::new(),
                end,
                unclear: (conditions > 0).then_some((at, "this trainer depends on #if")),
            });
        } else if raw.trim().is_empty() {
            inside = false;
        } else if let Some(section) = all.last_mut().filter(|_| inside) {
            if asks.is_some() {
                section.unclear = Some((at, "this trainer depends on #if"));
            } else if raw.lines().any(|line| line.trim().is_empty()) {
                let why = "a comment with an empty line in it may end this trainer's lines";
                section.unclear = Some((at, why));
            } else if !trimmed.is_empty() {
                section.lines.push(at..end);
            }
            section.end = end;
        }
        at = end;
    }
    all
}

/// Only `/* */` hides text here: a quote is an ordinary letter in this format.
/// A comment counts as part of one line. Also gives where one that never ends starts.
fn mask_comments(text: &str) -> (String, Option<usize>) {
    let mut out = String::with_capacity(text.len());
    let (mut rest, mut open) = (text, None);
    while let Some(start) = rest.find("/*") {
        let (before, comment) = rest.split_at(start);
        out.push_str(before);
        let end = comment.find("*/").map(|n| n + 2);
        open = end.is_none().then_some(out.len());
        let (comment, after) = comment.split_at(end.unwrap_or(comment.len()));
        out.push_str(&" ".repeat(comment.len()));
        rest = after;
    }
    (out + rest, open)
}

pub(super) fn ids(text: &str) -> Vec<String> {
    sections(text).into_iter().map(|s| s.id).collect()
}

/// Each trainer's lines, by name.
pub(super) fn by_id(text: &str) -> BTreeMap<String, Vec<Section>> {
    let mut all = BTreeMap::<String, Vec<Section>>::new();
    for section in sections(text) {
        all.entry(section.id.clone()).or_default().push(section);
    }
    all
}

/// The one section for a trainer; two would mean the build picks one.
fn only<'s>(text: &str, found: &[&'s Section]) -> WorkspaceResult<Option<&'s Section>> {
    match found.get(1) {
        Some(second) => {
            let line = line_of(text, second.end).saturating_sub(1);
            let why = format!("{} is here twice", second.id);
            Err(vec![unreadable(PATH, line, why)])
        }
        None => Ok(found.first().copied()),
    }
}

/// The value on a `Key: value` line.
fn value_span(text: &str, line: &Range<usize>, key: &str) -> Option<Range<usize>> {
    let raw = text.get(line.clone())?;
    let after = raw.strip_prefix(key)?.strip_prefix(':')?;
    let from = line.end - after.len() + (after.len() - after.trim_start_matches([' ', '\t']).len());
    let to = line.start + raw.trim_end().len();
    Some(from.min(to)..to)
}

pub(super) fn read(
    source: &Source<'_>,
    text: &str,
    found: &[Section],
    fields: &[TrainerField],
) -> WorkspaceResult<Option<BTreeMap<String, FieldValue>>> {
    let Some(section) = only(text, &found.iter().collect::<Vec<_>>())? else {
        return Ok(None);
    };
    let symbols = source.symbols()?;
    let mut all = BTreeMap::new();
    for field in fields {
        let spans = section
            .lines
            .iter()
            .find_map(|l| value_span(text, l, field.key));
        let Some(raw) = spans.and_then(|span| text.get(span)) else {
            continue;
        };
        let value = value_of(symbols, raw, field);
        all.extend(value.map(|value| (field.name.to_string(), value)));
    }
    Ok(Some(all))
}

/// `None` when the file's words stand for nothing this folder defines.
fn value_of(symbols: &Symbols, raw: &str, field: &TrainerField) -> Option<FieldValue> {
    match field.kind {
        Kind::Name => Some(FieldValue::Text(raw.into())),
        Kind::Symbol(prefixes) => to_symbol(symbols, raw, prefixes).map(FieldValue::Text),
        Kind::Symbols(prefixes, _) => {
            let words = raw.split('/').map(str::trim).filter(|w| !w.is_empty());
            let names: Option<Vec<_>> = words.map(|w| to_symbol(symbols, w, prefixes)).collect();
            names.map(|n| FieldValue::List(n.into_iter().map(FieldValue::Text).collect()))
        }
        Kind::Switch => match raw {
            "Yes" => Some(FieldValue::Bool(true)),
            "No" => Some(FieldValue::Bool(false)),
            _ => None,
        },
        Kind::Shown => None,
    }
}

pub(super) fn update(
    source: &Source<'_>,
    text: &str,
    id: &str,
    changes: &[(&TrainerField, Checked)],
) -> WorkspaceResult<Option<Edits>> {
    let all = sections(text);
    let found: Vec<_> = all.iter().filter(|s| s.id == id).collect();
    let Some(section) = only(text, &found)? else {
        return Ok(None);
    };
    let symbols = source.symbols()?;
    let (mut edits, mut problems) = (Edits::default(), Vec::new());
    let refuse = |at: usize, why: String| unreadable(PATH, line_of(text, at), why);
    let (masked, open) = mask_comments(text);
    // The file's tool writes these in order, and C keeps the last one with a number.
    let later = all.iter().filter(|s| s.end > section.end);
    for other in later.filter(|s| s.id != id) {
        if symbols.are_same(id, &other.id) != Some(false) {
            let why = format!("{} may be {id} again, under another name", other.id);
            return Err(vec![refuse(other.start, why)]);
        }
    }
    let below = masked.get(section.end..).unwrap_or_default();
    let mut at = section.end;
    for line in below.split_inclusive('\n') {
        let word = line.trim_start().strip_prefix('#').map(str::trim_start);
        if word.is_some_and(|word| word.starts_with("include")) {
            return Err(vec![refuse(at, format!("this file may set {id} again"))]);
        }
        at += line.len();
    }
    let replaced = replaced(source, &masked)?;
    let unknown = section.lines.iter().find_map(|line| {
        let text = masked.get(line.clone()).unwrap_or_default();
        let why = match text.contains(':') {
            false => "this line has no \"Key: value\"",
            true => "a macro may change what this line says",
        };
        let is_plain = text.contains(':') && !words(text).any(&replaced);
        (!is_plain).then_some((line.start, why))
    });
    let open = open.map(|at| (at, "this comment never ends"));
    if let Some((at, why)) = open.or(section.unclear).or(unknown) {
        return Err(vec![refuse(at, why.into())]);
    }
    for (field, value) in changes {
        let new = match (value, field.kind) {
            (Checked::Name(name), _) => Some(name.clone()),
            (Checked::Symbol(name), Kind::Symbol(prefixes)) => to_words(symbols, name, prefixes),
            (Checked::Symbols(names), Kind::Symbols(prefixes, _)) => {
                let words: Option<Vec<_>> = names
                    .iter()
                    .map(|n| to_words(symbols, n, prefixes))
                    .collect();
                words.map(|w| w.join(" / "))
            }
            (Checked::Switch(on), _) => Some(if *on { "Yes" } else { "No" }.into()),
            _ => None,
        };
        let Some(new) = new else {
            problems.push(refuse(
                section.end,
                format!("{} has no short form this file can hold", field.name),
            ));
            continue;
        };
        if words(&new).any(&replaced) {
            let why = format!("a macro may change what {new} means here");
            problems.push(refuse(section.end, why));
            continue;
        }
        let mut lines = section
            .lines
            .iter()
            .filter_map(|l| value_span(text, l, field.key));
        match (lines.next(), lines.next()) {
            (Some(span), None) => {
                let old = text.get(span.clone()).unwrap_or_default();
                if old.contains("/*") || old.contains("//") {
                    problems.push(refuse(
                        span.start,
                        format!("{} shares its line with a comment", field.key),
                    ));
                } else if !old.is_empty() && value_of(symbols, old, field).is_none() {
                    let why = format!("{old:?} isn't something Cartridge knows for {}", field.key);
                    problems.push(refuse(span.start, why));
                } else if old != new {
                    // `Name:` with nothing after it still needs the space.
                    let at_colon = text.get(..span.start).is_some_and(|t| t.ends_with(':'));
                    edits.replace(span, if at_colon { format!(" {new}") } else { new });
                }
            }
            (None, _)
                if section
                    .lines
                    .iter()
                    .any(|l| starts_with(&masked, l, field.key)) =>
            {
                let why = format!("{} doesn't start its line", field.key);
                problems.push(refuse(section.end, why));
            }
            (None, _)
                if matches!(field.kind, Kind::Switch) && has_line(text, section, OTHER_WAY) =>
            {
                let why = format!(
                    "{id} has a {OTHER_WAY} line, which may set {} too",
                    field.key
                );
                problems.push(refuse(section.end, why));
            }
            // The file's tool ignores a key it doesn't know, so only one in use is added.
            (None, _) if !all.iter().any(|s| has_line(text, s, field.key)) => {
                let why = format!("no trainer here says how this file writes {}", field.key);
                problems.push(refuse(section.end, why));
            }
            (None, _) => {
                let nl = newline(text);
                let lead = if text.get(..section.end).is_some_and(|t| t.ends_with('\n')) {
                    ""
                } else {
                    nl
                };
                edits.insert(section.end, format!("{lead}{}: {new}{nl}", field.key));
            }
            (Some(span), Some(_)) => {
                problems.push(refuse(span.start, format!("{id} sets {} twice", field.key)));
            }
        }
    }
    problems.is_empty().then_some(Some(edits)).ok_or(problems)
}

/// Which words a macro in this file, or in one it includes, puts something else in place of.
fn replaced<'s>(
    source: &'s Source<'_>,
    masked: &str,
) -> WorkspaceResult<impl Fn(&str) -> bool + use<'s>> {
    let own = masked.lines().filter_map(after_define);
    let own: BTreeSet<_> = own.map(|rest| first_word(rest).0.to_string()).collect();
    let mut lines = masked
        .lines()
        .filter_map(|l| l.trim_start().strip_prefix('#'));
    let includes = lines.any(|line| line.trim_start().starts_with("include"));
    let macros = includes.then(|| source.macros()).transpose()?;
    Ok(move |word: &str| own.contains(word) || macros.is_some_and(|m| m.has(word)))
}

/// Whether a line sets `key` once the space and comments before it are gone.
fn starts_with(masked: &str, line: &Range<usize>, key: &str) -> bool {
    let line = masked.get(line.clone()).unwrap_or_default().trim_start();
    let rest = line.strip_prefix(key).map(str::trim_start);
    rest.is_some_and(|rest| rest.starts_with(':'))
}

fn has_line(text: &str, section: &Section, key: &str) -> bool {
    let mut lines = section.lines.iter();
    lines.any(|line| value_span(text, line, key).is_some())
}

/// `Check Bad Move` stands for `AI_FLAG_CHECK_BAD_MOVE`, when this folder has that name.
fn to_symbol(symbols: &Symbols, words: &str, prefixes: &[&str]) -> Option<String> {
    let mut name = String::new();
    for letter in words.chars() {
        match letter {
            _ if letter.is_ascii_alphanumeric() => name.push(letter.to_ascii_uppercase()),
            _ if !name.is_empty() && !name.ends_with('_') => name.push('_'),
            _ => {}
        }
    }
    let name = name.trim_end_matches('_');
    prefixes
        .iter()
        .map(|p| format!("{p}{name}"))
        .find(|full| symbols.has(full))
}

/// The file's words for a name, only when they stand for exactly that name.
fn to_words(symbols: &Symbols, name: &str, prefixes: &[&str]) -> Option<String> {
    prefixes.iter().find_map(|prefix| {
        let title = |word: &str| {
            let (first, rest) = word.split_at_checked(1).unwrap_or((word, ""));
            first.to_string() + &rest.to_ascii_lowercase()
        };
        let words: Vec<_> = name.strip_prefix(prefix)?.split('_').map(title).collect();
        let words = words.join(" ");
        (to_symbol(symbols, &words, prefixes).as_deref() == Some(name)).then_some(words)
    })
}
