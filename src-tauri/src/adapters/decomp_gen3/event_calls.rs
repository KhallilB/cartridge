//! What one script command does with a door or a person. One nobody can follow says so.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use super::commands::Commands;
use super::event_edits::ids_for_events;
use super::event_words::{
    is_data, is_naming, is_neither, is_other_kind, moves_someone, warps_somewhere,
};
use super::labels::{first_word, words};
use super::macro_calls::{Call, Macro, Macros};
use super::source::{MapFile, Source};
use super::symbols::Symbols;
use crate::sdk::WorkspaceResult;

/// Numbers from here on are the game's variables.
const FIRST_VARIABLE: i64 = 0x4000;
/// Whoever runs the script, who is there while it runs.
const TALKED_TO: &str = "VAR_LAST_TALKED";
/// The door number that means the two numbers after it are the place.
const NO_DOOR: i64 = 255;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Use {
    /// What its macros write out says more.
    LookInside,
    No,
    Yes,
    Unsure,
}

/// What an argument says about where a command works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Here,
    /// A name nothing explains could be any map.
    Unknown,
    Elsewhere,
}

/// The maps a question is about, by every name and number they have.
pub(super) struct Here<'s> {
    maps: Vec<&'s MapFile>,
    all: &'s [MapFile],
    symbols: &'s Symbols,
    pub macros: &'s Macros,
}

/// The people a question is about.
pub(super) struct People {
    pub numbers: RangeInclusive<usize>,
    /// Every name the map tool gives a new number when it builds.
    pub names: BTreeSet<String>,
}

impl<'s> Here<'s> {
    pub fn of(source: &'s Source<'_>, map: &MapFile) -> WorkspaceResult<Self> {
        let ids = ids_for_events(source, map)?;
        let all = source.maps()?;
        let maps = all.iter().filter(|m| ids.contains(&m.id.as_str()));
        Ok(Self {
            maps: maps.collect(),
            all,
            symbols: source.symbols()?,
            macros: source.macros()?,
        })
    }

    fn numbers(&self, own: &Commands<'_>, word: &str) -> Option<BTreeSet<i64>> {
        self.macros.numbers(own, self.symbols, word)
    }

    /// Whether these words name one of the maps, however they are written.
    fn named(&self, own: &Commands<'_>, arg: &str) -> Place {
        let is_id = |word: &str| self.all.iter().any(|m| m.id == word);
        let is_here = |word: &str| self.maps.iter().any(|m| m.id == word);
        // `MAP_NUM(PLACE)` leaves out the `MAP_`.
        let short = ["MAP_GROUP", "MAP_NUM"].iter().any(|f| arg.contains(f));
        // An argument nobody filled in could be any map.
        let mut unknown = arg.contains('\\');
        for word in words(arg) {
            let all = self.macros.meanings(own, word, &is_id);
            unknown |= !short && word.starts_with("MAP_") && !is_id(word) && all.contains(word);
            let mut all = all.into_iter().flat_map(words);
            if all.any(|w| is_here(w) || (short && is_here(&format!("MAP_{w}")))) {
                return Place::Here;
            }
        }
        if unknown {
            Place::Unknown
        } else {
            Place::Elsewhere
        }
    }

    /// Like `named`, where a command takes a map: a plain number is one too.
    fn at(&self, own: &Commands<'_>, arg: &str) -> Place {
        let named = self.named(own, arg);
        let is_id = |word: &str| self.all.iter().any(|m| m.id == word);
        let ids = || self.macros.meanings(own, arg, &is_id);
        if named != Place::Elsewhere || ids().into_iter().any(is_id) {
            return named;
        }
        let number = |m: &&MapFile| m.place.0 * 256 + m.place.1;
        match self.numbers(own, arg) {
            Some(all) if self.maps.iter().any(|m| all.contains(&number(m))) => Place::Here,
            None if !self.macros.has(arg) => Place::Unknown,
            _ => Place::Elsewhere,
        }
    }

