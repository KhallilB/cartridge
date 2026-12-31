//! What a script already in a file holds, and which of its parts nothing else uses.

use std::collections::{BTreeMap, BTreeSet};

use super::commands::statements;
use super::labels::{conditions, first_word, mask, mask_asm, mask_uses, Block, ScriptFile};
use super::macros::{puts_something, Macros};
use super::problem::{problem, Details};
use super::script_write::label_in_use;
use crate::sdk::AuthoringDiagnostic;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Commands,
    Text,
    Movement,
}

/// The words this folder's scripts are made of.
pub(super) struct Words<'a> {
    pub commands: &'a Macros,
    pub movements: &'a BTreeSet<String>,
}

/// Labels of the script `id` in its own file, without any that something else uses.
pub(super) fn own_parts(
    files: &[ScriptFile],
    home: &ScriptFile,
    id: &str,
    run_ons: &RunOns<'_>,
    used_elsewhere: impl Fn(&str) -> bool,
) -> BTreeSet<String> {
    let labels = home.blocks.iter().map(|b| b.label.as_str());
    let mut own: BTreeSet<&str> = labels.filter(|l| is_part(l, id)).collect();
    let mut users: BTreeMap<&str, BTreeSet<Option<&str>>> = BTreeMap::new();
    for file in files {
        let at_home = file.path == home.path;
        for (at, word) in words(&mask_uses(&file.text)) {
            let Some(label) = own.get(word) else { continue };
            let block = file.blocks.iter().find(|b| b.span.contains(&at));
            let user = block.filter(|_| at_home).map(|b| b.label.as_str());
            users.entry(label).or_default().insert(user);
        }
    }
    for (above, below) in run_ons.into.iter().copied() {
        users.entry(below).or_default().insert(Some(above));
    }
    loop {
        let shared = own.iter().copied().find(|label| {
            let mut by = users.get(label).into_iter().flatten();
            *label != id
                && (used_elsewhere(label) || by.any(|u| u.is_none_or(|u| !own.contains(u))))
        });
        match shared {
            Some(label) => own.remove(label),
            None => return own.into_iter().map(String::from).collect(),
        };
    }
}

fn is_part(label: &str, id: &str) -> bool {
    label
        .strip_prefix(id)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('_'))
}

fn masked(file: &ScriptFile) -> String {
    if file.path.ends_with(".pory") {
        mask(&file.text, &["//", "#"])
    } else {
        mask_asm(&file.text)
    }
}

/// Each word and where it starts.
pub(super) fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let gap = |c: char| !c.is_ascii_alphanumeric() && c != '_';
    let mut at = 0;
    text.split_inclusive(gap).map(move |piece| {
        let start = at;
        at += piece.len();
        (start, piece.trim_end_matches(gap))
    })
}

pub(super) fn body<'a>(masked: &'a str, block: &Block) -> &'a str {
    let text = masked.get(block.span.clone()).unwrap_or_default();
    let rest = text.split_once(':').map_or("", |(_, rest)| rest);
    rest.strip_prefix(':').unwrap_or(rest)
}

/// How many blocks inside `#if` one block is followed past.
const MOST_SKIPPED: usize = 200;

/// Where scripts that don't end go on to.
pub(super) struct RunOns<'f> {
    /// Each such block, with each one it can go on into.
    pub into: Vec<(&'f str, &'f str)>,
    /// The blocks that can go on past the end of the file.
    pub off_the_end: Vec<&'f str>,
    /// More on each block above that isn't in the file being changed.
    pub others: BTreeMap<&'f str, Above>,
}

/// A block of another file, or a file nothing can be read from.
pub(super) struct Above {
    pub name: String,
    pub file: String,
    pub sure: bool,
    /// The file itself can't be read, so `name` is its path.
    pub missing: bool,
}

impl RunOns<'_> {
    /// "Label runs on", as surely as that is known.
    pub fn say(&self, above: &str) -> String {
        match self.others.get(above) {
            None => format!("{above} runs on"),
            Some(other) if other.sure => format!("{} runs on", other.name),
            Some(other) => format!("{} may run on", other.name),
        }
    }

    /// A refusal or a warning about the block `above`, which is in `home` unless said otherwise.
    pub fn problem(&self, home: &str, above: &str, rest: &str) -> AuthoringDiagnostic {
        let message = format!("{} {rest}", self.say(above));
        let other = self.others.get(above);
        let file = other.map_or(home, |o| o.file.as_str());
        if other.is_some_and(|o| o.missing) {
            let fix = format!("Restore {file} first.");
            return problem("SCRIPT_RUNS_ON", Some("/id"), message, fix).with("file", file);
        }
        let fix = format!("Give {above} an ending of its own.");
        problem("SCRIPT_RUNS_ON", Some("/id"), message, fix)
            .with("label", above)
            .with("file", file)
    }
}

