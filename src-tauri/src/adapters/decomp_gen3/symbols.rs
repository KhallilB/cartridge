//! The names this folder defines in `include/constants`, and the closest one to a wrong name.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use super::c_scan::{is_word, Built, CSource, Token, TokenKind};
use super::problem::{problem, Details};
use crate::sdk::{AuthoringDiagnostic, DiagnosticSeverity, WorkspaceFiles, WorkspaceResult};

pub(super) const CONSTANTS_DIR: &str = "include/constants";

#[derive(Debug, Default)]
pub(super) struct Symbols {
    pub(super) all: BTreeMap<String, Defined>,
    /// Names that were used and that some builds don't have.
    unsure: RefCell<BTreeSet<String>>,
    /// Numbers already worked out, since a file can ask for one many times.
    pub(super) numbers: RefCell<BTreeMap<String, Option<i64>>>,
}

#[derive(Debug)]
pub(super) struct Defined {
    /// `None` when it has more than one value.
    pub value: Option<String>,
    built: Built,
    /// It counts up past a name some builds lack, so its number differs between them.
    pub depends: bool,
}

impl Defined {
    fn new(value: String, built: Built, depends: bool) -> Self {
        Self {
            value: Some(value),
            built,
            depends,
        }
    }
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
            if let Ok(source) = CSource::scan(&text) {
                symbols.add(&source);
            }
        }
        Ok(symbols)
    }

    pub(super) fn add(&mut self, source: &CSource<'_>) {
        let mut found = Vec::new();
        for (n, token) in source.tokens.iter().enumerate() {
            if token.kind == TokenKind::Directive {
                if let Some((name, value)) = definition(source, token) {
                    found.push((n, name, Defined::new(value, token.built, false)));
                }
            } else if token.kind == TokenKind::Name && source.str(token) == "enum" {
                found.extend(enum_members(source, n));
            }
        }
        found.retain(|(.., defined)| defined.built != Built::Never);
        found.sort_by_key(|(n, ..)| *n);
        let places: Vec<_> = found.iter().map(|(n, name, _)| (*n, *name)).collect();
        let sure = source.in_every_build(&places);
        for (_, name, mut defined) in found {
            if sure.contains(name) {
                defined.built = Built::Always;
            }
            self.insert(name, defined);
        }
    }

    fn insert(&mut self, name: &str, new: Defined) {
        let Some(known) = self.all.get_mut(name) else {
            self.all.insert(name.into(), new);
            return;
        };
        // Two different values mean the build picks one, so the number is unknown.
        if known.value != new.value {
            known.value = None;
        }
        known.depends |= new.depends;
        known.built = known.built.min(new.built);
    }

    pub fn has(&self, name: &str) -> bool {
        self.all.contains_key(name)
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
fn enum_members<'a>(source: &CSource<'a>, at: usize) -> Vec<(usize, &'a str, Defined)> {
    let mut members = Vec::new();
    let mut rest = source.tokens.iter().enumerate().skip(at + 1).peekable();
    let opens = |t: &Token| t.kind == TokenKind::Mark(b'{');
    let stops = |t: &Token| opens(t) || t.kind == TokenKind::Mark(b';');
    let open = rest.find(|(_, t)| stops(t) || source.str(t) == "enum");
    let Some((_, open)) = open.filter(|(_, t)| opens(t)) else {
        return members;
    };
    let (mut previous, mut depends) = (None, false);
    while let Some((n, token)) = rest.next() {
        match token.kind {
            TokenKind::Mark(b'}' | b'{' | b';') => break,
            TokenKind::Name => {}
            _ => continue,
        }
        let name = source.str(token);
        let is_set = rest.next_if(|(_, t)| t.kind == TokenKind::Mark(b'='));
        let value = if is_set.is_some() {
            let (mut value, mut depth) = (String::new(), 0_i32);
            while let Some((_, t)) = rest.next_if(|(_, t)| {
                let ends = matches!(t.kind, TokenKind::Mark(b',' | b'}'));
                !stops(t) && (depth > 0 || !ends)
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
        } else {
            previous.map_or("0".into(), |p| format!("({p} + 1)"))
        };
        if token.built == Built::Never {
            continue;
        }
        depends &= is_set.is_none();
        members.push((n, name, Defined::new(value, token.built, depends)));
        // Only a condition inside the list can shift what follows.
        depends |= token.built == Built::Maybe && token.conditions > open.conditions;
        previous = Some(name);
    }
    members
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
    let value = CSource::scan(&value).ok()?;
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
