//! The older games' separate tables of move numbers, names, descriptions and animations.

use std::collections::{BTreeMap, BTreeSet};

use super::battle_anims::{table, Anims, Row};
use super::c_scan::{CSource, TokenKind};
use super::c_table::{statement, Table};
use super::c_uses;
use super::c_value;
use super::edit::{line_start, newline, Edits};
use super::moves::{number_unknown, text_call, text_function, Change, Checked, Kind, Patches};
use super::numbers::Numbers;
use super::problem::{keep, line_of, problem, unreadable, Details};
use super::source::{scan, Source};
use super::symbols::Symbols;
use super::text::decode;
use super::values::cannot_place;
use crate::sdk::*;

pub(super) const STATS: &str = "src/data/battle_moves.h";
const NAMES: &str = "src/data/text/move_names.h";
/// Emerald's place for descriptions, then FireRed's.
const DESCRIPTIONS: &[&str] = &[
    "src/data/text/move_descriptions.h",
    "src/move_descriptions.c",
];
const POINTERS: &str = "gMoveDescriptionPointers";
/// How many descriptions are tried to find one a new one can be written like.
const MOST_TRIED: usize = 20;
/// What a species learns stores the move in 9 bits.
const MOST_MOVES: i64 = 0x1FF;

pub(super) fn names(source: &Source<'_>) -> WorkspaceResult<BTreeMap<String, String>> {
    let text = source.read(NAMES)?;
    let c = scan(NAMES, &text)?;
    let table = Table::find(&c, "gMoveNames")?;
    let named = |e: &super::c_table::Entry| Some((e.key.clone()?, decode(table.text(e))));
    Ok(table.list.entries.iter().filter_map(named).collect())
}

/// What these tables say about each move; a part that can't be followed is left out.
pub(super) fn read(
    source: &Source<'_>,
    ids: &[&str],
) -> WorkspaceResult<BTreeMap<String, BTreeMap<String, FieldValue>>> {
    let mut names = names(source)?;
    let (path, text) = descriptions(source)?;
    let c = scan(path, &text)?;
    let pointers = Table::find(&c, POINTERS)?;
    let less = counts_from_one(&pointers);
    let anims = Anims::load(source)?;
    let count = one_number(source, super::moves::COUNT);
    let rows = count.and_then(|count| counted(&anims, count));
    let rows = rows.unwrap_or_default();
    let mut all = BTreeMap::new();
    for id in ids {
        let description = || {
            let entry = pointers.entry(&key(less, id)).ok()??;
            own_text(&c, pointers.text(entry)).ok()
        };
        let number = source.symbols()?.number(id);
        let row = number.and_then(|n| rows.get(usize::try_from(n).ok()?));
        let fields = [
            ("name", names.remove(*id).map(FieldValue::Text)),
            (
                "description",
                description().map(|t| FieldValue::Text(decode(t.raw))),
            ),
            (
                "animation",
                row.map(|row| FieldValue::EntityRef(row.label.clone())),
            ),
        ];
        let known = fields
            .into_iter()
            .filter_map(|(name, value)| Some((name.to_string(), value?)));
        all.insert(id.to_string(), known.collect());
    }
    Ok(all)
}

fn descriptions(source: &Source<'_>) -> WorkspaceResult<(&'static str, String)> {
    let here = DESCRIPTIONS.iter().find(|path| source.files.exists(path));
    let path = here.or(DESCRIPTIONS.first()).copied().unwrap_or_default();
    Ok((path, source.read(path)?))
}

/// These pointers start at move 1, so a folder may index them by `MOVE_X - 1`.
fn counts_from_one(pointers: &Table<'_, '_>) -> bool {
    let mut keys = pointers
        .list
        .entries
        .iter()
        .filter_map(|e| e.key.as_deref());
    keys.any(|key| key.ends_with(" - 1"))
}

fn key(from_one: bool, id: &str) -> String {
    match from_one {
        true => format!("{id} - 1"),
        false => id.into(),
    }
}

struct OwnText<'a> {
    raw: &'a str,
    span: std::ops::Range<usize>,
    function: &'a str,
    /// Everything before the name, such as `static const u8 `.
    declares: &'a str,
}

/// The `const u8 name[] = _("...");` that defines a description.
fn own_text<'a>(c: &CSource<'a>, name: &str) -> WorkspaceResult<OwnText<'a>> {
    let span = statement(c, name, true)?;
    let inside: Vec<_> = c
        .tokens
        .iter()
        .filter(|t| span.contains(&t.span.start))
        .cloned()
        .collect();
    let assign = inside.iter().position(|t| t.kind == TokenKind::Mark(b'='));
    let value = assign
        .and_then(|at| inside.get(at + 1..inside.len().checked_sub(1)?))
        .unwrap_or_default();
    let found = || {
        let function = text_function(c, value)?;
        let at = value.first()?.span.start..value.last()?.span.end;
        let named = inside.iter().find(|t| c.str(t) == name)?;
        Some(OwnText {
            raw: c.text.get(at.clone())?,
            span: at,
            function,
            declares: c.text.get(span.start..named.span.start)?,
        })
    };
    found().ok_or_else(|| {
        let line = line_of(c.text, span.start);
        vec![unreadable(
            c.path,
            line,
            format!("{name} isn't just text in quotes"),
        )]
    })
}

