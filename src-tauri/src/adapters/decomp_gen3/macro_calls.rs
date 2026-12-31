//! What a command does once the macros it goes through are written out.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use super::budget::Budget;
use super::c_uses::Texts;
use super::commands::{is_set, named_value, statements, Command, Commands};
use super::event_words::{is_neither, moves_someone};
use super::labels::{
    after_define, conditions, first_word, join_lines, mask_but_words, mask_uses, words,
};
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
    /// The macros that do more than put data in the game.
    busy: BTreeSet<String>,
    pub budget: Rc<Budget>,
    ends: RefCell<BTreeMap<String, bool>>,
}

impl Macros {
    pub fn of(texts: &Texts, budget: Rc<Budget>) -> Self {
        let mut macros = Self::with(budget);
        let mut bare = false;
        for file in &texts.scripts.files {
            let masked = &file.masked;
            bare |= masked.contains(".altmacro");
            for mut found in definitions(masked) {
                found.file.clone_from(&file.path);
                macros.add(found);
            }
            macros.add_defines(&file.path, masked);
            macros.add_set(masked);
        }
        for (path, text) in &texts.c {
            if !path.ends_with(".json") {
                macros.add_defines(path, &join_lines(text));
            }
            // A script file can include a header for its macros.
            if path.ends_with(".h") && text.lines().any(is_for_scripts) {
                let masked = mask_uses(text);
                for mut found in definitions(&masked) {
                    found.file.clone_from(path);
                    macros.add(found);
                }
                let lines = masked.lines().filter(|line| is_set(first_word(line).0));
                lines.for_each(|line| macros.add_set(line));
            }
        }
        if bare {
            let all = macros.assembler.values_mut().flatten();
            all.for_each(|found| found.body = with_marks(found));
        }
        macros.find_opens();
        macros.add_made(texts);
        macros.find_busy();
        macros
    }

    /// Adds each value these lines give a name. One that is an argument shows when it is used.
    fn add_set(&mut self, masked: &str) {
        for (name, value) in statements(masked).filter_map(named_value) {
            if !value.contains('\\') {
                self.add_value(name, value);
            }
        }
    }

    /// None yet, for what one C list can use.
    pub fn with(budget: Rc<Budget>) -> Self {
        Self {
            budget,
            ..Self::default()
        }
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
        self.budget.start();
        // Without the work to look, one that is here twice does no harm.
        let may_look = all.is_empty() || self.budget.spend(all.len() * 8);
        let is_new = !may_look || !all.iter().any(same);
        all.extend(is_new.then_some(found));
        is_new
    }