pub(super) fn run_ons<'f>(file: &'f ScriptFile, commands: &Macros) -> RunOns<'f> {
    let text = mask_uses(&file.text);
    let commands = commands.with(&text);
    let pory = file.path.ends_with(".pory");
    let (mut at, mut depth) = (0, 0);
    let mut depths = Vec::with_capacity(file.blocks.len());
    for block in &file.blocks {
        // Poryscript's own comments start with `#` too.
        depth += conditions(
            text.get(at..block.span.start)
                .filter(|_| !pory)
                .unwrap_or(""),
        );
        at = block.span.start;
        depths.push(depth);
    }
    let blocks: Vec<_> = file.blocks.iter().zip(depths).collect();
    let mut found = RunOns {
        into: Vec::new(),
        off_the_end: Vec::new(),
        others: BTreeMap::new(),
    };
    for (n, (block, depth)) in blocks.iter().enumerate() {
        // Poryscript ends its own blocks, but not those in a `raw` section.
        let raw = || first_word(text.get(block.span.clone()).unwrap_or_default());
        if (pory && !raw().1.starts_with(':')) || ends(body(&text, block), &commands) {
            continue;
        }
        let below = blocks.get(n + 1..).unwrap_or_default();
        // A build without what an `#if` holds goes on to what comes after it.
        let last = below.iter().position(|(_, inside)| inside <= depth);
        let into = below.get(..last.map_or(below.len(), |last| last + 1));
        let into = into.unwrap_or_default().iter().take(MOST_SKIPPED);
        found
            .into
            .extend(into.map(|(b, _)| (block.label.as_str(), b.label.as_str())));
        if last.is_none() {
            found.off_the_end.push(&block.label);
        }
    }
    found
}

/// Why a block already in the file can't be replaced, when it isn't the script's own.
pub(super) fn not_owned(
    file: &ScriptFile,
    label: &str,
    owned: &BTreeSet<String>,
    run_ons: &RunOns<'_>,
) -> AuthoringDiagnostic {
    let mut above = run_ons.into.iter().filter(|(_, into)| *into == label);
    let Some((above, _)) = above.find(|(above, _)| !owned.contains(*above)) else {
        return label_in_use(label, &file.path);
    };
    let rest = format!("into {label}, so replacing it would change both.");
    run_ons.problem(&file.path, above, &rest)
}

/// Whether the game stops at the end of these lines, or never runs them because they are data.
fn ends(body: &str, commands: &Macros) -> bool {
    let (mut depth, mut words) = (0, Vec::new());
    for line in body.lines() {
        depth += conditions(line);
        let found = statements(line).map(first_word).filter(puts_something);
        words.extend(found.map(|(word, _)| (word, depth)));
    }
    let (Some((first, _)), Some((last, depth))) = (words.first(), words.last()) else {
        return false;
    };
    let is_data = || {
        let mut words = words.iter();
        !first.starts_with(".if") && words.all(|(word, _)| word.starts_with('.'))
    };
    let stops = || *last == "step_end" || commands.ends(last);
    first.starts_with("map_script") || is_data() || (*depth <= 0 && stops())
}

/// Why this block can't be replaced, or what it holds.
pub(super) fn kind_of(file: &ScriptFile, block: &Block, known: &Words<'_>) -> Result<Kind, String> {
    let masked = masked(file);
    if file.path.ends_with(".pory") {
        return pory_kind(masked.get(block.span.clone()).unwrap_or_default());
    }
    let source = file.text.get(block.span.clone()).unwrap_or_default();
    if source.lines().any(|l| l.trim_start().starts_with('#')) {
        return Err("has a # line inside".into());
    }
    let mut kind = None;
    for statement in body(&masked, block).split(['\n', ';']) {
        let (word, rest) = first_word(statement);
        if rest.trim_start().starts_with(':') {
            return Err(format!("has the label {word} inside"));
        }
        if rest.trim_start().starts_with('=') {
            return Err(format!("gives {word} a value inside"));
        }
        let this = match word {
            "" if rest.trim().is_empty() => continue,
            ".string" => Kind::Text,
            _ if known.movements.contains(word) => Kind::Movement,
            _ if word.is_empty() || word.starts_with('.') || word.starts_with("map_script") => {
                return Err(format!("has {} inside", statement.trim()));
            }
            // A command from another of the folder's files is fine, but not to begin with.
            _ if kind.is_some() || known.commands.find(word).is_some() => Kind::Commands,
            _ => {
                return Err(format!(
                    "starts with {word}, which isn't a script command here"
                ))
            }
        };
        if kind.is_some_and(|kind| kind != this) {
            return Err(format!("has {word} among other things"));
        }
        kind = Some(this);
    }
    kind.ok_or_else(|| "has nothing under it, so it runs on into the next one".into())
}

fn pory_kind(text: &str) -> Result<Kind, String> {
    if !text.ends_with('}') {
        return Err("is inside a raw section".into());
    }
    let kind = match first_word(text).0 {
        "script" => Kind::Commands,
        "text" => Kind::Text,
        "movement" => Kind::Movement,
        other => return Err(format!("is a {other}, not a script")),
    };
    let inside = text.split_once('{').map_or("", |(_, inside)| inside);
    if words(inside).any(|(_, word)| word == "poryswitch") {
        return Err("depends on a build switch".into());
    }
    let mut parts = inside.split(':').peekable();
    while let Some(before) = parts.next() {
        let word = before.rsplit(['\n', '{', '}', ';']).next();
        let word = word.unwrap_or_default().trim();
        let of_a_switch = word == "default" || word.starts_with("case ");
        if parts.peek().is_some() && !of_a_switch {
            return Err(format!("has the label {word} inside"));
        }
    }
    Ok(kind)
}
