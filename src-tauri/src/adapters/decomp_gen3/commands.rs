//! The commands in a script file, however many share a line.

use std::collections::BTreeMap;

use super::labels::{first_word, is_block_word};
use super::numbers::parse_number;
use super::symbols::Symbols;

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

/// A script file's commands, and the numbers it gives names to.
pub(super) struct Commands<'a> {
    pub all: Vec<Command<'a>>,
    /// `None` for one that changes along the way or isn't a plain number.
    numbers: BTreeMap<&'a str, Option<i64>>,
}

impl<'a> Commands<'a> {
    pub fn read(path: &str, masked: &'a str) -> Self {
        let mut all: Vec<_> = statements(masked)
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
        let mut numbers = BTreeMap::new();
        for (name, number) in statements(masked).filter_map(named_number) {
            let known = numbers.entry(name).or_insert(number);
            if *known != number {
                *known = None;
            }
        }
        Self { all, numbers }
    }

    /// What a word in this file stands for, or `None` when nothing here says.
    pub fn number(&self, symbols: &Symbols, word: &str) -> Option<i64> {
        if let Some(number) = parse_number(word) {
            return Some(number);
        }
        match self.numbers.get(word) {
            Some(number) => *number,
            None => symbols.number(word),
        }
    }

    pub fn sets(&self, word: &str) -> bool {
        self.numbers.contains_key(word)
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

/// `.set NAME, 2`, `NAME = 2`, or Poryscript's `const NAME = 2`.
fn named_number(line: &str) -> Option<(&str, Option<i64>)> {
    let (word, rest) = first_word(line);
    let (name, value) = match word {
        ".set" | ".equ" => rest.split_once(',')?,
        "const" => rest.split_once('=')?,
        name => (name, rest.trim_start().strip_prefix('=')?),
    };
    Some((name.trim(), parse_number(value.trim())))
}
