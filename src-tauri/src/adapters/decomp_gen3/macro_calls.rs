//! What a command does once the assembler macros it goes through are written out.

use std::collections::{BTreeMap, BTreeSet};

use super::c_scan::is_word;
use super::c_uses::Texts;
use super::commands::{closes, command, named_value, statements, Command, Commands};
use super::event_words::is_data;
use super::labels::{after_define, conditions, first_word, join_lines, mask, words};
use super::numbers::parse_number;
use super::run_ons::puts_something;
use super::symbols::Symbols;
use crate::adapters::gen3_script::GEN3_OPCODE_SPECS;

/// How many commands one line may stand for before it counts as unclear.
const MOST_CALLS: usize = 400;
/// How many macros inside each other are followed to an ending.
const MOST_DEEP: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Macro {
    pub name: String,
    pub args: Vec<Arg>,
    pub takes_any: bool,
    pub body: String,
    /// The file it is in.
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Arg {
    pub name: String,
    pub optional: bool,
    default: String,
}

impl Macro {
    /// Whether it puts numbers it is given in the game as they are.
    pub fn writes_what_it_is_given(&self) -> bool {
        let mut lines = statements(&self.body).map(first_word);
        lines.any(|(word, rest)| is_data(word) && rest.contains('\\'))
    }
}

/// A command with its arguments in the macro's order. One left out at the end isn't there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Call<'m> {
    pub name: String,
    pub args: Vec<String>,
    /// How the project defines it, when that is known.
    pub made: Option<&'m Macro>,
}

/// What every macro and every other name in the project stands for.
#[derive(Debug, Default)]
pub(super) struct Macros {
    /// Assembler macros by their name in lower case, and C ones. A name can have several.
    all: BTreeMap<String, Vec<Macro>>,
    values: BTreeMap<String, BTreeSet<String>>,
}

impl Macros {
    pub fn of(texts: &Texts) -> Self {
        let mut macros = Self::default();
        for file in &texts.scripts.files {
            let masked = &file.masked;
            for mut found in definitions(masked) {
                found.file.clone_from(&file.path);
                let name = found.name.to_ascii_lowercase();
                macros.all.entry(name).or_default().push(found);
            }
            macros.add_defines(&file.path, masked);
            for (name, value) in statements(masked).filter_map(named_value) {
                macros.add_value(name, value);
            }
        }
        for (path, text) in &texts.c {
            if !path.ends_with(".json") {
                macros.add_defines(path, &join_lines(text));
            }
        }
        macros
    }

    fn add_defines(&mut self, path: &str, text: &str) {
        for line in text.lines().filter(|l| after_define(l).is_some()) {
            let line = mask(line, &["//"]);
            if let Some(mut found) = c_macro(&line) {
                found.file = path.into();
                if let Some((name, value)) = named_value(&line).filter(|_| !found.takes_any) {
                    self.add_value(name, value);
                }
                self.all.entry(found.name.clone()).or_default().push(found);
            }
        }
    }

    fn add_value(&mut self, name: &str, value: &str) {
        let known = self.values.entry(name.into()).or_default();
        known.insert(value.into());
    }

    fn get(&self, name: &str) -> &[Macro] {
        let found = self.all.get(name);
        let found = found.or_else(|| self.all.get(&name.to_ascii_lowercase()));
        found.map_or(&[], Vec::as_slice)
    }

    /// Whether anything gives this name a value or makes a macro of it.
    pub fn has(&self, name: &str) -> bool {
        self.values.contains_key(name) || !self.get(name).is_empty()
    }