    /// Whether two arguments are the group and the number of one of the maps.
    fn is_pair(&self, own: &Commands<'_>, group: &str, number: &str) -> bool {
        let is = |arg: &str, n: i64| self.numbers(own, arg).is_some_and(|all| all.contains(&n));
        let mut maps = self.maps.iter();
        maps.any(|m| is(group, m.place.0) && is(number, m.place.1))
    }

    /// Whether a command leads to this door or one after it.
    pub fn door(&self, own: &Commands<'_>, call: &Call<'_>, index: usize) -> Use {
        let is_warp = |call: &Call<'_>| call.name.contains("warp");
        let args = &call.args;
        if !is_warp(call) {
            if !people_in(call).is_empty() || is_naming(&call.name) {
                return Use::No;
            }
            let looks_in = call.made.is_some_and(|m| !m.body.trim().is_empty());
            if looks_in && !is_neither(&call.name) {
                return Use::LookInside;
            }
            let named = args.iter().any(|arg| self.named(own, arg) == Place::Here);
            return if named { Use::Unsure } else { Use::No };
        }
        // One that goes through another says there which argument is the map.
        if self.macros.written_out(call).iter().any(is_warp) {
            return Use::LookInside;
        }
        let Some((at, place, leads)) = self.map_in(own, args) else {
            return Use::No;
        };
        let known = warps_somewhere(&call.name);
        let otherwise = if known { Use::No } else { Use::Unsure };
        match args.get(at + 1..).unwrap_or_default() {
            // No door, or a map and a place.
            [] | [_, _] if leads => otherwise,
            [] | [_, _] => Use::Unsure,
            _ if place == Place::Unknown => Use::Unsure,
            [door, ..] => {
                let leads =
                    |to: &i64| *to != NO_DOOR && usize::try_from(*to).is_ok_and(|to| to >= index);
                match self.numbers(own, door) {
                    Some(all) if !all.iter().any(leads) => otherwise,
                    // A name nothing explains could be any of them.
                    _ => Use::Yes,
                }
            }
        }
    }

    /// Where the map is among a warp's arguments, and whether nothing comes before it.
    fn map_in(&self, own: &Commands<'_>, args: &[String]) -> Option<(usize, Place, bool)> {
        let mut at: Option<(usize, Place, bool)> = None;
        for (n, arg) in args.iter().enumerate() {
            let place = self.named(own, arg);
            if place == Place::Here || (place == Place::Unknown && at.is_none()) {
                let leads = at.is_some_and(|(before, _, leads)| leads && before + 1 == n);
                at = Some((n, place, n == 0 || leads));
            }
        }
        if let [group, number, _] | [group, number, _, _, _] = args {
            if self.is_pair(own, group, number) {
                return Some((1, Place::Here, true));
            }
        }
        let first = || Some((0, self.at(own, args.first()?), true));
        at.or_else(first)
            .filter(|(_, place, _)| *place != Place::Elsewhere)
    }

