//! Scripts that ask who the player talked to. A number there means one of the people.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

use super::event_calls::FIRST_VARIABLE;
use super::event_words::{is_neither, is_other_kind};
use super::labels::words;
use super::macro_calls::{Call, Macros};
use super::symbols::Symbols;

/// Whoever runs the script, who is there while it runs.
pub(super) const TALKED_TO: &str = "VAR_LAST_TALKED";

pub(super) struct TalkedTo {
    /// Its names, and its number if it has one.
    names: BTreeSet<String>,
    /// Other variables that a script copies it to, each as what it stands for.
    copies: RefCell<BTreeSet<String>>,
    /// What each variable is copied to.
    copied: RefCell<BTreeMap<String, BTreeSet<String>>>,
    /// Whether the last `switch` was about who was talked to.
    asking: Cell<bool>,
}

/// What a number or name could be, as far as anyone can tell.
pub(super) type Numbers<'a> = &'a dyn Fn(&str) -> Option<BTreeSet<i64>>;

/// What a variable stands for: the same for each of its names.
pub(super) type StandsFor<'a> = &'a dyn Fn(&str) -> BTreeSet<String>;

impl TalkedTo {
    pub fn of(macros: &Macros, symbols: &Symbols) -> Self {
        let mut names = macros.other_names(TALKED_TO);
        names.extend(symbols.number(TALKED_TO).map(|n| n.to_string()));
        Self {
            names,
            copies: RefCell::default(),
            copied: RefCell::default(),
            asking: Cell::new(false),
        }
    }

    /// Follows each copy to the ones made from it. Says whether that gave any new ones.
    pub fn follow_copies(&self, macros: &Macros) -> bool {
        let copied = self.copied.borrow();
        let from = copied.keys().filter(|from| self.is_one(from));
        let all = macros.closed(from.cloned().collect(), |from| {
            let to = copied.get(from).into_iter().flatten();
            to.map(String::as_str).collect()
        });
        let known = self.copies.replace(all);
        known != *self.copies.borrow()
    }

    fn is_one(&self, word: &str) -> bool {
        self.names.contains(word) || self.copies.borrow().contains(word)
    }

    /// Whether a command could be asking for one of these people by number.
    pub fn asks_for(
        &self,
        call: &Call<'_>,
        numbers: Numbers<'_>,
        stands_for: StandsFor<'_>,
        is_one: &dyn Fn(i64) -> bool,
        has_name: &dyn Fn(&str) -> bool,
    ) -> bool {
        let is_named =
            |word: &str| self.is_one(word) || stands_for(word).iter().any(|word| self.is_one(word));
        let named = |arg: &str| is_named(arg) || words(arg).any(is_named);
        let args: Vec<_> = call.args.iter().map(String::as_str).collect();
        let at = args.iter().position(|arg| named(arg));
        // A number counts when it is one of theirs, and so does what nobody can work out.
        let is_theirs = |word: &str| numbers(word).is_some_and(|all| all.into_iter().any(is_one));
        let may_be = |word: &str| {
            let held =
                |all: BTreeSet<i64>| all.into_iter().any(|n| is_one(n) || n >= FIRST_VARIABLE);
            !has_name(word) && numbers(word).is_none_or(held)
        };
        let copies = ["copyvar", "setorcopyvar"].contains(&&*call.name);
        if let ([to, from, ..], true) = (args.as_slice(), copies) {
            let mut copied = self.copied.borrow_mut();
            let to = stands_for(to);
            for from in stands_for(from)
                .into_iter()
                .chain(words(from).map(String::from))
            {
                copied.entry(from).or_default().extend(to.iter().cloned());
            }
        }
        match (&*call.name, args.as_slice()) {
            ("switch", _) => {
                self.asking.set(at.is_some());
                false
            }
            ("case", _) => {
                // Poryscript can have several on one line.
                let case = match args.first() {
                    Some(first) if !args.iter().any(|arg| arg.contains(':')) => first.to_string(),
                    _ => args.join(" "),
                };
                let mut cases = case
                    .split("case ")
                    .map(|c| c.split(':').next().unwrap_or(c));
                self.asking.get() && cases.any(|case| may_be(case.trim()))
            }
            (_, [_, from, ..]) if copies && named(from) => false,
            (name, _) => {
                // What a project's own macro does with a number shows further in.
                let says = is_neither(name) || call.made.is_none_or(|made| made.writes_numbers);
                let Some(at) = at.filter(|_| says && !name.starts_with("buffer")) else {
                    return false;
                };
                let compares = ["compare", "goto_if", "call_if", "set", "add", "sub"];
                let compares = compares.iter().any(|start| name.starts_with(start));
                let next = |n: usize| compares && n.abs_diff(at) == 1;
                let in_sum = args.get(at).is_some_and(|arg| {
                    let mut sides = arg.split("&&").flat_map(|part| part.split("||"));
                    sides.any(|side| {
                        let other = |word: &&str| !is_named(word) && *word != "var";
                        let compares = ["==", "!=", "<", ">"].iter().any(|how| side.contains(how));
                        named(side) && compares && words(side).filter(other).any(may_be)
                    })
                });
                let mut others = args.iter().enumerate().filter(|(n, _)| *n != at);
                in_sum
                    || others.any(|(n, arg)| {
                        is_theirs(arg)
                            || (next(n) && !is_other_kind_but_a_variable(arg) && may_be(arg))
                    })
            }
        }
    }
}

fn is_other_kind_but_a_variable(word: &str) -> bool {
    is_other_kind(word) && !word.starts_with("VAR_")
}
