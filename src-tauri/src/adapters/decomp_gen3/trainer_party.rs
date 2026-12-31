//! The expansion's `trainers.party`: a `=== TRAINER_X ===` line, then `Key: value` lines.

use std::collections::BTreeMap;
use std::ops::Range;

use super::edit::{newline, Edits};
use super::problem::{line_of, unreadable};
use super::source::Source;
use super::symbols::Symbols;
use super::trainers::{Checked, Kind, TrainerField};
use crate::sdk::{FieldValue, WorkspaceResult};

pub(super) const PATH: &str = "src/data/trainers.party";

/// A trainer's own lines: from below its `===` line to the first blank line.
struct Section {
    id: String,
    lines: Vec<Range<usize>>,
    /// Just past the last of those lines.
    end: usize,
}

fn sections(text: &str) -> Vec<Section> {
    let masked = mask_comments(text);
    let mut all: Vec<Section> = Vec::new();
    let (mut at, mut inside) = (0, false);
    for line in masked.split_inclusive('\n') {
        let end = at + line.len();
        let trimmed = line.trim();
        if let Some(id) = trimmed
            .strip_prefix("===")
            .and_then(|l| l.strip_suffix("==="))
        {
            inside = true;
            all.push(Section {
                id: id.trim().into(),
                lines: Vec::new(),
                end,
            });
        } else if text.get(at..end).is_some_and(|l| l.trim().is_empty()) {
            inside = false;
        } else if let Some(section) = all.last_mut().filter(|_| inside) {
            if !trimmed.is_empty() {
                section.lines.push(at..end);
            }
            section.end = end;
        }
        at = end;
    }
    all
}

/// Only `/* */` hides text here: a quote is an ordinary letter in this format.
fn mask_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("/*") {
        let (before, comment) = rest.split_at(start);
        out.push_str(before);
        let len = comment.find("*/").map_or(comment.len(), |n| n + 2);
        let (comment, after) = comment.split_at(len);
        out.extend(comment.bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }));
        rest = after;
    }
    out + rest
}

pub(super) fn ids(text: &str) -> Vec<String> {
    sections(text).into_iter().map(|s| s.id).collect()
}

/// The one section for `id`; two would mean the build picks one.
fn find(text: &str, id: &str) -> WorkspaceResult<Option<Section>> {
    let mut found = sections(text).into_iter().filter(|s| s.id == id);
    let first = found.next();
    match found.next() {
        Some(second) => {
            let line = line_of(text, second.end).saturating_sub(1);
            Err(vec![unreadable(PATH, line, format!("{id} is here twice"))])
        }
        None => Ok(first),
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
    id: &str,
    fields: &[TrainerField],
) -> WorkspaceResult<Option<BTreeMap<String, FieldValue>>> {
    let Some(section) = find(text, id)? else {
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
    let Some(section) = find(text, id)? else {
        return Ok(None);
    };
    let symbols = source.symbols()?;
    let (mut edits, mut problems) = (Edits::default(), Vec::new());
    let refuse = |at: usize, why: String| unreadable(PATH, line_of(text, at), why);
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
            (None, _) if !may_add(text, &section, field.key) => {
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

/// The file's tool ignores a key it doesn't know, so only one another trainer uses is added.
fn may_add(text: &str, section: &Section, key: &str) -> bool {
    let has = |s: &Section, key| s.lines.iter().any(|l| value_span(text, l, key).is_some());
    !has(section, "Battle Type") && sections(text).iter().any(|s| has(s, key))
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