    pub fn add_defines(&mut self, path: &str, text: &str) {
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

    pub fn find_opens(&mut self) {
        let is_open = |m: &Macro| m.kind == Kind::Call || m.joins || split_args(&m.body).len() != 1;
        self.opens = self.leading_to(&is_open);
        self.joins = self.leading_to(&|m| m.joins);
    }

    /// Each C macro like this, and each that leads to one.
    pub fn leading_to(&self, is_like: &dyn Fn(&Macro) -> bool) -> BTreeSet<String> {
        let all = self.c.iter().filter(|(_, all)| all.iter().any(is_like));
        let all = all.map(|(name, _)| name.clone()).collect();
        reaching(&[&self.c], all, &all_words)
    }

    fn find_busy(&mut self) {
        let is_busy = |name: &str, found: &Macro| {
            commands_of(found).any(|(word, rest)| {
                let word = word.to_ascii_lowercase();
                (asks(&word) && !asks(name))
                    || (word.contains("copyvar") && !rest.contains('\\'))
                    || moves_someone(&word)
                    || word.contains("warp")
                    || !(word.starts_with('.') || word == "map")
                        && !is_neither(&word)
                        && self.get(&word).next().is_none()
            })
        };
        let all = self.assembler.iter().chain(&self.c);
        let all = all.filter(|(name, all)| all.iter().any(|found| is_busy(name, found)));
        let all = all.map(|(name, _)| name.clone()).collect();
        // A command can also come after a `;` in what an argument stands for.
        let has_line = |word: &&str| {
            let all = self.c.get(*word).into_iter().flatten();
            all.into_iter().any(|m| m.body.contains(';'))
        };
        self.busy = reaching(&[&self.assembler, &self.c], all, &|found| {
            let commands = commands_of(found).map(|(word, _)| word);
            commands.chain(found.words().filter(has_line)).collect()
        });
    }

    /// Whether a macro does more than put data in the game, or may do.
    pub fn is_busy(&self, call: &Call<'_>) -> bool {
        call.made.is_some() && self.busy.contains(&call.name)
    }

    /// Adds each macro and value that another macro makes.
    fn add_made(&mut self, texts: &Texts) {
        for _ in 0..MOST_ROUNDS {
            let makes = |(_, all): &(&String, &Vec<Macro>)| all.iter().any(makes_more);
            let makers = self.assembler.iter().filter(makes);
            let mut makers: BTreeSet<_> = makers.map(|(name, _)| name.clone()).collect();
            if makers.is_empty() {
                return;
            }
            // A command whose name is joined could be any of them.
            let is_joined = |line: &str| {
                let word = line.split_whitespace().next();
                word.is_some_and(|word| word.contains('\\'))
            };
            let joins = |found: &Macro| statements(&found.body).any(is_joined);
            let joins = self
                .assembler
                .iter()
                .filter(|(_, all)| all.iter().any(joins));
            makers.extend(joins.map(|(name, _)| name.clone()));
            let makers = reaching(&[&self.assembler, &self.c], makers, &all_words);
            let (mut made, mut values, mut unmade) = (Vec::new(), Vec::new(), BTreeSet::new());
            for file in &texts.scripts.files {
                let text = without_macros(&file.masked);
                let (text, _) = Writer::file(self, &file.path, &text);
                let own = Commands::read(&file.path, &text);
                let is_maker = |word: &str| {
                    makers.contains(word) || makers.contains(&word.to_ascii_lowercase())
                };
                // A list in C is given the macro to use.
                let leads = |c: &&Command<'_>| {
                    is_maker(c.name) || c.args.iter().flat_map(|arg| words(arg)).any(is_maker)
                };
                for command in own.all.iter().filter(leads) {
                    let mut writer = Writer::new(self, &file.path, false);
                    let mut named = true;
                    let found = self.each(&mut writer, command, &mut |call| {
                        let value = value_of(call);
                        named &= value.iter().all(|(_, value)| !value.contains('\\'));
                        values.extend(value);
                        None
                    });
                    named &= writer.made.iter().all(|m| !m.name.contains('\\'));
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

    /// Each name like this that is given a value anywhere, scripts and assembly too.
    pub fn values_with<'m>(
        &'m self,
        prefix: &'m str,
    ) -> impl Iterator<Item = (&'m str, &'m BTreeSet<String>)> {
        let from = self.values.range(prefix.to_string()..);
        from.map(|(name, values)| (name.as_str(), values))
            .take_while(move |(name, _)| name.starts_with(prefix))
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
        let both = [&self.assembler, &self.c];
        (reaching(&both, names, &all_words), parts)
    }

    /// Every name that stands for one of these, however many names it goes through.
    pub fn other_names(&self, name: &str) -> BTreeSet<String> {
        let mut named = BTreeMap::<&str, Vec<&str>>::new();
        for (name, values) in &self.values {
            for word in values.iter().flat_map(|value| words(value)) {
                named.entry(word).or_default().push(name);
            }
        }
        self.closed([name.to_string()].into(), |name| {
            named.remove(name).unwrap_or_default()
        })
    }

    /// These names, and each one `next` gives for a name that is already in.
    pub fn closed<'n>(
        &self,
        from: BTreeSet<String>,
        mut next: impl FnMut(&str) -> Vec<&'n str>,
    ) -> BTreeSet<String> {
        let mut left: Vec<_> = from.iter().cloned().collect();
        let mut all = from;
        while let Some(name) = left.pop() {
            self.budget.start();
            if !self.budget.spend(name.len()) {
                break;
            }
            for new in next(&name) {
                if all.insert(new.into()) {
                    left.push(new.into());
                }
            }
        }
        all
    }

    /// Every word these words can turn into. `None` when that is too much to follow.
    pub fn words_behind<'w>(&'w self, text: &'w str) -> Option<BTreeSet<&'w str>> {
        self.budget.start();
        let (mut all, mut left) = (BTreeSet::new(), words(text).collect::<Vec<_>>());
        while let Some(word) = left.pop() {
            if all.insert(word) {
                if !self.budget.spend(word.len()) {
                    return None;
                }
                left.extend(self.get(word).flat_map(Macro::words));
                let values = self.values.get(word).into_iter().flatten();
                left.extend(values.flat_map(|value| words(value)));
            }
        }
        Some(all)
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

    /// The one number a word stands for, however it is built.
    pub fn number(&self, own: &Commands<'_>, symbols: &Symbols, word: &str) -> Option<i64> {
        let all = self.numbers(own, symbols, word)?;
        all.first().copied().filter(|_| all.len() == 1)
    }

    /// Whether a script always stops at this command. Each name is worked out once.
    pub fn stops(&self, name: &str) -> bool {
        let mut known = self.ends.borrow_mut();
        if let Some(known) = known.get(name) {
            return *known;
        }
        // Each one being looked at, its last words, and how many of those are done.
        let mut path = vec![(name.to_string(), self.last_words(name), 0)];
        while let Some((at, last, done)) = path.last_mut() {
            if let Some(next) = last.as_ref().and_then(|last| last.get(*done).copied()) {
                *done += 1;
                // One that leads back to itself never gets to an ending.
                if !known.contains_key(next) {
                    known.insert(next.to_string(), false);
                    path.push((next.to_string(), self.last_words(next), 0));
                }
                continue;
            }
            let ends = |all: &Vec<&str>| all.iter().all(|w| known.get(*w) == Some(&true));
            let answer = is_ending(at) || last.as_ref().is_some_and(ends);
            known.insert(at.clone(), answer);
            path.pop();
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
        if writer.unclear || self.budget.is_spent() {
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
            Some(all) => {
                let fits = |m: &&Macro| self.budget.spend(m.args.len() * command.args.len());
                let all = all.iter().take_while(fits);
                all.map(|m| call(Some(m), command)).collect()
            }
        }
    }
}

/// The first word of each line that does something, and what follows it.
fn commands_of(found: &Macro) -> impl Iterator<Item = (&str, &str)> {
    statements(&found.body)
        .map(first_word)
        .filter(puts_something)
}

/// Whether the game's own command of this name compares something, or goes on if it is so.
fn asks(name: &str) -> bool {
    let all = ["compare", "goto_if", "call_if", "switch", "case"];
    all.iter().any(|start| name.starts_with(start))
}

/// Whether a header's line is for the assembler, such as `.macro` or `.set`.
fn is_for_scripts(line: &str) -> bool {
    let (word, _) = first_word(line);
    word.eq_ignore_ascii_case(".macro") || is_set(word)
}

/// The last command of a macro, unless a build may leave it out.
fn last_word(found: &Macro) -> Option<&str> {
    if found.body.lines().any(|line| conditions(line) > 0) {
        return None;
    }
    let mut last = None;
    for (word, _) in commands_of(found) {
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

/// Whether using a macro makes another one, or gives a name a value it is given.
fn makes_more(found: &Macro) -> bool {
    let names = |line: &str| {
        let line = line.trim_start();
        let set = named_value(line)
            .is_some_and(|(name, value)| name.contains('\\') || value.contains('\\'));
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

fn all_words(found: &Macro) -> Vec<&str> {
    found.words().collect()
}

/// These macros, and every one that names one of them or leads to one that does.
/// `leads` gives the names a macro has in it.
fn reaching(
    all: &[&BTreeMap<String, Vec<Macro>>],
    from: BTreeSet<String>,
    leads: &dyn Fn(&Macro) -> Vec<&str>,
) -> BTreeSet<String> {
    if from.is_empty() {
        return from;
    }
    let mut callers = BTreeMap::<&str, Vec<&str>>::new();
    for (name, found) in all.iter().flat_map(|all| all.iter()) {
        for word in found.iter().flat_map(leads) {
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
    // A name that is given a value keeps its case.
    let name = match args.first() {
        Some(value) if value.starts_with('=') => command.name.into(),
        _ => command.name.to_ascii_lowercase(),
    };
    Call {
        name,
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
    // In quotes nothing is split, so each pair stands for quotes of the same length.
    let (mut shown, mut before) = (String::with_capacity(rest.len()), b',');
    let (mut left, mut all) = (rest, Vec::new());
    while let Some(letter) = left.chars().next() {
        let end = left.find('>').filter(|_| letter == '<' && before == b',');
        let end = end.map_or(letter.len_utf8(), |end| end + 1);
        let (part, after) = left.split_at_checked(end).unwrap_or((left, ""));
        if end > 1 && letter == '<' {
            shown.push('"');
            shown.extend(std::iter::repeat_n('_', end - 2));
            shown.push('"');
        } else {
            shown.push_str(part);
        }
        if !letter.is_whitespace() {
            before = if letter == '<' { b',' } else { letter as u8 };
        }
        left = after;
    }
    for arg in split_args(&shown) {
        let at = arg.as_ptr() as usize - shown.as_ptr() as usize;
        let arg = rest.get(at..at + arg.len()).unwrap_or_default();
        let inside = arg.strip_prefix('<').and_then(|a| a.strip_suffix('>'));
        all.push(inside.unwrap_or(arg));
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
