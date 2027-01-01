//! What a script already in a file holds, and which of its parts nothing else uses.

use std::collections::{BTreeMap, BTreeSet};

use super::labels::{first_word, mask, mask_asm, Block, ScriptFile};
use super::macro_calls::Macros;
use super::macros::Macros as Defined;
use super::problem::{problem, Details};
use super::run_ons::{body, run_ons};
use super::script_order::{Order, ALONE, END};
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
    pub commands: &'a Defined,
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
        for (at, word) in words(&file.masked) {
            let Some(label) = own.get(word) else { continue };
            let after = file.blocks.partition_point(|b| b.span.start <= at);
            let block = after.checked_sub(1).and_then(|n| file.blocks.get(n));
            let block = block.filter(|b| at_home && b.span.contains(&at));
            let user = block.map(|b| b.label.as_str());
            users.entry(label).or_default().insert(user);
        }
    }
    for (above, below) in run_ons.into.iter().copied() {
        users.entry(below).or_default().insert(Some(above));
    }
    // What a shared part uses is shared too.
    let mut parts = BTreeMap::<&str, Vec<&str>>::new();
    for (label, by) in &users {
        for user in by.iter().flatten() {
            parts.entry(user).or_default().push(label);
        }
    }
    let is_shared = |label: &&str| {
        let mut by = users.get(label).into_iter().flatten();
        used_elsewhere(label) || by.any(|u| u.is_none_or(|u| !own.contains(u)))
    };
    let mut shared: Vec<_> = own.iter().copied().filter(is_shared).collect();
    while let Some(label) = shared.pop() {
        if label != id && own.remove(label) {
            shared.extend(parts.remove(label).unwrap_or_default());
        }
    }
    own.into_iter().map(String::from).collect()
}

pub(super) fn is_part(label: &str, id: &str) -> bool {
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

/// Where scripts that don't end go on to, as the file being changed sees it.
pub(super) struct RunOns<'f> {
    /// Each such block, with each one in the file it can go on into.
    pub into: Vec<(&'f str, &'f str)>,
    /// The blocks that can go on past the end of the file.
    pub off_the_end: Vec<&'f str>,
    /// More on each block above that isn't in the file being changed.
    others: BTreeMap<&'f str, Above>,
}

/// A block of another file.
struct Above {
    name: String,
    file: String,
    sure: bool,
}

impl<'f> RunOns<'f> {
    pub fn of(order: &'f Order<'_>, home: &'f ScriptFile, macros: &Macros) -> Self {
        let mut all = run_ons(&order.all, &|name| macros.stops(name));
        let here: BTreeSet<_> = home.blocks.iter().map(|b| b.label.as_str()).collect();
        let sure = order.lists(&home.path);
        if !sure {
            // Any file that runs on could be the one before it.
            let mut ends = all.iter().filter(|(_, into)| *into == ALONE);
            let open = ends.find(|(above, _)| !here.contains(above) && *above != END);
            let first = home.blocks.first().map_or(END, |b| b.label.as_str());
            all.extend(
                open.map(|(above, _)| (*above, first))
                    .into_iter()
                    .collect::<Vec<_>>(),
            );
        }
        let to_end = all.iter().filter(|(_, into)| *into == END);
        let off_the_end: Vec<_> = to_end.map(|(above, _)| *above).collect();
        all.retain(|(_, into)| here.contains(into));
        let above = all.iter().map(|(above, _)| above).chain(&off_the_end);
        let above = above.filter(|above| !here.contains(*above));
        let describe = |above: &&'f str| {
            let file = order.file_of(above);
            let name = format!("{above} in {file}");
            let file = file.into();
            (*above, Above { name, file, sure })
        };
        Self {
            others: above.map(describe).collect(),
            into: all,
            off_the_end,
        }
    }

    /// "Label runs on", as surely as that is known.
    fn say(&self, above: &str) -> String {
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
        let fix = format!("Give {above} an ending of its own.");
        problem("SCRIPT_RUNS_ON", Some("/id"), message, fix)
            .with("label", above)
            .with("file", file)
    }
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
