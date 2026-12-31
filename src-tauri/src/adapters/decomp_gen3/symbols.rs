//! The names this folder defines in `include/constants`, and the closest one to a wrong name.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use super::budget::Budget;
use super::c_scan::{is_word, Built, CSource, Token, TokenKind};
use super::labels::words;
use super::numbers::Counted;
use super::problem::{problem, Details};
use crate::sdk::{AuthoringDiagnostic, DiagnosticSeverity, WorkspaceFiles, WorkspaceResult};

pub(super) const CONSTANTS_DIR: &str = "include/constants";

#[derive(Debug, Default)]
pub(super) struct Symbols {
    pub(super) all: BTreeMap<String, Defined>,
    /// The members of each `enum`, in order.
    pub(super) enums: Vec<Vec<Member>>,
    /// Every word of the headers that can't be followed.
    unread: BTreeSet<String>,
    /// Names that were used and that some builds don't have.
    unsure: RefCell<BTreeSet<String>>,
    pub(super) counted: RefCell<Counted>,
    /// The edit's, so numbers and macros share one.
    pub budget: Rc<Budget>,
}

#[derive(Debug)]
pub(super) struct Defined {
    /// More than one when the build picks.
    pub values: BTreeSet<Value>,
    built: Built,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Value {
    Written(String),
    /// Which `enum`, and its place in it.
    Member(usize, usize),
}

#[derive(Debug)]
pub(super) struct Member {
    pub number: MemberNumber,
    /// Some builds have the `enum` without it.
    pub optional: bool,
}

#[derive(Debug)]
pub(super) enum MemberNumber {
    /// One more than the member before.
    Next,
    Set(String),
    /// A macro or something else that can't be followed is here or just before.
    Unknown,
}

impl Symbols {
    pub fn load(files: &dyn WorkspaceFiles) -> WorkspaceResult<Self> {
        let mut symbols = Self::default();
        for name in files.list(CONSTANTS_DIR)? {
            if !name.ends_with(".h") {
                continue;
            }
            let path = format!("{CONSTANTS_DIR}/{name}");
            let Some(bytes) = files.read(&path)? else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            // A header that can't be followed adds no names, so a use of one is refused.
            if let Ok(source) = CSource::scan(&path, &text) {
                symbols.add(&source);
            } else {
                symbols.unread.extend(words(&text).map(String::from));
            }
        }
        Ok(symbols)
    }

    /// Adds a file outside the constants when it gives a name with one of these prefixes a number.
    pub fn add_from(&mut self, path: &str, text: &str, prefixes: &[&str]) {
        let Ok(source) = CSource::scan(path, text) else {
            self.unread.extend(words(text).map(String::from));
            return;
        };
        let found = Self::of(&source);
        let mut wanted = prefixes.iter().flat_map(|p| found.starting_with(p));
        if wanted.next().is_some() {
            self.add(&source);
        }
    }

    /// The names one file defines.
    pub fn of(source: &CSource<'_>) -> Self {
        let mut symbols = Self::default();
        symbols.add(source);
        symbols
    }

    pub(super) fn add(&mut self, source: &CSource<'_>) {
        // What was worked out before may be different now.
        self.counted.take();
        let mut found = Vec::new();
        for (n, token) in source.tokens.iter().enumerate() {
            if token.kind == TokenKind::Directive {
                if let Some((name, value)) = definition(source, token) {
                    found.push((n, name, Value::Written(value)));
                }
            } else if token.kind == TokenKind::Name && source.str(token) == "enum" {
                let mut members = Vec::new();
                for (n, name, member) in enum_members(source, n) {
                    found.push((n, name, Value::Member(self.enums.len(), members.len())));
                    members.push(member);
                }
                self.enums.push(members);
            }
        }
        let built = |n: usize| source.tokens.get(n).map_or(Built::Never, |t| t.built);
        found.retain(|(n, ..)| built(*n) != Built::Never);
        found.sort_by_key(|(n, ..)| *n);
        let places: Vec<_> = found.iter().map(|(n, name, _)| (*n, *name)).collect();
        let sure = source.in_every_build(&places);
        for (n, name, value) in found {
            let built = if sure.contains(name) {
                Built::Always
            } else {
                built(n)
            };
            let known = self.all.entry(name.into()).or_insert(Defined {
                values: BTreeSet::new(),
                built,
            });
            known.values.insert(value);
            known.built = known.built.min(built);
        }
    }