    /// Everything a word can stand for, following each name `known` doesn't stop at.
    pub fn meanings<'w>(
        &'w self,
        own: &'w Commands<'_>,
        word: &'w str,
        known: &dyn Fn(&str) -> bool,
    ) -> BTreeSet<&'w str> {
        let (mut ends, mut seen) = (BTreeSet::new(), BTreeSet::new());
        let mut next = vec![word];
        while let Some(word) = next.pop() {
            let inside = |w: &'w str| w.trim().strip_prefix('(')?.strip_suffix(')');
            let word = inside(word).unwrap_or(word).trim();
            if !seen.insert(word) {
                continue;
            }
            // What the file itself says comes before what others do.
            match (own.values.get(word), self.values.get(word)) {
                (Some(own), _) => next.extend(own.iter().copied()),
                (None, Some(all)) if !known(word) => next.extend(all.iter().map(String::as_str)),
                _ => {
                    ends.insert(word);
                }
            }
        }
        ends
    }

    /// Every number a word can stand for, or `None` when one of them can't be told.
    pub fn numbers(
        &self,
        own: &Commands<'_>,
        symbols: &Symbols,
        word: &str,
    ) -> Option<BTreeSet<i64>> {
        let known = |word: &str| symbols.number(word).is_some();
        let all = self.meanings(own, word, &known);
        let number = |word: &str| parse_number(word).or_else(|| symbols.written(word));
        all.into_iter().map(number).collect()
    }

    /// Each macro that puts names together, with how.
    pub fn joining(&self) -> impl Iterator<Item = (&Macro, Vec<Vec<Piece>>)> {
        let all = self
            .all
            .values()
            .flatten()
            .filter(|m| m.body.contains('\\'));
        let all = all.map(|found| (found, joined_names(&found.body)));
        all.filter(|(_, names)| !names.is_empty())
    }

    /// Every word that `name` can be given, however it is reached.
    pub fn given<'t>(&'t self, texts: &'t Texts, name: &'t str) -> BTreeSet<&'t str> {
        let (mut callers, mut next) = (BTreeSet::from([name]), vec![name]);
        while let Some(called) = next.pop() {
            for found in self.all.values().flatten() {
                let calls = || words(&found.body).any(|word| word == called);
                if !callers.contains(found.name.as_str()) && calls() {
                    callers.insert(&found.name);
                    next.push(&found.name);
                }
            }
        }
        let scripts = texts.scripts.files.iter().map(|file| &file.masked);
        let all = scripts.chain(texts.c.iter().map(|(_, text)| text));
        let mut next: Vec<_> = all
            .flat_map(|text| callers.iter().flat_map(|name| args_of(text, name)))
            .collect();
        let mut given = BTreeSet::new();
        while let Some(word) = next.pop() {
            if given.insert(word) {
                let values = self.values.get(word).into_iter().flatten();
                next.extend(values.flat_map(|value| words(value)));
            }
        }
        given
    }

    /// Whether a script always stops at this command.
    pub fn stops(&self, name: &str) -> bool {
        self.stops_within(name, MOST_DEEP)
    }

    fn stops_within(&self, name: &str, deep: usize) -> bool {
        const ENDINGS: &[&str] = &["gotostd", "gotobeatenscript", "gotopostbattlescript"];
        let mut specs = GEN3_OPCODE_SPECS.iter();
        if ENDINGS.contains(&name) || specs.any(|s| s.terminates_block && s.mnemonic == name) {
            return true;
        }
        let stops = |found: &Macro| {
            let mut last = None;
            for line in found.body.lines() {
                if conditions(line) > 0 {
                    return false;
                }
                let all = statements(line).map(first_word).filter(puts_something);
                for (word, _) in all {
                    if word.starts_with(".if") {
                        return false;
                    }
                    last = Some(word);
                }
            }
            last.is_some_and(|word| self.stops_within(word, deep - 1))
        };
        let found = self.get(name);
        deep > 0 && !found.is_empty() && found.iter().all(stops)
    }

    /// Whether `test` holds for this command, or for one its macros write out.
    /// `test` gives `None` to look further in. What goes on too long counts as holding.
    pub fn any<'m>(
        &'m self,
        command: &Command<'_>,
        test: &mut impl FnMut(&Call<'m>, bool) -> Option<bool>,
    ) -> bool {
        let first = self.calls(command.name, &command.args);
        let mut left: Vec<_> = first.into_iter().map(|call| (call, true)).collect();
        let mut seen = 0;
        while let Some((call, written_here)) = left.pop() {
            seen += 1;
            match test(&call, written_here) {
                _ if seen > MOST_CALLS => return true,
                Some(true) => return true,
                Some(false) => continue,
                None => left.extend(self.written_out(&call).into_iter().map(|c| (c, false))),
            }
        }
        false
    }

    fn calls(&self, name: &str, given: &[&str]) -> Vec<Call<'_>> {
        match self.get(name) {
            [] => vec![call(None, name, given)],
            found => found.iter().map(|m| call(Some(m), name, given)).collect(),
        }
    }

    pub fn written_out(&self, call: &Call<'_>) -> Vec<Call<'_>> {
        let Some(found) = call.made else {
            return Vec::new();
        };
        let value = |name: &str| {
            let n = found.args.iter().position(|arg| arg.name == name)?;
            let given = call.args.get(n).filter(|given| !given.is_empty());
            Some(given.unwrap_or(&found.args.get(n)?.default).as_str())
        };
        let body = fill_in(&found.body, value);
        let lines = statements(&body).filter_map(command);
        lines.flat_map(|c| self.calls(c.name, &c.args)).collect()
    }
}

