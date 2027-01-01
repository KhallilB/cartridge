//! Finds one initializer in a C file, and the span of each value in it.

use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;

use super::c_macros::{field_name, Extra, Names, Reach};
use super::c_scan::{CSource, Token, TokenKind};
use super::edit::{indent_at, line_start, newline, Edits};
use super::problem::{line_of, unreadable};
use super::source::Source;
use super::symbols::Symbols;
use crate::sdk::{AuthoringDiagnostic, WorkspaceResult};

/// One `[KEY] = value` or `.key = value`.
#[derive(Debug, Clone)]
pub(super) struct Entry {
    pub key: Option<String>,
    pub start: usize,
    /// The number of its first token.
    first: usize,
    pub value: Range<usize>,
    /// Token numbers of the value.
    tokens: Range<usize>,
    /// In the same `#if` branch as the list, with no `#` line inside.
    plain: bool,
    conditions: usize,
}

impl Entry {
    pub fn is_plain_in(&self, list: &List) -> bool {
        self.plain && self.conditions == list.conditions
    }
}

#[derive(Debug)]
pub(super) struct List {
    pub entries: Vec<Entry>,
    /// Where the first part of each field starts that is set in parts.
    parts: BTreeMap<String, usize>,
    /// Which entries have each key.
    places: BTreeMap<String, Vec<usize>>,
    close: usize,
    conditions: usize,
    /// Where something starts that may set any key: a macro, a range of keys, an `#include`.
    unclear: Vec<usize>,
    /// Each value that sets something more, and where it starts, once that was looked up.
    extras: Vec<(usize, Extra)>,
    ends_with_comma: bool,
}

pub(super) struct Table<'s, 'a> {
    pub source: &'s CSource<'a>,
    pub list: List,
    /// What its macros stand for, when it is read to be changed.
    uses: Option<(Rc<Reach>, Names<'s>)>,
}

impl<'s, 'a> Table<'s, 'a> {
    /// The one array called `name`. Two of them, or one inside `#if`, can't be edited safely.
    pub fn find(source: &'s CSource<'a>, name: &str) -> WorkspaceResult<Self> {
        let tokens = &source.tokens;
        let (mut depth, mut found) = (0_usize, Vec::new());
        for (n, token) in tokens.iter().enumerate() {
            match token.kind {
                TokenKind::Mark(b'{') => depth += 1,
                TokenKind::Mark(b'}') => depth = depth.saturating_sub(1),
                TokenKind::Name if depth == 0 && source.str(token) == name => {
                    found.extend(opening_brace(tokens, n));
                }
                _ => {}
            }
        }
        let is_named = |t: &Token| t.kind == TokenKind::Name && source.str(t) == name;
        let refuse =
            |at: usize, why: String| vec![unreadable(source.path, line_of(source.text, at), why)];
        let &[open] = found.as_slice() else {
            let why = match found.len() {
                0 if tokens.iter().any(is_named) => {
                    format!("{name} isn't followed by a plain {{ }} list")
                }
                0 => format!("there is no list called {name}"),
                n => format!("{name} is defined {n} times"),
            };
            return Err(refuse(0, why));
        };
        let start = tokens.get(open).map_or(0, |t| t.span.start);
        if tokens.get(open).is_none_or(|t| t.conditions > 0) {
            return Err(refuse(start, format!("{name} is inside #if")));
        }
        let list = read_list(source, open)
            .ok_or_else(|| refuse(start, format!("{name} can't be followed to its end")))?;
        Ok(Self {
            source,
            list,
            uses: None,
        })
    }

    /// Like `find`, and looks up which values set more than one field.
    pub fn find_to_edit(
        folder: &'s Source<'_>,
        source: &'s CSource<'a>,
        name: &str,
    ) -> WorkspaceResult<Self> {
        let table = Self::find(source, name)?;
        let names = Names {
            symbols: folder.symbols()?,
            is_made: Box::new(|name| folder.made_names().is_ok_and(|made| made.has(name))),
        };
        let uses = Some((folder.reach(source.path)?, names));
        Ok(Self { uses, ..table })
    }