pub(super) fn update(
    source: &Source<'_>,
    anims: &Anims,
    id: &str,
    changes: &[Change],
    patches: &mut Patches,
    problems: &mut Vec<AuthoringDiagnostic>,
) {
    for (field, value) in changes {
        let done = match (field.kind, value) {
            (Kind::Name, Checked::Text(name)) => rename(source, id, name, patches),
            (Kind::Description, Checked::Text(text)) => describe(source, id, text, patches),
            (Kind::Animation, Checked::Code(label)) => {
                animation(source, anims, id).and_then(|row| {
                    let mut edits = Edits::default();
                    edits.replace(row.span, label.as_str());
                    patches.add(&anims.file.path, &anims.file.text, edits)
                })
            }
            _ => Err(cannot_place(STATS)),
        };
        keep(problems, done);
    }
}

pub(super) fn create(
    source: &Source<'_>,
    anims: &Anims,
    (id, number, symbols): (&str, i64, &Symbols),
    values: &[Change],
    patches: &mut Patches,
    problems: &mut Vec<AuthoringDiagnostic>,
) {
    if number > MOST_MOVES {
        let message = format!(
            "Move {number} doesn't fit in the 9 bits these games use for what a species learns."
        );
        let full = problem(
            "NO_MOVE_NUMBERS_LEFT",
            Some("/id"),
            message,
            "Change a move already here instead.",
        );
        problems.push(full.with("max", MOST_MOVES));
        return;
    }
    for (field, value) in values {
        let done = match (field.kind, value) {
            (Kind::Name, Checked::Text(name)) => {
                add_name(source, (id, number, symbols), name, patches)
            }
            (Kind::Description, Checked::Text(text)) => {
                add_description(source, (id, number, symbols), text, patches)
            }
            (Kind::Animation, Checked::Code(label)) => add_animation(anims, label, number, patches),
            _ => Err(cannot_place(STATS)),
        };
        keep(problems, done);
    }
}

fn rename(source: &Source<'_>, id: &str, name: &str, patches: &mut Patches) -> WorkspaceResult<()> {
    let text = source.read(NAMES)?;
    let c = scan(NAMES, &text)?;
    let names = Table::find_to_edit(source, &c, "gMoveNames")?;
    let entry = names
        .entry_to_edit(source.symbols()?, id)?
        .ok_or_else(|| names.unclear(0, &format!("{id} has no name here")))?;
    let function = text_function(&c, names.value_tokens(entry))
        .ok_or_else(|| names.unclear(entry.start, "this name isn't just text in quotes"))?;
    let mut edits = Edits::default();
    edits.replace(entry.value.clone(), text_call(function, name, false));
    patches.add(NAMES, &text, edits)
}

fn add_name(
    source: &Source<'_>,
    (id, number, symbols): (&str, i64, &Symbols),
    name: &str,
    patches: &mut Patches,
) -> WorkspaceResult<()> {
    let text = source.read(NAMES)?;
    let c = scan(NAMES, &text)?;
    let names = Table::find_to_edit(source, &c, "gMoveNames")?;
    if let Some(other) = names.clash(symbols, id)? {
        source.note(number_unknown(other, number));
    }
    let mut edits = Edits::default();
    names.append(
        &mut edits,
        &format!("[{id}] = {}", text_call("_", name, false)),
    )?;
    patches.add(NAMES, &text, edits)
}

fn describe(
    source: &Source<'_>,
    id: &str,
    new: &str,
    patches: &mut Patches,
) -> WorkspaceResult<()> {
    let (path, text) = descriptions(source)?;
    let c = scan(path, &text)?;
    let pointers = Table::find_to_edit(source, &c, POINTERS)?;
    let entry = pointers
        .entry_to_edit(source.symbols()?, &key(counts_from_one(&pointers), id))?
        .ok_or_else(|| pointers.unclear(0, &format!("{id} has no description here")))?;
    let name = c_value::name(&c, pointers.value_tokens(entry))
        .ok_or_else(|| pointers.unclear(entry.start, "this description isn't one plain name"))?;
    let mut edits = Edits::default();
    // Its name appears once where it is defined and once for each move that uses it.
    let named = c.tokens.iter().flat_map(|t| c.names_in(t));
    let (texts, names) = (source.texts()?, [name].into());
    let users = c_uses::find(texts, &names);
    let only_here =
        users.iter().all(|user| user == path) && c_uses::in_scripts(texts, &names).is_none();
    for note in c_uses::unseen(source, &names)? {
        source.note(note);
    }
    if only_here && named.filter(|n| *n == name).count() == 2 {
        let old = own_text(&c, name)?;
        let call = text_call(old.function, new, old.raw.contains('\n'));
        edits.replace(old.span, call.replace('\n', newline(&text)));
    } else {
        let own = define(source, (&c, &pointers), id, new, &mut edits)?;
        edits.replace(entry.value.clone(), own);
    }
    patches.add(path, &text, edits)
}