fn call<'m>(made: Option<&'m Macro>, name: &str, given: &[&str]) -> Call<'m> {
    let places = made.map_or(&[][..], |m| &m.args);
    let (mut args, mut at) = (Vec::<String>::new(), 0);
    for arg in given {
        let named = first_word(arg);
        let value = named.1.trim_start().strip_prefix('=');
        let value = value.filter(|v| !named.0.is_empty() && !v.starts_with('='));
        let place = places.iter().position(|n| n.name == named.0);
        let (place, value) = match value {
            Some(value) if made.is_none() || place.is_some() => (place, value.trim()),
            _ => (None, *arg),
        };
        let place = place.unwrap_or_else(|| {
            at += 1;
            at - 1
        });
        if args.len() <= place {
            args.resize(place + 1, String::new());
        }
        if let Some(slot) = args.get_mut(place) {
            *slot = value.into();
        }
    }
    while args.last().is_some_and(String::is_empty) {
        args.pop();
    }
    let name = name.to_ascii_lowercase();
    Call { name, args, made }
}

/// Splits at commas outside brackets, or at spaces when there are none.
pub(super) fn split_args(rest: &str) -> Vec<&str> {
    if !rest.contains(',') {
        return rest.split_whitespace().collect();
    }
    let mut depth = 0_i32;
    let parts = rest.split(|c| {
        depth += i32::from(c == '(') - i32::from(c == ')');
        c == ',' && depth <= 0
    });
    parts.map(str::trim).collect()
}

/// The words each use of a macro gives it.
fn args_of<'t>(text: &'t str, name: &str) -> Vec<&'t str> {
    let mut found = Vec::new();
    for (at, _) in text.match_indices(name) {
        let before = text.get(..at).and_then(|t| t.bytes().next_back());
        let rest = text.get(at + name.len()..).unwrap_or_default();
        let starts = rest.trim_start();
        let end = match starts.strip_prefix('(') {
            Some(_) => closes(starts),
            None => rest.find('\n'),
        };
        let args = rest.get(..end.map_or(rest.len(), |end| end + rest.len() - starts.len()));
        if !before.is_some_and(is_word) && !rest.bytes().next().is_some_and(is_word) {
            found.extend(words(args.unwrap_or_default()));
        }
    }
    found
}

/// One part of a name a macro puts together.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Piece {
    Text(String),
    /// What the macro is given.
    Given,
}

/// Each name put together from parts in a macro's body.
fn joined_names(body: &str) -> Vec<Vec<Piece>> {
    let of_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '\\' | '(' | ')');
    let words = body.split(|c| !of_name(c)).filter(|w| w.contains('\\'));
    words.filter_map(pieces).collect()
}

/// The pieces of `NAME_\arg\()_MORE`, when there are at least two.
fn pieces(word: &str) -> Option<Vec<Piece>> {
    let mut found = Vec::new();
    let mut add = |text: &str| {
        let text = text.trim_matches(['(', ')']);
        found.extend((!text.is_empty()).then(|| Piece::Text(text.into())));
    };
    let mut parts = word.split('\\');
    let first = parts.next().unwrap_or_default();
    // `f(\arg)` is a call, not a name.
    add(first.rsplit(['(', ')']).next().unwrap_or_default());
    let mut given = 0;
    for part in parts {
        if let Some(rest) = part.strip_prefix("()") {
            found
                .extend((!rest.is_empty()).then(|| {
                    Piece::Text(rest.split(['(', ')']).next().unwrap_or_default().into())
                }));
            continue;
        }
        given += 1;
        found.push(Piece::Given);
    }
    (given > 0 && found.len() > 1).then_some(found)
}