    fn extra(&self, entry: &Entry) -> Option<(usize, Extra)> {
        let (reach, names) = self.uses.as_ref()?;
        let item = self.source.tokens.get(entry.first..entry.tokens.end)?;
        let extra = reach.extra(names, self.source, item)?;
        Some((entry.value.start, extra))
    }

    /// The one entry for `key`. It may have `#if` inside, which `find_entry` checks per field.
    pub fn entry(&self, key: &str) -> WorkspaceResult<Option<&Entry>> {
        find_one(self.source, &self.list, key)
    }

    /// Like `entry`, refused when something further down may replace it.
    pub fn entry_to_edit(&self, symbols: &Symbols, key: &str) -> WorkspaceResult<Option<&Entry>> {
        let Some(found) = self.entry(key)? else {
            return Ok(None);
        };
        let below = |at: usize| at >= found.value.start;
        let named = self.list.entries.iter().filter_map(|other| {
            let name = other.key.as_deref().filter(|name| *name != key)?;
            // Another name for the same number is the same entry.
            (symbols.are_same(key, name) != Some(false)).then_some(other.start)
        });
        let unclear = self.list.unclear.iter().copied();
        let first = unclear.chain(named).filter(|at| below(*at)).min();
        let mut from_here = self.list.entries.iter().filter(|e| below(e.value.start));
        let extra = from_here.find_map(|e| Some((e.start, self.extra(e)?.1)));
        match (first, extra) {
            (Some(at), Some((more, _))) if at <= more => Err(set_again(self.source, at, key, None)),
            (_, Some((at, extra))) => Err(set_again(self.source, at, key, extra.unclear)),
            (Some(at), None) => Err(set_again(self.source, at, key, None)),
            (None, None) => Ok(Some(found)),
        }
    }

    /// Refuses a new entry whose number another one here has. Gives one that may have it.
    pub fn clash(&self, symbols: &Symbols, key: &str) -> WorkspaceResult<Option<&'a str>> {
        let mut unsure = None;
        let text = |at: usize| self.source.text.get(at..).unwrap_or_default();
        // A range from 0 gives every entry something to start from.
        let is_start = |at: usize| text(at).starts_with("[0 ");
        for other in self.list.entries.iter().filter(|e| !is_start(e.start)) {
            let Some(name) = other.key.as_deref() else {
                continue;
            };
            match symbols.are_same(key, name) {
                Some(false) => {}
                Some(true) => {
                    let why = format!("[{name}] already has the number {key} would get");
                    return Err(self.unclear(other.start, &why));
                }
                None => unsure = unsure.or(Some(other.start)),
            }
        }
        let macros = self.list.entries.iter();
        let macros = macros.filter_map(|entry| self.extra(entry).map(|(at, _)| at));
        let unclear = self.list.unclear.iter().copied().chain(macros);
        let mut unclear = unclear.filter(|at| !is_start(*at));
        let at = unsure.or_else(|| unclear.next());
        Ok(at.map(|at| text(at).lines().next().unwrap_or_default().trim_end()))
    }

    /// The `{ .field = value }` list an entry holds.
    pub fn fields(&self, entry: &Entry) -> WorkspaceResult<List> {
        let why = "this isn't a plain { .field = value } list";
        let list = self.as_written(entry);
        let mut list = list.ok_or_else(|| self.unclear(entry.value.start, why))?;
        let extras = list.entries.iter().filter_map(|entry| self.extra(entry));
        list.extras = extras.collect();
        Ok(list)
    }

    /// The same, without looking up what its macros set.
    pub fn as_written(&self, entry: &Entry) -> Option<List> {
        let first = self.source.tokens.get(entry.tokens.start)?;
        let list = (first.kind == TokenKind::Mark(b'{'))
            .then(|| read_list(self.source, entry.tokens.start))??;
        (list.close.checked_add(1) == Some(entry.tokens.end)).then_some(list)
    }

    pub fn unclear(&self, at: usize, why: &str) -> Vec<AuthoringDiagnostic> {
        let line = line_of(self.source.text, at);
        vec![unreadable(self.source.path, line, why)]
    }

