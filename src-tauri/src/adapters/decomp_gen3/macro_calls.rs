//! What a command does once the macros it goes through are written out.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use super::budget::Budget;
use super::c_uses::Texts;
use super::commands::{is_set, named_value, statements, Command, Commands};
use super::labels::{after_define, conditions, first_word, join_lines, mask_but_words, words};
use super::macro_text::{
    c_macro, definitions, split_args, unquoted, with_marks, without_macros, Kind, Macro,
};
use super::numbers::parse_number;
use super::run_ons::puts_something;
use super::symbols::Symbols;
use super::write_out::Writer;
use crate::adapters::gen3_script::GEN3_OPCODE_SPECS;

/// How many macros inside each other are followed from one line.
const MOST_DEEP: usize = 100;
/// How often macros that make macros are looked for in what others made.
const MOST_ROUNDS: usize = 4;

/// A command with its arguments in the macro's order. One left out at the end isn't there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Call<'m> {
    pub name: String,
    pub args: Vec<String>,
    /// How the project defines it, when that is known.
    pub made: Option<&'m Macro>,
    /// Whether it is in the script itself, not in a macro.
    pub written: bool,
    /// Whether it is part of what a warp writes.
    pub in_warp: bool,
}

impl Call<'_> {
    pub fn is_warp(&self) -> bool {
        self.name.contains("warp")
    }
}

/// What a command does with whatever is being looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Found {
    No,
    Yes,
    /// It couldn't be written out to its end.
    Unclear,
}

/// What every macro and every other name in the project stands for.
#[derive(Debug, Default)]
pub(super) struct Macros {
    /// By name in lower case, as the assembler reads them. A name can have several.
    assembler: BTreeMap<String, Vec<Macro>>,
    c: BTreeMap<String, Vec<Macro>>,
    values: BTreeMap<String, BTreeSet<String>>,
    /// The C macros that stand for more than one plain value.
    pub opens: BTreeSet<String>,
    /// The C macros that put names together, or lead to one that does.
    pub joins: BTreeSet<String>,
    /// Lines that may make a macro nobody could write out, with their files.
    pub unmade: BTreeSet<(String, String)>,
    pub budget: Rc<Budget>,
    ends: RefCell<BTreeMap<String, bool>>,
}