fn add_description(
    source: &Source<'_>,
    (id, number, symbols): (&str, i64, &Symbols),
    new: &str,
    patches: &mut Patches,
) -> WorkspaceResult<()> {
    let (path, text) = descriptions(source)?;
    let c = scan(path, &text)?;
    let pointers = Table::find_to_edit(source, &c, POINTERS)?;
    let key = key(counts_from_one(&pointers), id);
    if let Some(other) = pointers.clash(symbols, &key)? {
        source.note(number_unknown(other, number));
    }
    let mut edits = Edits::default();
    let own = define(source, (&c, &pointers), id, new, &mut edits)?;
    pointers.append(&mut edits, &format!("[{key}] = {own}"))?;
    patches.add(path, &text, edits)
}

/// Adds a description after the last one, named and declared like it, and gives its name.
fn define(
    source: &Source<'_>,
    (c, pointers): (&CSource<'_>, &Table<'_, '_>),
    id: &str,
    new: &str,
    edits: &mut Edits,
) -> WorkspaceResult<String> {
    let entries = &pointers.list.entries;
    let used: BTreeSet<_> = entries.iter().map(|entry| pointers.text(entry)).collect();
    let list = entries.first().map_or(0, |entry| entry.start);
    let above = c.tokens.iter().rev().filter(|t| t.span.start < list);
    let (mut seen, mut last) = (BTreeSet::new(), None);
    let names = above.map(|t| c.str(t));
    for name in names
        .filter(|name| used.contains(name) && seen.insert(*name))
        .take(MOST_TRIED)
    {
        let found = own_text(c, name).map(|text| (name, text));
        let is_plain = found.is_ok();
        // The last one's reason is the one to give.
        if is_plain || last.is_none() {
            last = Some(found);
        }
        if is_plain {
            break;
        }
    }
    let none = || Err(pointers.unclear(0, "no description in this list is defined above it"));
    let (like, text) = last.unwrap_or_else(none)?;
    let title = super::sprites::title_case(id.strip_prefix("MOVE_").unwrap_or(id));
    let name = if like.starts_with("gMoveDescription_") {
        format!("gMoveDescription_{title}")
    } else {
        format!("s{title}Description")
    };
    if let Some((_, path)) = c_uses::first_taken(source, &[name.as_str()].into())? {
        return Err(pointers.unclear(0, &format!("{name} is already in {path}")));
    }
    let nl = newline(c.text);
    let call = text_call(text.function, new, true);
    let add = format!("\n\n{}{name}[] = {call};", text.declares).replace('\n', nl);
    // Straight after the last one's `;`.
    let end = statement(c, like, true)?.end;
    edits.insert(end, add);
    Ok(name)
}

fn animation(source: &Source<'_>, anims: &Anims, id: &str) -> WorkspaceResult<Row> {
    let number = one_number(source, id)?;
    let rows = counted(anims, one_number(source, super::moves::COUNT)?)?;
    let row = rows.into_iter().nth(number);
    row.ok_or_else(|| {
        vec![unreadable(
            &anims.file.path,
            1,
            format!("{id} has no place in the list of animations"),
        )]
    })
}

/// The number a name has in every build.
fn one_number(source: &Source<'_>, name: &str) -> WorkspaceResult<usize> {
    let numbers = source.symbols()?.numbers(name);
    let only = numbers.as_ref().and_then(Numbers::only);
    only.and_then(|n| usize::try_from(n).ok()).ok_or_else(|| {
        let why = match numbers {
            Some(_) => "isn't one number in every build",
            None => "can't be worked out",
        };
        vec![unreadable(
            super::moves::NUMBERS,
            1,
            format!("{name} {why}"),
        )]
    })
}

/// The list goes by position, so its length must agree with the number of moves.
fn counted(anims: &Anims, moves: usize) -> WorkspaceResult<Vec<Row>> {
    let rows = table(&anims.file)?;
    let has_guard = rows.last().is_some_and(|row| row.label.ends_with("COUNT"));
    let listed = rows.len() - usize::from(has_guard);
    if moves == listed {
        return Ok(rows);
    }
    let why = "the list of animations isn't as long as the list of moves";
    Err(vec![unreadable(&anims.file.path, 1, why)])
}

fn add_animation(
    anims: &Anims,
    label: &str,
    number: i64,
    patches: &mut Patches,
) -> WorkspaceResult<()> {
    let file = &anims.file;
    let number = usize::try_from(number).unwrap_or(usize::MAX);
    let rows = counted(anims, number)?;
    let before = rows.get(number.wrapping_sub(1));
    let before = before.ok_or_else(|| cannot_place(&file.path))?;
    let start = line_start(&file.text, before.span.start);
    let lead = file.text.get(start..before.span.start).unwrap_or_default();
    let next = file
        .text
        .get(before.span.end..)
        .unwrap_or_default()
        .find('\n');
    let next = next.ok_or_else(|| cannot_place(&file.path))?;
    let mut edits = Edits::default();
    edits.insert(
        before.span.end + next + 1,
        format!("{lead}{label}{}", newline(&file.text)),
    );
    patches.add(&file.path, &file.text, edits)
}