    pub fn text(&self, entry: &Entry) -> &'a str {
        self.source
            .text
            .get(entry.value.clone())
            .unwrap_or_default()
    }

    pub fn value_tokens(&self, entry: &Entry) -> &'s [Token] {
        self.source
            .tokens
            .get(entry.tokens.clone())
            .unwrap_or_default()
    }

    pub fn append(&self, edits: &mut Edits, item: &str) -> WorkspaceResult<()> {
        append(self.source, &self.list, edits, item)
    }
}

/// The entry for `key`, refused when it depends on `#if` or something below may replace it.
pub(super) fn find_entry<'l>(
    source: &CSource<'_>,
    list: &'l List,
    key: &str,
) -> WorkspaceResult<Option<&'l Entry>> {
    if let Some(part) = list.parts.get(key).copied() {
        let found = find_one(source, list, key)?;
        // One set whole before its parts is told about like any other that is set again.
        if found.is_none_or(|whole| whole.start > part) {
            let why = format!("{key} is set in parts");
            let line = line_of(source.text, part);
            return Err(vec![unreadable(source.path, line, why)]);
        }
        return Err(set_again(source, part, key, None));
    }
    let found = find_one(source, list, key)?;
    match found.filter(|entry| !entry.plain) {
        Some(entry) => {
            let item = source.tokens.get(entry.tokens.clone()).into_iter();
            let word = item.flatten().find_map(|t| Some(source.directive(t)?.0));
            match word.filter(|word| !word.starts_with("if")) {
                Some(word) => {
                    let why = format!("{key} has a #{word} line inside");
                    let line = line_of(source.text, entry.value.start);
                    Err(vec![unreadable(source.path, line, why)])
                }
                None => Err(conditional(source, entry, key)),
            }
        }
        None => {
            found.map_or(Ok(()), |entry| set_last(source, list, entry, key))?;
            Ok(found)
        }
    }
}

/// C keeps the last value a key is given, so only what comes after the entry matters.
fn set_last(source: &CSource<'_>, list: &List, entry: &Entry, key: &str) -> WorkspaceResult<()> {
    let below = |at: usize| at >= entry.value.start;
    let own = |at: usize| entry.value.contains(&at);
    let macros = list.extras.iter();
    // Writing over the entry's own macro would lose everything else it sets.
    let macros = macros.filter(|(at, extra)| own(*at) || (below(*at) && extra.may_set(key)));
    let unclear = list.unclear.iter().copied().filter(|at| below(*at));
    let macros = macros.map(|(at, extra)| (*at, extra.unclear.clone()));
    let first = unclear.map(|at| (at, None)).chain(macros);
    match first.min_by_key(|(at, _)| *at) {
        Some((at, why)) if own(at) => {
            let why = why.unwrap_or_else(|| format!("may set more than {key}"));
            let why = format!("the value of {key} {why}");
            Err(vec![unreadable(source.path, line_of(source.text, at), why)])
        }
        Some((at, why)) => Err(set_again(source, at, key, why)),
        None => Ok(()),
    }
}

fn set_again(
    source: &CSource<'_>,
    at: usize,
    key: &str,
    why: Option<String>,
) -> Vec<AuthoringDiagnostic> {
    let line = line_of(source.text, at);
    let what = source.text.get(at..).and_then(|rest| rest.lines().next());
    let what = what.unwrap_or_default().trim_end();
    let why = match why {
        Some(why) => format!(
            "{} {why}. It may set {key} again",
            what.trim_end_matches(',')
        ),
        None => format!("{what} may set {key} again"),
    };
    vec![unreadable(source.path, line, why)]
}

fn conditional(source: &CSource<'_>, entry: &Entry, key: &str) -> Vec<AuthoringDiagnostic> {
    let line = line_of(source.text, entry.value.start);
    vec![unreadable(
        source.path,
        line,
        format!("{key} depends on #if"),
    )]
}

