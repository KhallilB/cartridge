//! C macros whose text goes on past a comma, and so can set more than the value they stand for.

use std::collections::{BTreeMap, BTreeSet};

use super::c_scan::{is_word, Built, CSource, Token, TokenKind};
use super::labels::{after_define, join_lines};
use super::symbols::Symbols;

/// How many macros in a row are followed, whatever order they are in.
const MOST_ROUNDS: usize = 16;

/// What a macro sets after its own value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Extra {
    fields: BTreeSet<String>,
    /// Something other than `.field = value` comes after a comma.
    unclear: bool,
    /// Other names its text uses, outside any braces.
    names: BTreeSet<String>,
}

impl Extra {
    pub fn is_none(&self) -> bool {
        self.fields.is_empty() && !self.unclear
    }

    pub fn may_set(&self, field: &str) -> bool {
        self.unclear || self.fields.contains(field)
    }
}

/// Every macro some files define, by name.
#[derive(Debug, Clone, Default)]
pub(super) struct Extras(BTreeMap<String, Extra>);

impl Extras {
    pub fn get(&self, name: &str) -> Option<&Extra> {
        self.0.get(name).filter(|extra| !extra.is_none())
    }

    /// Adds what a file defines, whether or not each build has it.
    pub fn add_from(&mut self, text: &str) {
        let text = join_lines(text);
        let lines = text.lines().filter(|line| after_define(line).is_some());
        for line in lines {
            if let Ok(line) = CSource::scan("", line) {
                self.add(&line);
            }
        }
    }

    /// The macros a file uses that nothing found so far defines. A plain one looks like
    /// a variable unless it is all in capitals.
    pub fn not_found<'a>(&self, source: &CSource<'a>, symbols: &Symbols) -> BTreeSet<&'a str> {
        const BUILT_IN: &[&str] = &["_", "__", "sizeof", "defined", "TRUE", "FALSE", "NULL"];
        let after = source.tokens.iter().skip(1).map(|t| t.kind);
        let after = after.chain([TokenKind::Directive]);
        let used = source.tokens.iter().zip(after).filter(|(token, after)| {
            let name = source.str(token);
            let is_plain = name.bytes().all(|b| is_word(b) && !b.is_ascii_lowercase());
            token.kind == TokenKind::Name
                && (*after == TokenKind::Mark(b'(') || is_plain)
                && !BUILT_IN.contains(&name)
                && !name.starts_with("INCBIN_")
                && !self.0.contains_key(name)
                && !symbols.may_have(name)
        });
        used.map(|(token, _)| source.str(token)).collect()
    }

    /// Takes each of these as setting anything at all.
    pub fn refuse(&mut self, names: BTreeSet<&str>) {
        for name in names {
            self.0.entry(name.into()).or_default().unclear = true;
        }
    }

    pub fn add(&mut self, source: &CSource<'_>) {
        let lines = source.tokens.iter();
        let lines = lines.filter(|t| t.kind == TokenKind::Directive && t.built != Built::Never);
        for line in lines {
            let Some(("define", rest)) = source.directive(line) else {
                continue;
            };
            let rest = rest.trim_start();
            let end = rest.bytes().position(|b| !is_word(b)).unwrap_or(rest.len());
            let (name, text) = rest.split_at_checked(end).unwrap_or((rest, ""));
            let text = match text.strip_prefix('(').and_then(|t| t.split_once(')')) {
                Some((_, text)) => text,
                None => text,
            };
            let text = text.replace("\\\r\n", " ").replace("\\\n", " ");
            let found = CSource::scan("", &text).map(|text| extra_in(&text));
            // Text that can't be followed could hold anything.
            let found = found.unwrap_or(Extra {
                unclear: true,
                ..Extra::default()
            });
            let known = self.0.entry(name.into()).or_default();
            known.unclear |= found.unclear;
            known.fields.extend(found.fields);
            known.names.extend(found.names);
        }
    }

    /// Gives each macro what the macros in its text set too.
    pub fn follow(&mut self) {
        for _ in 0..MOST_ROUNDS {
            let mut more = Vec::new();
            for (name, extra) in &self.0 {
                let inner = extra.names.iter().filter_map(|n| self.get(n));
                let adds = |i: &&Extra| {
                    (i.unclear && !extra.unclear) || !i.fields.is_subset(&extra.fields)
                };
                for inner in inner.filter(adds) {
                    more.push((name.clone(), inner.clone()));
                }
            }
            if more.is_empty() {
                return;
            }
            for (name, inner) in more {
                let extra = self.0.entry(name).or_default();
                extra.unclear |= inner.unclear;
                extra.fields.extend(inner.fields);
            }
        }
    }
}

fn extra_in(text: &CSource<'_>) -> Extra {
    let mut found = Extra::default();
    let mut depth = 0_usize;
    for (n, token) in text.tokens.iter().enumerate() {
        match token.kind {
            TokenKind::Mark(b'(' | b'[' | b'{') => depth += 1,
            TokenKind::Mark(b')' | b']' | b'}') => depth = depth.saturating_sub(1),
            TokenKind::Mark(b',') if depth == 0 => {
                let next = text.tokens.get(n + 1..).unwrap_or_default();
                match next {
                    [] => {}
                    [dot, field, equals, ..]
                        if dot.kind == TokenKind::Mark(b'.')
                            && field.kind == TokenKind::Name
                            && equals.kind == TokenKind::Mark(b'=') =>
                    {
                        found.fields.insert(text.str(field).into());
                    }
                    _ => found.unclear = true,
                }
            }
            _ => {}
        }
    }
    let names = outside_braces(&text.tokens).map(|t| text.str(t).to_string());
    found.names = names.collect();
    found
}

/// The names in a value, apart from those in a `{ }`, where a comma starts an item of its own.
pub(super) fn outside_braces(tokens: &[Token]) -> impl Iterator<Item = &Token> {
    let mut depth = 0_usize;
    tokens.iter().filter(move |token| {
        match token.kind {
            TokenKind::Mark(b'{') => depth += 1,
            TokenKind::Mark(b'}') => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth == 0 && token.kind == TokenKind::Name
    })
}
