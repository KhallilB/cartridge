//! What one script command does with a door or a person. One nobody can follow says so.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use super::commands::Commands;
use super::event_edits::ids_for_events;
use super::event_words::{
    is_data, is_naming, is_neither, is_other_kind, moves_someone, warps_somewhere,
};
use super::labels::{first_word, words};
use super::macro_calls::{Call, Macros};
use super::source::{MapFile, Source};
use super::symbols::Symbols;
use super::talked_to::{TalkedTo, TALKED_TO};
use crate::sdk::WorkspaceResult;

/// Numbers from here on are the game's variables.
pub(super) const FIRST_VARIABLE: i64 = 0x4000;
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
    /// What these maps are called.
    here: BTreeSet<&'s str>,
    /// What every map is called.
    ids: BTreeSet<&'s str>,
    symbols: &'s Symbols,
    pub macros: &'s Macros,
    pub talked_to: TalkedTo,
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
        let here: BTreeSet<_> = ids.into_iter().collect();
        let maps = all.iter().filter(|m| here.contains(m.id.as_str()));
        let (symbols, macros) = (source.symbols()?, source.macros()?);
        Ok(Self {
            maps: maps.collect(),
            here,
            ids: all.iter().map(|m| m.id.as_str()).collect(),
            symbols,
            macros,
            talked_to: TalkedTo::of(macros, symbols),
        })
    }

    fn numbers(&self, own: &Commands<'_>, word: &str) -> Option<BTreeSet<i64>> {
        self.macros.numbers(own, self.symbols, word)
    }

    /// What a variable stands for, however it is written: numbers, and names nobody gives one.
    fn stands_for(&self, own: &Commands<'_>, word: &str) -> BTreeSet<String> {
        let ends = self.macros.meanings(own, word, &|_| false).into_iter();
        let all = ends.flat_map(|end| match self.numbers(own, end) {
            Some(all) => {
                let all = all.into_iter().filter(|n| *n >= FIRST_VARIABLE);
                all.map(|n| n.to_string()).collect()
            }
            None => vec![end.to_string()],
        });
        all.collect()
    }

    /// Whether these words name one of the maps, however they are written.
    fn named(&self, own: &Commands<'_>, arg: &str) -> Place {
        let is_id = |word: &str| self.ids.contains(word);
        let is_here = |word: &str| self.here.contains(word);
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
        let is_id = |word: &str| self.ids.contains(word);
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
        let (groups, numbers) = (self.numbers(own, group), self.numbers(own, number));
        let (groups, numbers) = (groups.unwrap_or_default(), numbers.unwrap_or_default());
        let mut places = self.maps.iter().map(|m| m.place);
        places.any(|(group, n)| groups.contains(&group) && numbers.contains(&n))
    }

    /// Whether a command leads to this door or one after it.
    pub fn door(&self, own: &Commands<'_>, call: &Call<'_>, index: usize) -> Use {
        let args = &call.args;
        let looks_in = call.made.is_some_and(|m| !m.body.trim().is_empty());
        let is_busy = self.macros.is_busy(call);
        if !call.is_warp() {
            if is_naming(&call.name) || (moves(&call.name) && !is_busy) {
                return Use::No;
            }
            if looks_in && (is_busy || !is_neither(&call.name)) {
                return Use::LookInside;
            }
            let may_be = |arg: &String| match self.named(own, arg) {
                Place::Here => true,
                Place::Unknown => arg.contains('\\') && !is_text(&call.name),
                Place::Elsewhere => false,
            };
            let named = args.iter().any(may_be);
            return if named { Use::Unsure } else { Use::No };
        }
        // One that goes through another says there which argument is the map.
        if looks_in && self.macros.leads_to_warp(call) {
            return Use::LookInside;
        }
        let Some((at, place, leads)) = self.map_in(own, args) else {
            return if looks_in { Use::LookInside } else { Use::No };
        };
        let known = warps_somewhere(&call.name);
        let otherwise = match known {
            true if is_busy => Use::LookInside,
            true => Use::No,
            false => Use::Unsure,
        };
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

    /// Whether a command moves or changes one of these people. `ours` is for a script run here.
    /// `held` is given each variable that says who.
    pub fn person(
        &self,
        own: &Commands<'_>,
        call: &Call<'_>,
        people: &People,
        ours: bool,
        held: &mut dyn FnMut(&str),
    ) -> Use {
        let who = people_in(call);
        let is_number = |n: i64| usize::try_from(n).is_ok_and(|n| people.numbers.contains(&n));
        let numbers = |word: &str| self.numbers(own, word);
        let has_name = |word: &str| people.names.contains(word);
        if who.is_empty() && ours {
            let talked_to = &self.talked_to;
            let stands_for = |word: &str| self.stands_for(own, word);
            if talked_to.asks_for(call, &numbers, &stands_for, &is_number, &has_name) {
                return Use::Unsure;
            }
        }
        let is_busy = self.macros.is_busy(call);
        if is_naming(&call.name) || (who.is_empty() && is_neither(&call.name) && !is_busy) {
            return Use::No;
        }
        let is_one = |n: &i64| is_number(*n);
        if who.is_empty() {
            let looks_like_one = |arg: &String| {
                let is_call = first_word(arg).1.starts_with('(') && !arg.starts_with('(');
                let may_be = || match numbers(arg) {
                    Some(all) => all.iter().any(is_one),
                    None => is_sum(arg) || arg.contains('\\'),
                };
                !is_other_kind(arg) && !is_call && may_be()
            };
            let may_be = writes_numbers(call) && call.args.iter().any(looks_like_one);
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
        // What the macro does besides is for its own lines to say.
        let others = |further: bool| match further && call.made.is_some() {
            true => Use::LookInside,
            false => Use::No,
        };
        if place == Place::Elsewhere {
            return others(is_busy);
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
            (false, _) => others(is_busy || !moves(&call.name)),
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

/// Whether an argument is worked out from plain numbers alone.
fn is_sum(arg: &str) -> bool {
    let mut all = words(arg).peekable();
    all.peek().is_some() && all.all(|word| word.starts_with(|c: char| c.is_ascii_digit()))
}

/// Whether a line writes what someone says, where a backslash is part of the text.
fn is_text(name: &str) -> bool {
    [".string", ".ascii", ".asciz"].contains(&name)
}

/// Whether a command nobody knows could put someone's number in the game.
fn writes_numbers(call: &Call<'_>) -> bool {
    if is_data(&call.name) {
        // What a macro writes in one byte is as likely a command's own number.
        let is_table = call.args.iter().any(|arg| arg.starts_with("VAR_"));
        return (call.written || call.name != ".byte") && !is_table && !call.in_warp;
    }
    // `NAME = 2`, `walk_down * 2` and a table's `VAR_A, 2: Script` aren't commands.
    let first = call.args.first();
    let is_line = first.is_none_or(|a| !a.is_empty() && !a.starts_with(['=', '*']));
    let writes = call.made.is_none_or(|made| made.writes_numbers);
    !call.name.starts_with('.') && !call.is_warp() && !call.in_warp && is_line && writes
}

/// Whether the game's own command of this name moves or changes someone.
fn moves(name: &str) -> bool {
    moves_someone(name) || name == "trainerbattle"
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
    let at = if moves_someone(&call.name) { 0 } else { 2 };
    let by_place = call.args.get(at).filter(|_| moves(&call.name));
    by_place.into_iter().collect()
}
