//! Adds a numbered name just before the one that counts them, such as `MOVES_COUNT`.

use std::collections::BTreeSet;
use std::sync::Arc;

use super::c_scan::{CSource, Token, TokenKind};
use super::edit::{indent_at, line_start, newline, Edits};
use super::numbers::Numbers;
use super::problem::{line_of, unreadable};
use super::source::{scan, Source};
use super::symbols::{definition, Symbols};
use crate::sdk::{WorkspaceFiles, WorkspaceResult};

/// The folder as it would be with one file changed.
struct Changed<'f> {
    files: &'f dyn WorkspaceFiles,
    path: &'f str,
    text: &'f str,
}

impl WorkspaceFiles for Changed<'_> {
    fn read(&self, path: &str) -> WorkspaceResult<Option<Arc<[u8]>>> {
        if path == self.path {
            return Ok(Some(Arc::from(self.text.as_bytes())));
        }
        self.files.read(path)
    }

    fn list(&self, dir: &str) -> WorkspaceResult<Vec<String>> {
        self.files.list(dir)
    }

    fn exists(&self, path: &str) -> bool {
        self.files.exists(path)
    }
}

pub(super) struct Added {
    pub name: String,
    pub text: String,
    /// The highest it can be, if that depends on the build.
    pub number: i64,
    /// Every name's number once the change is made.
    pub symbols: Symbols,
}

pub(super) fn add(
    source: &Source<'_>,
    path: &str,
    count: &str,
    name: &str,
) -> WorkspaceResult<Added> {
    let text = source.read(path)?;
    let c = scan(path, &text)?;
    let refuse = |at: usize, why: String| vec![unreadable(path, line_of(&text, at), why)];
    let edits = plan(&c, count, name).map_err(|(at, why)| refuse(at, why))?;
    let after = edits
        .apply(&text)
        .ok_or_else(|| refuse(0, format!("{name} can't be placed")))?;
    let changed = Changed {
        files: source.files,
        path,
        text: &after,
    };
    // Reading it back proves the new name took the next number and the count grew by one.
    let symbols = Symbols::load(&changed)?;
    let before = source.symbols()?.numbers(count);
    let counted = before.is_some() && symbols.numbers(name) == before;
    let grew = symbols.numbers(count) == before.as_ref().and_then(Numbers::next);
    let highest = before.and_then(|n| n.highest());
    match highest.filter(|_| counted && grew) {
        Some(number) => Ok(Added {
            name: name.into(),
            text: after,
            number,
            symbols,
        }),
        None => Err(refuse(
            0,
            format!("{count} doesn't count up in a way Cartridge can follow"),
        )),
    }
}

/// Follows `COUNT = OTHER` until it reaches the line that holds a number.
fn plan(c: &CSource<'_>, count: &str, name: &str) -> Result<Edits, (usize, String)> {
    let mut count = count;
    let members = members(c);
    for _ in 0..8 {
        let mut found = c
            .tokens
            .iter()
            .enumerate()
            .filter(|(n, token)| match token.kind {
                TokenKind::Directive => definition(c, token).is_some_and(|(n, _)| n == count),
                TokenKind::Name => c.str(token) == count && members.contains(n),
                _ => false,
            });
        let (Some((n, token)), None) = (found.next(), found.next()) else {
            return Err((0, format!("{count} isn't defined here exactly once")));
        };
        if token.conditions > 0 {
            return Err((token.span.start, format!("{count} depends on #if")));
        }
        let step = if token.kind == TokenKind::Directive {
            in_define(c, token, count, name)
        } else {
            in_enum(c, n, name)
        };
        match step.ok_or_else(|| (token.span.start, format!("{count} isn't a plain count")))? {
            Step::Done(edits) => return Ok(edits),
            Step::Follow(other) => count = other,
        }
    }
    Err((0, format!("{count} can't be followed to a number")))
}

enum Step<'a> {
    Done(Edits),
    Follow(&'a str),
}

fn in_define<'a>(c: &CSource<'a>, token: &Token, count: &str, name: &str) -> Option<Step<'a>> {
    let line = c.str(token);
    let after_name = line.find(count)?.checked_add(count.len())?;
    let value = CSource::scan("", line.get(after_name..)?).ok()?;
    let at = token.span.start.checked_add(after_name)?;
    let words: Vec<_> = value
        .tokens
        .iter()
        .filter(|t| !matches!(t.kind, TokenKind::Mark(b'(' | b')')))
        .collect();
    let mut edits = Edits::default();
    let new_value = match words.as_slice() {
        [only] if only.kind == TokenKind::Name => return Some(Step::Follow(value.str(only))),
        [only] if only.kind == TokenKind::Number => {
            let old = value.str(only);
            let next = super::numbers::parse_number(old)?.checked_add(1)?;
            let next = if old.starts_with("0x") {
                format!("0x{next:X}")
            } else {
                next.to_string()
            };
            edits.replace(at + only.span.start..at + only.span.end, next);
            old.to_string()
        }
        [last, plus, one]
            if value.str(plus) == "+" && value.str(one) == "1" && last.kind == TokenKind::Name =>
        {
            edits.replace(at + last.span.start..at + last.span.end, name);
            format!("({} + 1)", value.str(last))
        }
        _ => return None,
    };
    let gap = value.tokens.first()?.span.start;
    let padding = (after_name + gap)
        .saturating_sub("#define ".len() + name.len())
        .max(1);
    let padding = if gap == 1 { 1 } else { padding };
    let define = format!(
        "#define {name}{}{new_value}{}",
        " ".repeat(padding),
        newline(c.text)
    );
    edits.insert(line_start(c.text, token.span.start), define);
    Some(Step::Done(edits))
}

fn in_enum<'a>(c: &CSource<'a>, at: usize, name: &str) -> Option<Step<'a>> {
    let token = c.tokens.get(at)?;
    let after = c.tokens.get(at.checked_add(1)?)?;
    if after.kind == TokenKind::Mark(b'=') {
        let (value, end) = (c.tokens.get(at + 2)?, c.tokens.get(at + 3)?);
        let ends = matches!(end.kind, TokenKind::Mark(b',' | b'}'));
        return (value.kind == TokenKind::Name && ends).then(|| Step::Follow(c.str(value)));
    }
    let start = line_start(c.text, token.span.start);
    let indent = indent_at(c.text, token.span.start);
    let mut edits = Edits::default();
    if start + indent.len() == token.span.start {
        edits.insert(start, format!("{indent}{name},{}", newline(c.text)));
    } else {
        edits.insert(token.span.start, format!("{name}, "));
    }
    Some(Step::Done(edits))
}

/// Where each name starts an entry of an `enum { }`, rather than being used in a value.
fn members(c: &CSource<'_>) -> BTreeSet<usize> {
    let (mut all, mut is_enum, mut inside, mut starts) = (BTreeSet::new(), false, false, false);
    for (n, token) in c.tokens.iter().enumerate() {
        match token.kind {
            TokenKind::Mark(b'{') => (inside, is_enum) = (is_enum, false),
            TokenKind::Mark(b'}' | b';') => (inside, is_enum) = (false, false),
            TokenKind::Directive => is_enum = false,
            TokenKind::Name => {
                all.extend((inside && starts).then_some(n));
                is_enum |= c.str(token) == "enum";
            }
            _ => {}
        }
        if token.kind != TokenKind::Directive {
            starts = matches!(token.kind, TokenKind::Mark(b'{' | b','));
        }
    }
    all
}

#[cfg(test)]
#[path = "constants_tests.rs"]
mod tests;
