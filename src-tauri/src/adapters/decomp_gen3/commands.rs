//! The commands in a script file, however many share a line.

use std::collections::{BTreeMap, BTreeSet};

use super::c_scan::is_word;
use super::labels::{after_define, first_word, is_block_word};
use super::macro_text::split_args;

pub(super) struct Command<'a> {
    pub name: &'a str,
    pub args: Vec<&'a str>,
    /// The arguments as they are written, unless they are over several lines.
    pub rest: Option<&'a str>,
    in_brackets: bool,
    /// Whether `rest` is everything between the brackets.
    inside: bool,
}

impl<'a> Command<'a> {
    pub fn new(name: &'a str, args: Vec<&'a str>) -> Self {
        Self {
            name,
            args,
            rest: None,
            in_brackets: false,
            inside: false,
        }
    }

    /// The command as one line, for a macro to be found in any part of it.
    pub fn line(&self) -> String {
        let args = self.rest.map_or_else(|| self.args.join(", "), String::from);
        if self.inside {
            format!("{}({args})", self.name)
        } else {
            format!("{} {args}", self.name)
        }
    }
}

/// Each statement without the labels before it. Comments and quoted text are blank in `masked`.
pub(super) fn statements(masked: &str) -> impl Iterator<Item = &str> {
    masked.split(['\n', ';', '{', '}', '`']).map(|statement| {
        let mut rest = statement.trim();
        let of_label = |b: u8| is_word(b) || matches!(b, b'.' | b'$');
        let after_label = |text: &'_ str| -> Option<usize> {
            let end = text.bytes().position(|b| !of_label(b))?;
            let after = text.get(end..)?.trim_start();
            after
                .starts_with(':')
                .then_some(text.len() - after.len() + 1)
        };
        while let Some(after) = after_label(rest).and_then(|at| rest.get(at..)) {
            rest = after.trim_start_matches(':').trim_start();
        }
        rest
    })
}

/// A script file's commands, and the names it gives to numbers and to other names.
pub(super) struct Commands<'a> {
    pub all: Vec<Command<'a>>,
    /// Everything each name the file gives a value stands for along the way.
    pub values: BTreeMap<&'a str, BTreeSet<&'a str>>,
}

impl<'a> Commands<'a> {
    /// `masked` is from `mask_uses`.
    pub fn read(path: &str, masked: &'a str) -> Self {
        let pory = path.ends_with(".pory");
        let mut all: Vec<_> = statements(masked).filter_map(command).collect();
        if pory {
            // Brackets there are read below, over as many lines as they take.
            all.retain(|command| !command.in_brackets);
            all.extend(calls(masked));
            // These head a block; `movement Name { }` moves nobody.
            all.retain(|command| !is_block_word(command.name));
            // A `switch` comes before its cases.
            all.sort_by_key(|command| command.name.as_ptr() as usize);
        }
        let mut values = BTreeMap::<_, BTreeSet<_>>::new();
        for (name, value) in statements(masked).filter_map(named_value) {
            values.entry(name).or_default().insert(value);
        }
        Self { all, values }
    }
}

/// A statement as `name a, b` or `name(a, b)`.
pub(super) fn command(statement: &str) -> Option<Command<'_>> {
    let (name, rest) = first_word(statement);
    let in_brackets = rest.trim_start().starts_with('(');
    let whole = rest.trim();
    let last = closes(whole).filter(|at| in_brackets && at + 1 == whole.len());
    let args = last.and_then(|last| whole.get(1..last));
    let rest = args.unwrap_or(rest);
    (!name.is_empty()).then(|| Command {
        name,
        args: split_args(rest),
        rest: Some(rest),
        in_brackets,
        inside: last.is_some(),
    })
}

/// Where the bracket a text starts with is closed.
pub(super) fn closes(text: &str) -> Option<usize> {
    let mut depth = 0_usize;
    text.bytes().position(|byte| {
        depth += usize::from(byte == b'(');
        depth = depth.saturating_sub(usize::from(byte == b')'));
        depth == 0
    })
}

/// How many brackets inside each other are read as part of one argument.
const MOST_BRACKETS: usize = 8;

/// Poryscript's `name(a, b)`, which can follow anything and span lines.
fn calls(masked: &str) -> Vec<Command<'_>> {
    let (mut all, mut open): (_, Vec<(Command<'_>, usize)>) = (Vec::new(), Vec::new());
    let mut quoted = false;
    for (at, letter) in masked.char_indices() {
        quoted ^= letter == '"';
        match letter {
            _ if quoted => {}
            '(' => {
                let before = masked.get(..at).unwrap_or_default().trim_end();
                let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
                let start = before.trim_end_matches(word).len();
                let name = before.get(start..).unwrap_or_default();
                let mut command = Command::new(name, Vec::new());
                (command.in_brackets, command.inside) = (true, true);
                open.push((command, at + 1));
            }
            ',' | ')' => {
                if let Some((command, from)) = open.last_mut() {
                    let arg = masked.get(*from..at).unwrap_or_default().trim();
                    // What is further in is a call of its own.
                    let deep = arg.match_indices('(').nth(MOST_BRACKETS).map(|(at, _)| at);
                    let arg = arg.get(..deep.unwrap_or(arg.len())).unwrap_or_default();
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

/// Whether a word gives the name after it a value.
pub(super) fn is_set(word: &str) -> bool {
    let all = [".set", ".equ", ".equiv", ".eqv"];
    all.iter().any(|set| word.eq_ignore_ascii_case(set))
}

/// `.set NAME, 2`, `NAME = 2`, `#define NAME 2`, or Poryscript's `const NAME = 2`.
pub(super) fn named_value(line: &str) -> Option<(&str, &str)> {
    if let Some((name, text)) = defined(line) {
        return (!name.is_empty() && !text.is_empty()).then_some((name, text));
    }
    let (word, rest) = first_word(line);
    let (name, value) = match word {
        set if is_set(set) => rest.split_once(',')?,
        "const" => rest.split_once('=')?,
        name => (
            name,
            rest.trim_start().strip_prefix('=')?.trim_start_matches('='),
        ),
    };
    Some((name.trim(), value.trim()))
}