    pub fn has(&self, name: &str) -> bool {
        self.all.contains_key(name)
    }

    /// Names in a header that can't be followed, whose numbers nobody can tell.
    pub fn unread_with<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a str> {
        let from = self.unread.range(prefix.to_string()..);
        let names = from.take_while(move |name| name.starts_with(prefix));
        names
            .map(String::as_str)
            .filter(move |name| !self.has(name))
    }

    /// Like `has`, for a name that must be new: one in a header that can't be followed counts.
    pub fn may_have(&self, name: &str) -> bool {
        self.has(name) || self.unread.contains(name)
    }

    /// Like `has`, for a name that will be written: one some builds lack is remembered.
    pub fn uses(&self, name: &str) -> bool {
        let known = self.all.get(name);
        known.inspect(|k| self.found(name, k.built)).is_some()
    }

    /// Remembers a name that is written and was found somewhere else in the folder.
    pub fn found(&self, name: &str, built: Built) {
        if built == Built::Maybe {
            self.unsure.borrow_mut().insert(name.into());
        }
    }

    pub fn warnings(&self) -> Vec<AuthoringDiagnostic> {
        let warn = |name: &String| {
            let message = format!("{name} is defined inside #if, so a build may not have it.");
            let fix = "Check that the settings this folder builds with define it.";
            problem("NAME_DEPENDS_ON_BUILD", None, message, fix)
                .with("symbol", name)
                .severity(DiagnosticSeverity::Warning)
        };
        self.unsure.borrow().iter().map(warn).collect()
    }

    pub fn starting_with<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a str> {
        let from = self.all.range(prefix.to_string()..);
        from.map(|(name, _)| name.as_str())
            .take_while(move |name| name.starts_with(prefix))
    }

    /// Refuses a name this folder doesn't define, and says which one is closest.
    pub fn check(&self, field: &str, name: &str, prefixes: &[&str]) -> WorkspaceResult<()> {
        if prefixes.iter().any(|p| name.starts_with(p)) && self.uses(name) {
            return Ok(());
        }
        let known = prefixes.iter().flat_map(|p| self.starting_with(p));
        Err(vec![unknown_symbol(field, name, prefixes, known)])
    }
}

/// Each member of the `enum` at token `at`, with its token's number.
fn enum_members<'a>(source: &CSource<'a>, at: usize) -> Vec<(usize, &'a str, Member)> {
    let mut members: Vec<(usize, &str, Member)> = Vec::new();
    let mut rest = source.tokens.iter().enumerate().skip(at + 1).peekable();
    let opens = |t: &Token| t.kind == TokenKind::Mark(b'{');
    let stops = |t: &Token| opens(t) || t.kind == TokenKind::Mark(b';');
    let open = rest.find(|(_, t)| stops(t) || source.str(t) == "enum");
    let Some((_, open)) = open.filter(|(_, t)| opens(t)) else {
        return members;
    };
    // `lost` once something other than a member has gone by, such as a macro that may add some.
    let (mut depth, mut lost) = (0_usize, false);
    while let Some((n, token)) = rest.next() {
        match token.kind {
            TokenKind::Mark(b'}' | b'{' | b';') => break,
            TokenKind::Mark(b',') | TokenKind::Directive => continue,
            _ if token.built == Built::Never => continue,
            TokenKind::Name => {}
            mark => {
                match mark {
                    TokenKind::Mark(b'(') => depth += 1,
                    TokenKind::Mark(b')') => depth = depth.saturating_sub(1),
                    // A condition came between the last member and its value.
                    TokenKind::Mark(b'=') => {
                        read_value(source, &mut rest);
                        if let Some((.., last)) = members.last_mut() {
                            last.number = MemberNumber::Unknown;
                        }
                    }
                    _ => {}
                }
                lost = true;
                continue;
            }
        }
        let set = rest.next_if(|(_, t)| t.kind == TokenKind::Mark(b'='));
        let set = set.map(|_| read_value(source, &mut rest));
        let ends =
            |t: &Token| matches!(t.kind, TokenKind::Mark(b',' | b'}') | TokenKind::Directive);
        lost |= depth > 0 || rest.peek().is_some_and(|(_, t)| !ends(t));
        let number = match set {
            Some(value) if depth == 0 => {
                lost = false;
                MemberNumber::Set(value)
            }
            _ if lost => MemberNumber::Unknown,
            _ => MemberNumber::Next,
        };
        // Only a condition inside the list can shift what follows.
        let optional = token.built == Built::Maybe && token.conditions > open.conditions;
        members.push((n, source.str(token), Member { number, optional }));
    }
    members
}