fn find_one<'l>(
    source: &CSource<'_>,
    list: &'l List,
    key: &str,
) -> WorkspaceResult<Option<&'l Entry>> {
    let places = list.places.get(key).map_or(&[][..], Vec::as_slice);
    let Some(entry) = places.first().and_then(|n| list.entries.get(*n)) else {
        return Ok(None);
    };
    if places.len() > 1 {
        let line = line_of(source.text, entry.value.start);
        let why = format!("{key} is set more than once");
        return Err(vec![unreadable(source.path, line, why)]);
    }
    if entry.conditions != list.conditions {
        return Err(conditional(source, entry, key));
    }
    Ok(Some(entry))
}

/// Adds an item at the end of a list, on a line of its own when the list uses lines.
pub(super) fn append(
    source: &CSource<'_>,
    list: &List,
    edits: &mut Edits,
    item: &str,
) -> WorkspaceResult<()> {
    let text = source.text;
    let close = source
        .tokens
        .get(list.close)
        .map_or(text.len(), |t| t.span.start);
    let line = line_of(text, close);
    let tail = source.tokens.get(..list.close).and_then(|t| t.last());
    let last = list.entries.last();
    let word = tail.and_then(|t| source.directive(t)).map(|(word, _)| word);
    let is_if = |word: &str| ["if", "el", "endif"].iter().any(|w| word.starts_with(w));
    if let Some(word) = word.filter(|word| !is_if(word)) {
        let why = format!("this list ends with a #{word} line");
        return Err(vec![unreadable(source.path, line, why)]);
    }
    if word.is_some() || last.is_some_and(|e| e.conditions != list.conditions) {
        let why = "this list ends inside #if";
        return Err(vec![unreadable(source.path, line, why)]);
    }
    // What it stands for may end with a comma, or set the same key again.
    let is_plain = |at: usize| {
        let item = text.get(at..).unwrap_or_default();
        item.starts_with(['.', '{'])
    };
    if item.starts_with(['[', '.']) && last.is_some_and(|e| e.key.is_none() && !is_plain(e.start)) {
        let why = "this list ends in an item without a name, which may be a macro";
        return Err(vec![unreadable(source.path, line, why)]);
    }
    let (Some(last), Some(tail)) = (last, tail) else {
        edits.insert(close, format!(" {item} "));
        return Ok(());
    };
    if !list.ends_with_comma {
        edits.insert(last.value.end, ",");
    }
    let close_line = line_start(text, close);
    let own_line = close_line > tail.span.start
        && text
            .get(close_line..close)
            .is_some_and(|gap| gap.trim().is_empty());
    if own_line {
        let (indent, nl) = (indent_at(text, last.start), newline(text));
        let item = item.replace('\n', &format!("{nl}{indent}"));
        edits.insert(close_line, format!("{indent}{item},{nl}"));
    } else {
        edits.insert(tail.span.end, format!(" {item}"));
    }
    Ok(())
}

/// A whole `... name ... ;` statement outside any braces, found by the name it declares.
pub(super) fn statement(
    source: &CSource<'_>,
    name: &str,
    defines: bool,
) -> WorkspaceResult<Range<usize>> {
    let (mut depth, mut start, mut named, mut assigned) = (0_usize, 0, None, false);
    let mut in_function = false;
    // A `#` line came between the start of the statement and its name.
    let mut cut = false;
    let mut found = Vec::new();
    for (n, token) in source.tokens.iter().enumerate() {
        match token.kind {
            TokenKind::Directive if depth == 0 && named.is_none() => {
                // Only a macro's call can be whole without a `;`.
                let before = source.tokens.get(start..n).and_then(|t| t.last());
                cut |= before.is_some_and(|t| t.kind != TokenKind::Mark(b')'));
                start = n + 1;
            }
            TokenKind::Mark(b'{') => {
                if depth == 0 {
                    in_function = opens_function(source, n);
                }
                depth += 1;
            }
            TokenKind::Mark(b'}') => {
                depth = depth.saturating_sub(1);
                // A function ends here, with no `;`.
                if depth == 0 && std::mem::take(&mut in_function) {
                    (start, named, assigned, cut) = (n + 1, None, false, false);
                }
            }
            TokenKind::Mark(b'=') if depth == 0 => assigned = true,
            TokenKind::Name if depth == 0 && !assigned && source.str(token) == name => {
                named = Some((token.conditions, cut));
            }
            TokenKind::Mark(b';') if depth == 0 => {
                let whole = named.filter(|_| assigned == defines);
                found.extend(whole.map(|(depth, cut)| {
                    let why = match depth.max(token.conditions) {
                        0 if cut => Some("can't be changed, as a # line goes through it"),
                        0 => None,
                        _ => Some("depends on #if"),
                    };
                    (start, token.span.start, why)
                }));
                (start, named, assigned, cut) = (n + 1, None, false, false);
            }
            _ => {}
        }
    }
    let (at, why) = match found.as_slice() {
        [(first, end, None)] => {
            let first = source.tokens.get(*first).map_or(*end, |t| t.span.start);
            return Ok(first..end + 1);
        }
        [(_, end, Some(why))] => (*end, format!("{name} {why}")),
        [] => (0, format!("{name} isn't here")),
        all => (0, format!("{name} is here {} times", all.len())),
    };
    Err(vec![unreadable(source.path, line_of(source.text, at), why)])
}