/// `#define NAME text` or `#define NAME(a, b) text`, as if it were an assembler macro.
fn c_macro(line: &str) -> Option<Macro> {
    let (name, rest) = first_word(after_define(line)?);
    let given = rest.strip_prefix('(').and_then(|r| r.split_once(')'));
    let (given, text) = given.map_or((None, rest), |(given, text)| (Some(given), text));
    let args: Vec<_> = given
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .collect();
    let mut body = String::new();
    for part in text.trim().split("##").map(str::trim) {
        if !body.is_empty() {
            body.push_str("\\()");
        }
        for piece in part.split_inclusive(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
            let word = piece.trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_');
            if !word.is_empty() && args.contains(&word) {
                body.push('\\');
            }
            body.push_str(piece);
        }
    }
    let arg = |name: &&str| Arg {
        name: name.to_string(),
        optional: false,
        default: String::new(),
    };
    Some(Macro {
        name: name.into(),
        args: args.iter().filter(|a| !a.is_empty()).map(arg).collect(),
        takes_any: given.is_some(),
        body,
        file: String::new(),
    })
}

/// Puts each `\arg` in place. One nobody knows stays, and so counts as unclear.
fn fill_in<'v>(body: &str, value: impl Fn(&str) -> Option<&'v str>) -> String {
    let mut parts = body.split('\\');
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        if let Some(rest) = part.strip_prefix("()") {
            out.push_str(rest);
            continue;
        }
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let end = part.find(|c| !word(c)).unwrap_or(part.len());
        let (name, rest) = part.split_at_checked(end).unwrap_or((part, ""));
        match value(name) {
            Some(value) => out.push_str(value),
            None => {
                out.push('\\');
                out.push_str(name);
            }
        }
        out.push_str(rest);
    }
    out
}

/// Each `.macro name a:req, b=0, rest:vararg`. Comments are blank in `masked`.
pub(super) fn definitions(masked: &str) -> Vec<Macro> {
    let (mut all, mut open): (_, Option<Macro>) = (Vec::new(), None);
    for line in masked.split_inclusive('\n') {
        if let Some(new) = definition(line) {
            all.extend(open.replace(new));
        } else if first_word(line).0 == ".endm" {
            all.extend(open.take());
        } else if let Some(open) = &mut open {
            open.body.push_str(line);
        }
    }
    all.extend(open);
    all
}

fn definition(line: &str) -> Option<Macro> {
    let (word, rest) = first_word(line);
    if word != ".macro" {
        return None;
    }
    let (name, rest) = first_word(rest);
    let mut found = Macro {
        name: name.into(),
        args: Vec::new(),
        takes_any: false,
        body: String::new(),
        file: String::new(),
    };
    for word in rest.split([',', ' ', '\t', '\r', '\n']) {
        if word.is_empty() {
            continue;
        }
        found.takes_any |= word.ends_with(":vararg");
        if !word.ends_with(":vararg") {
            let end = word.find([':', '=']).unwrap_or(word.len());
            let default = word.split_once('=').map_or("", |(_, value)| value);
            found.args.push(Arg {
                name: word.get(..end).unwrap_or(word).into(),
                optional: !word.ends_with(":req"),
                default: default.into(),
            });
        }
    }
    Some(found)
}

/// The same length, with what macros hold blanked out: it does nothing until one is used.
pub(super) fn without_macros(masked: &str) -> String {
    let mut inside = false;
    let lines = masked.split_inclusive('\n').map(|line| {
        let starts = first_word(line).0 == ".macro";
        let hidden = inside || starts;
        inside = (inside || starts) && first_word(line).0 != ".endm";
        if hidden {
            let keep = |b: u8| {
                if matches!(b, b'\n' | b'\r') {
                    b as char
                } else {
                    ' '
                }
            };
            line.bytes().map(keep).collect()
        } else {
            line.to_string()
        }
    });
    lines.collect()
}