    /// Whether a command moves or changes one of these people. `ours` is for a script run here,
    /// and `written` for a line in the script itself. `held` is given each variable that says who.
    pub fn person(
        &self,
        own: &Commands<'_>,
        call: &Call<'_>,
        people: &People,
        (ours, written): (bool, bool),
        held: &mut dyn FnMut(&str),
    ) -> Use {
        let who = people_in(call);
        if who.is_empty() && (is_neither(&call.name) || is_naming(&call.name)) {
            return Use::No;
        }
        let is_one = |n: &i64| usize::try_from(*n).is_ok_and(|n| people.numbers.contains(&n));
        if who.is_empty() {
            let looks_like_one = |arg: &String| {
                let is_call = first_word(arg).1.starts_with('(') && !arg.starts_with('(');
                let numbers = || self.numbers(own, arg);
                !is_other_kind(arg) && !is_call && numbers().is_some_and(|n| n.iter().any(is_one))
            };
            let may_be = writes_numbers(call, written) && call.args.iter().any(looks_like_one);
            let mut args = call.args.iter();
            return if may_be && (ours || args.any(|a| self.named(own, a) == Place::Here)) {
                Use::Unsure
            } else {
                Use::LookInside
            };
        }
        let place = if ours {
            Place::Here
        } else {
            self.place_of(own, call, &who)
        };
        if place == Place::Elsewhere {
            return Use::No;
        }
        let mut meant = false;
        for who in who {
            // The map tool gives this name a new number when it builds.
            let all = self
                .macros
                .meanings(own, who, &|w| people.names.contains(w));
            if all.iter().any(|w| people.names.contains(*w)) || who == TALKED_TO {
                continue;
            }
            let numbers = self.numbers(own, who);
            let is_variable = |all: &BTreeSet<i64>| all.iter().any(|n| *n >= FIRST_VARIABLE);
            if who.starts_with("VAR_") || numbers.as_ref().is_some_and(is_variable) {
                held(who);
                continue;
            }
            // A name nothing explains could be any of them.
            meant |= numbers.is_none_or(|all| all.iter().any(is_one));
        }
        match (meant, place) {
            (false, _) => Use::No,
            (true, Place::Here) => Use::Yes,
            (true, _) => Use::Unsure,
        }
    }

    /// Which map a command says its people are on.
    fn place_of(&self, own: &Commands<'_>, call: &Call<'_>, who: &[&String]) -> Place {
        let names = call.made.map_or(&[][..], |made| &made.args);
        let mut found = Place::Elsewhere;
        for (n, arg) in call.args.iter().enumerate() {
            if who.iter().any(|who| std::ptr::eq(*who, arg)) {
                continue;
            }
            let is_map = match names.get(n) {
                Some(name) => name.name.to_ascii_lowercase().contains("map"),
                // `removeobject 2, MAP` takes nothing else.
                None => n == 1 && ["removeobject", "addobject"].contains(&&*call.name),
            };
            let place = if is_map {
                self.at(own, arg)
            } else {
                self.named(own, arg)
            };
            if place == Place::Here {
                return place;
            }
            if place == Place::Unknown {
                found = place;
            }
        }
        found
    }
}

/// Whether a command nobody knows could put someone's number in the game.
fn writes_numbers(call: &Call<'_>, written: bool) -> bool {
    if is_data(&call.name) {
        // What a macro writes in one byte is as likely a command's own number.
        let is_table = call.args.iter().any(|arg| arg.starts_with("VAR_"));
        return (written || call.name != ".byte") && !is_table;
    }
    // `NAME = 2`, `walk_down * 2` and a table's `VAR_A, 2: Script` aren't commands.
    let first = call.args.first();
    let is_line = first.is_none_or(|a| !a.is_empty() && !a.starts_with(['=', '*']));
    let writes = call.made.is_none_or(Macro::writes_what_it_is_given);
    !call.name.starts_with('.') && !call.name.contains("warp") && is_line && writes
}

/// The arguments that say which people a command moves or changes.
fn people_in<'c>(call: &'c Call<'_>) -> Vec<&'c String> {
    let is_person = |name: &str| {
        let name = name.to_ascii_lowercase().replace('_', "");
        name.contains("localid")
    };
    let named = call.made.iter().flat_map(|m| &m.args).zip(&call.args);
    let named: Vec<_> = named.filter(|(arg, _)| is_person(&arg.name)).collect();
    if !named.is_empty() {
        return named.into_iter().map(|(_, arg)| arg).collect();
    }
    let by_place = if moves_someone(&call.name) {
        call.args.first()
    } else {
        let is_battle = call.name == "trainerbattle";
        call.args.get(2).filter(|_| is_battle)
    };
    by_place.into_iter().collect()
}