/// The brace follows `name(...)`, and isn't that of a `struct __attribute__((packed)) {`.
fn opens_function(source: &CSource<'_>, brace: usize) -> bool {
    let before = source.tokens.get(..brace).unwrap_or_default();
    let mut depth = 0_usize;
    let open = before.iter().rposition(|t| {
        match t.kind {
            TokenKind::Mark(b')') => depth += 1,
            TokenKind::Mark(b'(') => depth = depth.saturating_sub(1),
            // No function's brackets hold one of these.
            TokenKind::Mark(b';' | b'}') => return true,
            _ => {}
        }
        depth == 0
    });
    // Without a `)` right before the brace, this stops at once on some other token.
    let head = open.filter(|at| {
        before
            .get(*at)
            .is_some_and(|t| t.kind == TokenKind::Mark(b'('))
    });
    let mut head = before
        .get(..head.unwrap_or(0))
        .unwrap_or_default()
        .iter()
        .rev();
    let is_named = head.next().is_some_and(|t| t.kind == TokenKind::Name);
    let of_type = |t: &Token| matches!(source.str(t), "struct" | "union" | "enum");
    is_named && !head.next().is_some_and(of_type)
}

/// Follows `name[...] = {`, and gives the brace's token number.
fn opening_brace(tokens: &[Token], name: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (n, token) in tokens.iter().enumerate().skip(name + 1) {
        match token.kind {
            TokenKind::Mark(b'[') => depth += 1,
            TokenKind::Mark(b']') => depth = depth.checked_sub(1)?,
            // `__attribute__((aligned(4)))`, or a macro for it.
            TokenKind::Name => {}
            TokenKind::Mark(b'(') => depth += 1,
            TokenKind::Mark(b')') => depth = depth.checked_sub(1)?,
            _ if depth > 0 => {}
            TokenKind::Mark(b'=') => {
                let next = tokens.get(n + 1)?;
                return (next.kind == TokenKind::Mark(b'{')).then_some(n + 1);
            }
            _ => return None,
        }
    }
    None
}