impl Macros {
    pub fn of(texts: &Texts, budget: Rc<Budget>) -> Self {
        let mut macros = Self {
            budget,
            ..Self::default()
        };
        let mut bare = false;
        for file in &texts.scripts.files {
            let masked = &file.masked;
            bare |= masked.contains(".altmacro");
            for mut found in definitions(masked) {
                found.file.clone_from(&file.path);
                macros.add(found);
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
        if bare {
            let all = macros.assembler.values_mut().flatten();
            all.for_each(|found| found.body = with_marks(found));
        }
        macros.find_opens();
        macros.add_made(texts);
        macros
    }

    /// Whether the macro is new.
    fn add(&mut self, mut found: Macro) -> bool {
        found.writes_numbers = found.writes_what_it_is_given();
        found.joins = found.joins_parts();
        let all = match found.kind {
            Kind::Assembler => {
                let name = found.name.to_ascii_lowercase();
                self.assembler.entry(name).or_default()
            }
            _ => self.c.entry(found.name.clone()).or_default(),
        };
        let same = |m: &Macro| (&m.body, &m.args, m.kind) == (&found.body, &found.args, found.kind);
        let is_new = !all.iter().any(same);
        all.extend(is_new.then_some(found));
        is_new
    }

    fn add_defines(&mut self, path: &str, text: &str) {
        for line in text.lines().filter(|l| after_define(l).is_some()) {
            let line = mask_but_words(line, &["//"]);
            if let Some(mut found) = c_macro(&line) {
                found.file = path.into();
                if let Some((name, value)) = named_value(&line).filter(|_| found.kind == Kind::Name)
                {
                    self.add_value(name, value);
                }
                self.add(found);
            }
        }
    }

    fn add_value(&mut self, name: &str, value: &str) -> bool {
        let known = self.values.entry(name.into()).or_default();
        known.insert(value.into())
    }

    fn find_opens(&mut self) {
        let is_open = |m: &Macro| m.kind == Kind::Call || m.joins || split_args(&m.body).len() != 1;
        let all = self.c.iter().filter(|(_, all)| all.iter().any(is_open));
        let all = all.map(|(name, _)| name.clone()).collect();
        self.opens = reaching(&[&self.c], all);
        let all = self.c.iter().filter(|(_, all)| all.iter().any(|m| m.joins));
        let all = all.map(|(name, _)| name.clone()).collect();
        self.joins = reaching(&[&self.c], all);
    }

    /// Adds each macro and value that another macro makes.
    fn add_made(&mut self, texts: &Texts) {
        for _ in 0..MOST_ROUNDS {
            let makes = |(_, all): &(&String, &Vec<Macro>)| all.iter().any(makes_more);
            let makers = self.assembler.iter().filter(makes);
            let makers = makers
                .map(|(name, _)| name.clone())
                .collect::<BTreeSet<_>>();
            if makers.is_empty() {
                return;
            }
            let makers = reaching(&[&self.assembler, &self.c], makers);
            let (mut made, mut values, mut unmade) = (Vec::new(), Vec::new(), BTreeSet::new());
            for file in &texts.scripts.files {
                let text = without_macros(&file.masked);
                let own = Commands::read(&file.path, &text);
                let leads = |c: &&Command<'_>| makers.contains(&*c.name.to_ascii_lowercase());
                for command in own.all.iter().filter(leads) {
                    let mut writer = Writer::new(self, &file.path, false);
                    let found = self.each(&mut writer, command, &mut |call| {
                        values.extend(value_of(call));
                        None
                    });
                    let named = writer.made.iter().all(|m| !m.name.contains('\\'));
                    if found == Found::Unclear || !named {
                        unmade.insert((file.path.clone(), command.name.to_string()));
                    }
                    made.extend(writer.made.into_iter().map(|mut m| {
                        m.file.clone_from(&file.path);
                        m
                    }));
                }
            }
            let mut any_new = false;
            for found in made {
                any_new |= self.add(found);
            }
            for (name, value) in values {
                any_new |= self.add_value(&name, &value);
            }
            self.unmade.extend(unmade);
            if !any_new {
                return;
            }
        }
    }

    fn get(&self, name: &str) -> impl Iterator<Item = &Macro> {
        let c = self.c.get(name).into_iter();
        c.chain(self.assembler(name)).flatten()
    }

    fn assembler(&self, name: &str) -> Option<&Vec<Macro>> {
        let found = self.assembler.get(name);
        found.or_else(|| self.assembler.get(&name.to_ascii_lowercase()))
    }

    /// What a word stands for in C, with the name as it is kept here.
    pub fn in_c(&self, name: &str) -> Option<(&str, &[Macro])> {
        let (name, all) = self.c.get_key_value(name)?;
        Some((name, all))
    }

    /// Whether anything gives this name a value or makes a macro of it.
    pub fn has(&self, name: &str) -> bool {
        self.values.contains_key(name) || self.get(name).next().is_some()
    }

    /// Every macro that puts a name together out of parts, or leads to one that does.
    pub fn joining(&self) -> (BTreeSet<String>, BTreeSet<&str>) {
        let (mut names, mut parts) = (BTreeSet::new(), BTreeSet::new());
        for (name, all) in self.assembler.iter().chain(&self.c) {
            for found in all.iter().filter(|m| m.joins) {
                names.insert(name.clone());
                parts.extend(words(&found.body));
            }
        }
        (reaching(&[&self.assembler, &self.c], names), parts)
    }

    /// Every name that stands for one of these, however many names it goes through.
    pub fn other_names(&self, name: &str) -> BTreeSet<String> {
        let mut all = BTreeSet::from([name.to_string()]);
        loop {
            let leads = |values: &BTreeSet<String>| {
                values
                    .iter()
                    .flat_map(|v| words(v))
                    .any(|w| all.contains(w))
            };
            let new = self
                .values
                .iter()
                .filter(|(name, values)| !all.contains(*name) && leads(values));
            let new: Vec<_> = new.map(|(name, _)| name.clone()).collect();
            if new.is_empty() {
                return all;
            }
            all.extend(new);
        }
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
            // Without any work left the word itself is all that is known.
            if !self.budget.spend(word.len()) {
                ends.insert(word);
                break;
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
        let number = |text: &str| {
            let number = parse_number(text).or_else(|| symbols.written(text));
            number.or_else(|| symbols.written(&self.with_values(own, text, &known)?))
        };
        all.into_iter().map(number).collect()
    }

    /// A sum with each name in it as the one value it has.
    fn with_values(
        &self,
        own: &Commands<'_>,
        text: &str,
        known: &dyn Fn(&str) -> bool,
    ) -> Option<String> {
        let has = |word: &str| own.values.contains_key(word) || self.values.contains_key(word);
        if !text.contains(['+', '-']) || !words(text).any(has) {
            return None;
        }
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let mut out = String::with_capacity(text.len());
        for piece in text.split_inclusive(|c| !word(c)) {
            let name = piece.trim_end_matches(|c| !word(c));
            let all = self.meanings(own, name, known);
            let value = all.first().filter(|_| all.len() == 1)?;
            out.push_str(value);
            out.push_str(piece.get(name.len()..).unwrap_or_default());
        }
        Some(out)
    }

    /// Whether a script always stops at this command. Each name is worked out once.
    pub fn stops(&self, name: &str) -> bool {
        let mut known = self.ends.borrow_mut();
        let (mut path, mut open) = (vec![name.to_string()], BTreeSet::new());
        while let Some(at) = path.last() {
            if known.contains_key(at) {
                open.remove(at);
                path.pop();
                continue;
            }
            open.insert(at.clone());
            let last = self.last_words(at);
            // One that leads back to itself never gets to an ending.
            let next = last
                .iter()
                .flatten()
                .find(|w| !known.contains_key(**w) && !open.contains(**w));
            if let Some(next) = next {
                path.push(next.to_string());
                continue;
            }
            let ends = |all: Vec<&str>| all.iter().all(|w| known.get(*w).copied().unwrap_or(false));
            let answer = is_ending(at) || last.is_some_and(ends);
            known.insert(at.clone(), answer);
        }
        known.get(name).copied().unwrap_or(false)
    }

    /// The last command of each macro with this name.
    fn last_words(&self, name: &str) -> Option<Vec<&str>> {
        let all = self.get(name).map(last_word).collect::<Option<Vec<_>>>()?;
        (!all.is_empty() && !is_ending(name)).then_some(all)
    }

    /// Whether `test` holds for this command, or for one its macros write out.
    /// `test` gives `None` to look further in.
    pub fn any<'m>(
        &'m self,
        command: &Command<'_>,
        every_name: bool,
        test: &mut dyn FnMut(&Call<'m>) -> Option<bool>,
    ) -> Found {
        self.each(&mut Writer::new(self, "", every_name), command, test)
    }

    pub fn each<'m>(
        &'m self,
        writer: &mut Writer<'m>,
        command: &Command<'_>,
        test: &mut dyn FnMut(&Call<'m>) -> Option<bool>,
    ) -> Found {
        self.budget.start();
        let is_c = |word: &str| self.in_c(word).is_some();
        let mut first = if words(command.name)
            .chain(command.args.iter().flat_map(|a| words(a)))
            .any(is_c)
        {
            writer.commands(&command.line())
        } else {
            self.calls(command)
        };
        first.iter_mut().for_each(|call| call.written = true);
        let mut left: Vec<_> = first.into_iter().rev().map(|call| (call, 0)).collect();
        while let Some((call, deep)) = left.pop() {
            let letters = call.args.iter().map(String::len).sum();
            if !self.budget.spend(letters) {
                writer.unclear = true;
                break;
            }
            match test(&call) {
                Some(true) => return Found::Yes,
                Some(false) => continue,
                None if call.made.is_none() => continue,
                None => {}
            }
            if deep >= MOST_DEEP {
                writer.unclear = true;
                continue;
            }
            let mut inside = writer.written_out(&call);
            let in_warp = call.in_warp || call.is_warp();
            inside.iter_mut().for_each(|call| call.in_warp = in_warp);
            left.extend(inside.into_iter().rev().map(|call| (call, deep + 1)));
        }
        if writer.unclear {
            Found::Unclear
        } else {
            Found::No
        }
    }

    /// Whether this call gets to a warp further in.
    pub fn leads_to_warp(&self, call: &Call<'_>) -> bool {
        let args = call.args.iter().map(String::as_str).collect();
        let command = Command::new(&call.name, args);
        let mut first = true;
        let found = self.any(&command, false, &mut |call| {
            let is_outer = std::mem::take(&mut first);
            (!is_outer && call.is_warp()).then_some(true)
        });
        found == Found::Yes
    }

    pub fn calls(&self, command: &Command<'_>) -> Vec<Call<'_>> {
        match self.assembler(command.name) {
            None => vec![call(None, command)],
            Some(all) => all.iter().map(|m| call(Some(m), command)).collect(),
        }
    }
}

/// The last command of a macro, unless a build may leave it out.
fn last_word(found: &Macro) -> Option<&str> {
    if found.body.lines().any(|line| conditions(line) > 0) {
        return None;
    }
    let all = statements(&found.body).map(first_word);
    let mut last = None;
    for (word, _) in all.filter(puts_something) {
        if word.starts_with(".if") {
            return None;
        }
        last = Some(word);
    }
    last
}

fn is_ending(name: &str) -> bool {
    const ENDINGS: &[&str] = &["gotostd", "gotobeatenscript", "gotopostbattlescript"];
    let mut specs = GEN3_OPCODE_SPECS.iter();
    ENDINGS.contains(&name) || specs.any(|s| s.terminates_block && s.mnemonic == name)
}

/// Whether using a macro makes another one, or gives a name it is given a value.
fn makes_more(found: &Macro) -> bool {
    let names = |line: &str| {
        let line = line.trim_start();
        let set = named_value(line).is_some_and(|(name, _)| name.contains('\\'));
        set || (line.starts_with('\\') && line.contains('='))
    };
    found.body.contains(".macro")
        || (found.body.contains('\\') && statements(&found.body).any(names))
}

/// The name a line gives a value, and the value.
fn value_of(call: &Call<'_>) -> Option<(String, String)> {
    let (first, second) = (call.args.first()?, call.args.get(1));
    if is_set(&call.name) {
        return Some((first.clone(), second?.clone()));
    }
    let value = first.strip_prefix('=')?.trim_start_matches('=').trim();
    Some((call.name.clone(), value.into()))
}

/// These macros, and every one that names one of them or leads to one that does.
fn reaching(all: &[&BTreeMap<String, Vec<Macro>>], from: BTreeSet<String>) -> BTreeSet<String> {
    if from.is_empty() {
        return from;
    }
    let mut callers = BTreeMap::<&str, Vec<&str>>::new();
    for (name, found) in all.iter().flat_map(|all| all.iter()) {
        for word in found.iter().flat_map(|m| words(&m.body)) {
            let known = |word: &str| all.iter().find_map(|all| Some(all.get_key_value(word)?.0));
            if let Some(word) = known(word).or_else(|| known(&word.to_ascii_lowercase())) {
                callers.entry(word).or_default().push(name);
            }
        }
    }
    let mut next: Vec<_> = from.iter().cloned().collect();
    let mut found = from;
    while let Some(name) = next.pop() {
        for caller in callers.remove(&*name).unwrap_or_default() {
            if found.insert(caller.into()) {
                next.push(caller.into());
            }
        }
    }
    found
}

fn call<'m>(made: Option<&'m Macro>, command: &Command<'_>) -> Call<'m> {
    let any = made.filter(|m| m.takes_any).map(|m| m.args.len() - 1);
    let places = made.map_or(&[][..], |m| &m.args);
    let (mut args, mut at) = (Vec::<String>::new(), 0);
    let given = command.rest.map_or_else(Vec::new, in_angles);
    let given = if given.is_empty() {
        &command.args
    } else {
        &given
    };
    for arg in given {
        // One that takes any gets the rest of the line as it is written.
        if Some(at) == any {
            args.resize(at, String::new());
            let start = |rest: &str| arg.as_ptr() as usize - rest.as_ptr() as usize;
            let left = command.rest.and_then(|rest| rest.get(start(rest)..));
            let left = left.map(|rest| rest.trim().to_string());
            let left = left.or_else(|| Some(command.args.get(at..)?.join(", ")));
            args.extend(left.map(|left| unquoted_whole(&left).to_string()));
            break;
        }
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
            *slot = unquoted(value).into();
        }
    }
    while args.last().is_some_and(String::is_empty) {
        args.pop();
    }
    Call {
        name: command.name.to_ascii_lowercase(),
        args,
        made,
        written: false,
        in_warp: false,
    }
}

/// The arguments when some are in `< >`, as `.altmacro` allows. Empty when none are.
fn in_angles(rest: &str) -> Vec<&str> {
    let starts = |text: &str| text.trim_start().starts_with('<');
    if !rest.contains('>') || !split_args(rest).iter().any(|arg| starts(arg)) {
        return Vec::new();
    }
    let (mut all, mut left) = (Vec::new(), rest);
    while let Some(first) = split_args(left).first().copied() {
        let at = first.as_ptr() as usize - left.as_ptr() as usize;
        let end = left.find('>').filter(|_| starts(first));
        let (arg, end) = match end {
            Some(end) => (left.get(at + 1..end), end + 1),
            None => (Some(first), at + first.len()),
        };
        all.extend(arg);
        left = left.get(end..).unwrap_or_default().trim_start();
        left = left.strip_prefix(',').unwrap_or(left);
    }
    all
}

/// Without its quotes, when they are around all of it and not around each part.
fn unquoted_whole(text: &str) -> &str {
    let inside = unquoted(text);
    if inside.contains('"') {
        text
    } else {
        inside
    }
}
