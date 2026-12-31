//! The commands in a script file, however many share a line.

use std::collections::BTreeMap;

use super::labels::{after_define, first_word, is_block_word};
use super::numbers::parse_number;
use super::symbols::Symbols;

/// How many names in a row are followed, since two could name each other.
const MOST_NAMES: usize = 16;

pub(super) struct Command<'a> {
    pub name: &'a str,
    pub args: Vec<&'a str>,
}

/// Each statement without the labels before it. Comments and quoted text are blank in `masked`.
pub(super) fn statements(masked: &str) -> impl Iterator<Item = &str> {
    masked.split(['\n', ';', '{', '}', '`']).map(|statement| {
        let mut rest = statement.trim();
        while let Some(after) = first_word(rest).1.trim_start().strip_prefix(':') {
            rest = after.trim_start_matches(':').trim_start();
        }
        rest
    })
}

/// A script file's commands, and the names it gives to numbers and to other names.
pub(super) struct Commands<'a> {
    pub all: Vec<Command<'a>>,
    /// What each name the file gives a value is, or `None` for one that changes along the way.
    values: BTreeMap<&'a str, Option<&'a str>>,
}

impl<'a> Commands<'a> {
    /// `masked` is from `mask_uses`.
    pub fn read(path: &str, masked: &'a str) -> Self {
        let mut all: Vec<_> = statements(masked)
            .map(|statement| defined(statement).map_or(statement, |(_, text)| text))
            .map(first_word)
            .filter(|(name, rest)| !name.is_empty() && !rest.trim_start().starts_with('('))
            .map(|(name, rest)| Command {
                name,
                args: if rest.contains(',') {
                    rest.split(',').map(str::trim).collect()
                } else {
                    rest.split_whitespace().collect()
                },
            })
            .collect();
        if path.ends_with(".pory") {
            all.extend(calls(masked));
            // These head a block; `movement Name { }` moves nobody.
            all.retain(|command| !is_block_word(command.name));
        }
        let mut values = BTreeMap::new();
        for (name, value) in statements(masked).filter_map(named_value) {
            let known = values.entry(name).or_insert(Some(value));
            let number = known.and_then(parse_number);
            if *known != Some(value) && (number.is_none() || number != parse_number(value)) {
                *known = None;
            }
        }
        Self { all, values }
    }

    /// What a word is once every name this file gives a value is followed, if that never changes.
    pub fn meaning<'w>(&self, word: &'w str) -> Option<&'w str>
    where
        'a: 'w,
    {
        let mut word = word;
        for _ in 0..MOST_NAMES {
            match self.values.get(word) {
                Some(value) => word = (*value)?,
                None => return Some(word),
            }
        }
        None
    }

    /// What a word in this file stands for, or `None` when nothing here says.
    pub fn number(&self, symbols: &Symbols, word: &str) -> Option<i64> {
        let word = self.meaning(word)?;
        parse_number(word).or_else(|| symbols.number(word))
    }
}

/// Poryscript's `name(a, b)`, which can follow anything and span lines.
fn calls(masked: &str) -> Vec<Command<'_>> {
    let (mut all, mut open): (_, Vec<(Command<'_>, usize)>) = (Vec::new(), Vec::new());
    for (at, letter) in masked.char_indices() {
        match letter {
            '(' => {
                let before = masked.get(..at).unwrap_or_default().trim_end();
                let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
                let start = before.trim_end_matches(word).len();
                let name = before.get(start..).unwrap_or_default();
                let args = Vec::new();
                open.push((Command { name, args }, at + 1));
            }
            ',' | ')' => {
                if let Some((command, from)) = open.last_mut() {
                    let arg = masked.get(*from..at).unwrap_or_default().trim();
                    command.args.push(arg);
                    *from = at + 1;
                }
                if letter == ')' {
                    all.extend(open.pop().map(|(command, _)| command));
                }
            }
            // No call holds these, so its bracket was never closed.
            '{' | '}' | '`' | ';' => open.clear(),
            _ => {}
        }
    }
    all
}

/// The name and text of `#define NAME text`, or of `#define NAME(a) text`.
fn defined(statement: &str) -> Option<(&str, &str)> {
    let (name, rest) = first_word(after_define(statement)?);
    let text = rest.strip_prefix('(').and_then(|r| r.split_once(')'));
    Some((name, text.map_or(rest, |(_, text)| text).trim()))
}

/// `.set NAME, 2`, `NAME = 2`, `#define NAME 2`, or Poryscript's `const NAME = 2`.
fn named_value(line: &str) -> Option<(&str, &str)> {
    if let Some((name, text)) = defined(line) {
        return (!name.is_empty() && !text.is_empty()).then_some((name, text));
    }
    let (word, rest) = first_word(line);
    let (name, value) = match word {
        ".set" | ".equ" => rest.split_once(',')?,
        "const" => rest.split_once('=')?,
        name => (name, rest.trim_start().strip_prefix('=')?),
    };
    Some((name.trim(), value.trim()))
}