/// The value after a member's `=`, up to the end of that member.
fn read_value<'t>(
    source: &CSource<'_>,
    rest: &mut std::iter::Peekable<impl Iterator<Item = (usize, &'t Token)>>,
) -> String {
    let (mut value, mut depth) = (String::new(), 0_usize);
    while let Some((_, t)) = rest.next_if(|(_, t)| match t.kind {
        TokenKind::Mark(b'{' | b';') => false,
        TokenKind::Mark(b',' | b'}' | b')') => depth > 0,
        _ => true,
    }) {
        match t.kind {
            TokenKind::Mark(b'(') => depth += 1,
            TokenKind::Mark(b')') => depth -= 1,
            _ => {}
        }
        value.push_str(source.str(t));
        value.push(' ');
    }
    value
}

pub(super) fn unknown_symbol<'a>(
    field: &str,
    name: &str,
    prefixes: &[&str],
    known: impl Iterator<Item = &'a str>,
) -> AuthoringDiagnostic {
    let nearest = nearest(name, known);
    let fix = match nearest {
        Some(near) => format!("Did you mean {near}?"),
        None => format!(
            "This folder has no names starting with {}. Build it once if they are generated.",
            prefixes.join(" or ")
        ),
    };
    let found = problem(
        "UNKNOWN_DECOMP_SYMBOL",
        Some(field),
        format!("This folder doesn't define {name:?}."),
        fix,
    );
    let found = found
        .with("symbol", name)
        .with("expected_prefix", prefixes.join(" or "));
    match nearest {
        Some(near) => found.with("nearest", near),
        None => found,
    }
}

/// `#define NAME value`, but not `#define NAME(x)` or an include guard.
pub(super) fn definition<'a>(source: &CSource<'a>, token: &Token) -> Option<(&'a str, String)> {
    let (_, rest) = source
        .directive(token)
        .filter(|(word, _)| *word == "define")?;
    let rest = rest.trim_start();
    let end = rest.bytes().position(|b| !is_word(b))?;
    let (name, value) = rest.split_at_checked(end)?;
    if value.starts_with('(') {
        return None;
    }
    // A second scan drops the comments.
    let value = value.replace("\\\r\n", " ").replace("\\\n", " ");
    let value = CSource::scan("", &value).ok()?;
    let words: Vec<_> = value.tokens.iter().map(|t| value.str(t)).collect();
    (!words.is_empty() && !name.is_empty()).then(|| (name, words.join(" ")))
}

fn nearest<'a>(name: &str, known: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    // Long input can't be a near miss, and comparing it would be slow.
    let name = name.get(..64).unwrap_or(name);
    known.min_by_key(|k| (distance(name.as_bytes(), k.as_bytes()), *k))
}

fn distance(a: &[u8], b: &[u8]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = i;
        let mut left = i + 1;
        for (y, cell) in b.iter().zip(row.iter_mut().skip(1)) {
            let new = (diagonal + usize::from(x != y))
                .min(left + 1)
                .min(*cell + 1);
            diagonal = std::mem::replace(cell, new);
            left = new;
        }
        if let Some(first) = row.first_mut() {
            *first = i + 1;
        }
    }
    row.last().copied().unwrap_or(a.len())
}

#[cfg(test)]
#[path = "symbols_tests.rs"]
mod tests;