fn read_list(source: &CSource<'_>, open: usize) -> Option<List> {
    let tokens = &source.tokens;
    let conditions = tokens.get(open)?.conditions;
    let (mut entries, mut unclear) = (Vec::new(), Vec::new());
    let mut places = BTreeMap::<String, Vec<usize>>::new();
    let mut parts = BTreeMap::new();
    let mut at = open.checked_add(1)?;
    loop {
        // `#` lines between entries belong to neither.
        while let Some(line) = tokens.get(at).filter(|t| t.kind == TokenKind::Directive) {
            let word = source.directive(line).map_or("", |(word, _)| word);
            unclear.extend((word == "include").then_some(line.span.start));
            at += 1;
        }
        if tokens.get(at)?.kind == TokenKind::Mark(b'}') {
            let before = tokens.get(at.checked_sub(1)?)?.kind;
            return (tokens.get(at)?.conditions == conditions).then_some(List {
                ends_with_comma: before == TokenKind::Mark(b',') || entries.is_empty(),
                entries,
                places,
                parts,
                close: at,
                conditions,
                unclear,
                extras: Vec::new(),
            });
        }
        let end = end_of_value(tokens, at)?;
        let (key, part_of, value) = read_key(source, at, end);
        let part = tokens.get(at..end)?;
        let depth = tokens.get(at)?.conditions;
        let is_clear = key.as_ref().is_some_and(|key| !key.contains(". ."));
        let whole = (!is_clear && part_of.is_none()).then_some(at);
        let unsure = whole.or_else(|| Some(value + second_word(tokens.get(value..end)?)?));
        unclear.extend(unsure.and_then(|n| tokens.get(n)).map(|t| t.span.start));
        if let Some(key) = &key {
            places.entry(key.clone()).or_default().push(entries.len());
        }
        if let Some(field) = part_of {
            parts.entry(field).or_insert(tokens.get(at)?.span.start);
        }
        entries.push(Entry {
            key,
            start: tokens.get(at)?.span.start,
            first: at,
            value: tokens.get(value)?.span.start..tokens.get(end.checked_sub(1)?)?.span.end,
            tokens: value..end,
            plain: part.iter().all(|t| t.kind != TokenKind::Directive),
            conditions: depth,
        });
        at = end;
        if tokens.get(at)?.kind == TokenKind::Mark(b',') {
            at += 1;
        }
    }
}

/// The number of the `,` or `}` that ends the value starting at `at`.
fn end_of_value(tokens: &[Token], at: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (n, token) in tokens.iter().enumerate().skip(at) {
        let TokenKind::Mark(mark) = token.kind else {
            continue;
        };
        match mark {
            b',' | b'}' if depth == 0 => return (n > at).then_some(n),
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.checked_sub(1)?,
            b';' => return None,
            _ => {}
        }
    }
    None
}

/// A word straight after a whole value, such as a macro that starts with its own comma.
fn second_word(value: &[Token]) -> Option<usize> {
    let is_cast = value.first()?.kind == TokenKind::Mark(b'(');
    let mut depth = 0_usize;
    for (n, token) in value.iter().enumerate() {
        let before = n.checked_sub(1).and_then(|n| value.get(n)).map(|t| t.kind);
        match token.kind {
            TokenKind::Mark(b'(' | b'[' | b'{') => depth += 1,
            TokenKind::Mark(b')' | b']' | b'}') => depth = depth.saturating_sub(1),
            TokenKind::Name if depth == 0 => match before {
                None | Some(TokenKind::Directive) => {}
                Some(TokenKind::Mark(b')')) if is_cast => {}
                Some(TokenKind::Mark(mark)) if !matches!(mark, b')' | b']' | b'}') => {}
                Some(_) => return Some(n),
            },
            _ => {}
        }
    }
    None
}

/// An entry's key or the field it sets a part of, and where its value starts. An unusual one
/// has neither, so nothing edits it.
fn read_key(
    source: &CSource<'_>,
    at: usize,
    end: usize,
) -> (Option<String>, Option<String>, usize) {
    let part = source.tokens.get(at..end).unwrap_or_default();
    let is = |n: usize, mark: u8| part.get(n).is_some_and(|t| t.kind == TokenKind::Mark(mark));
    let key_end = if is(0, b'[') {
        part.iter().position(|t| t.kind == TokenKind::Mark(b']'))
    } else if is(0, b'.') {
        Some(1)
    } else {
        None
    };
    let Some(key_end) = key_end.filter(|&n| is(n + 1, b'=') && n + 2 < part.len()) else {
        let (field, equals) = field_name(source, part).unwrap_or_default();
        let is_part = equals > 0 && equals + 1 < part.len();
        let at = if is_part { at + equals + 1 } else { at };
        return (None, is_part.then(|| field.into()), at);
    };
    let key_tokens = if is(0, b'[') { 1..key_end } else { 1..2 };
    let key = part.get(key_tokens).unwrap_or_default();
    let words: Vec<_> = key.iter().map(|t| source.str(t)).collect();
    (Some(words.join(" ")), None, at + key_end + 2)
}

#[cfg(test)]
#[path = "c_table_tests.rs"]
mod tests;
