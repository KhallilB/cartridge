//! Game text for C and script strings, limited to what the folder's `charmap.txt` can hold.

use std::collections::BTreeSet;

use super::layout::CHARMAP;
use super::problem::{problem, Details};
use super::source::Source;
use crate::sdk::{AuthoringDiagnostic, WorkspaceResult};

#[derive(Debug, Default)]
pub(super) struct Charmap {
    letters: BTreeSet<char>,
    /// The `x` of each `\x`.
    escapes: BTreeSet<char>,
    /// Names such as the one in `{PLAYER}`.
    codes: BTreeSet<String>,
}

impl Charmap {
    pub fn load(source: &Source<'_>) -> WorkspaceResult<Self> {
        let mut map = Self::default();
        for line in source.read(CHARMAP)?.lines() {
            let line = line.trim_start();
            let Some(quoted) = line.strip_prefix('\'') else {
                let name = line.split(['=', ' ', '\t', '@']).next().unwrap_or_default();
                map.codes
                    .extend((!name.is_empty()).then(|| name.to_string()));
                continue;
            };
            let mut chars = quoted.chars();
            match (chars.next(), chars.next(), chars.next()) {
                (Some('\\'), Some('\''), Some('\'')) => map.letters.insert('\''),
                (Some('\\'), Some(escape), Some('\'')) => map.escapes.insert(escape),
                (Some(letter), Some('\''), _) => map.letters.insert(letter),
                _ => false,
            };
        }
        Ok(map)
    }

    /// Text safe between two double quotes: no quote, line end or unknown `\` can be left in it.
    /// A line break becomes `\n`; `\p`, `\l` and `{NAME}` pass when the folder defines them.
    pub fn encode(&self, field: &str, text: &str) -> WorkspaceResult<String> {
        let (mut out, mut problems) = (String::with_capacity(text.len()), Vec::new());
        let mut opening = true;
        let mut chars = text.char_indices();
        while let Some((at, letter)) = chars.next() {
            let mut refuse = |what: &str| problems.push(cannot_write(field, what, at));
            match letter {
                '\n' if self.escapes.contains(&'n') => out.push_str("\\n"),
                '\\' => match chars.next() {
                    Some((_, escape)) if self.escapes.contains(&escape) => {
                        out.extend(['\\', escape]);
                    }
                    _ => refuse("\\"),
                },
                '{' => {
                    let rest = text.get(at + 1..).unwrap_or_default();
                    let code = rest.split_once('}').map(|(code, _)| code);
                    match code.filter(|c| self.is_code(c)) {
                        Some(code) => {
                            out.push_str(&format!("{{{code}}}"));
                            chars.nth(code.chars().count());
                        }
                        None => refuse("{"),
                    }
                }
                '"' => {
                    let curly = if opening { '“' } else { '”' };
                    opening = !opening;
                    if self.letters.contains(&curly) {
                        out.push(curly);
                    } else {
                        refuse("\"");
                    }
                }
                '$' | '}' => refuse(&letter.to_string()),
                _ if !letter.is_control() && self.letters.contains(&letter) => out.push(letter),
                _ => refuse(&letter.to_string()),
            }
        }
        problems.is_empty().then_some(out).ok_or(problems)
    }

    /// A short name: one line, plain letters only.
    pub fn encode_name(&self, field: &str, name: &str, longest: usize) -> WorkspaceResult<String> {
        let length = name.chars().count();
        if length == 0 || length > longest {
            let message = format!("A name here has 1 to {longest} letters, and this has {length}.");
            let found = problem("NAME_LENGTH", Some(field), message, "Use a shorter name.");
            return Err(vec![found.with("max", longest).with("actual", length)]);
        }
        if let Some(at) = name.find(['\n', '\\', '{']) {
            let what = name.get(at..at + 1).unwrap_or_default();
            return Err(vec![cannot_write(field, what, at)]);
        }
        self.encode(field, name)
    }

    fn is_code(&self, code: &str) -> bool {
        let plain = |b: u8| super::c_scan::is_word(b) || b == b' ';
        let mut words = code.split(' ');
        let known = words.next().is_some_and(|name| self.codes.contains(name));
        known && code.bytes().all(plain) && words.all(|w| !w.is_empty())
    }
}

fn cannot_write(field: &str, what: &str, at: usize) -> AuthoringDiagnostic {
    problem(
        "UNENCODABLE_TEXT_CHAR",
        Some(field),
        format!("The game's text can't hold {what:?}."),
        format!("Remove or replace {what:?}; {CHARMAP} lists what can be written."),
    )
    .with("char", what)
    .with("index", at)
}

/// The text in one or more C string literals, with `\n` as a line break.
pub(super) fn decode(literals: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    let mut chars = literals.chars();
    while let Some(letter) = chars.next() {
        match letter {
            '"' => inside = !inside,
            '\\' if inside => match chars.next() {
                Some('n') => out.push('\n'),
                Some(other) => out.extend(['\\', other]),
                None => {}
            },
            _ if inside => out.push(letter),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
