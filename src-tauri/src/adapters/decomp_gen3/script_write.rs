//! Puts compiled script blocks into a `scripts.inc` or `.pory` file, touching only those blocks.

use std::collections::BTreeSet;

use super::edit::{newline, Edits};
use super::labels::{asm_blocks, first_word, mask, pory_blocks, Block, ScriptFile};
use super::old_blocks::{kind_of, not_owned, Kind, RunOns, Words};
use super::problem::{line_of, problem, unreadable, Details};
use crate::sdk::WorkspaceResult;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Content {
    /// Commands and their arguments.
    Commands(Vec<(String, Vec<String>)>),
    /// Encoded text, without quotes or the ending `$`.
    Text(String),
    Movement(Vec<(&'static str, u16)>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NewBlock {
    pub label: String,
    /// Other files may use it.
    pub shared: bool,
    pub content: Content,
}

/// Writes `new` into the file. Labels in `owned` may be replaced; any other old label may not.
pub(super) fn write(
    file: &ScriptFile,
    new: &[NewBlock],
    owned: &BTreeSet<String>,
    known: &Words<'_>,
    run_ons: &RunOns<'_>,
) -> WorkspaceResult<String> {
    let pory = file.path.ends_with(".pory");
    let text = &file.text;
    let nl = newline(text);
    let render = |block: &NewBlock, old: Option<&Block>| {
        let scope = scope_of(file, old, block.shared);
        let written = if pory {
            block.pory(scope)
        } else {
            block.asm(scope)
        };
        written.replace('\n', nl)
    };
    let mut edits = Edits::default();
    let (mut added, mut problems) = (String::new(), Vec::new());
    for block in new {
        let mut old = file.blocks.iter().filter(|b| b.label == block.label);
        match (old.next(), old.next()) {
            (None, _) => {
                added.push_str(nl);
                added.push_str(&render(block, None));
            }
            (Some(old), None) if owned.contains(&block.label) => {
                let kind = kind_of(file, old, known).and_then(|kind| {
                    let same = kind == block.content.kind();
                    let why = || "holds something other than what would replace it".to_string();
                    same.then_some(()).ok_or_else(why)
                });
                if let Err(why) = kind {
                    let why = format!("{} {why}", old.label);
                    problems.push(unreadable(&file.path, line_of(text, old.span.start), why));
                    continue;
                }
                let new = render(block, Some(old));
                let new = if pory {
                    new.trim_end().to_string()
                } else {
                    new
                };
                edits.replace(old.span.clone(), new);
            }
            _ => problems.push(not_owned(file, &block.label, owned, run_ons)),
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    if !added.is_empty() {
        // One that is replaced gets an ending.
        let mut last = run_ons.off_the_end.iter();
        if let Some(last) = last.find(|last| new.iter().all(|b| b.label != **last)) {
            let path = &file.path;
            let rest = format!("past the end of {path}, so adding to the file would change it.");
            return Err(vec![run_ons.problem(path, last, &rest)]);
        }
        let lead = if text.is_empty() || text.ends_with('\n') {
            ""
        } else {
            nl
        };
        edits.insert(text.len(), format!("{lead}{added}"));
    }
    let after = edits
        .apply(text)
        .filter(|after| is_exact(file, new, after, pory));
    after.ok_or_else(|| {
        vec![unreadable(
            &file.path,
            1,
            "this file can't be followed to its end",
        )]
    })
}

/// How a label says which files can use it. One others may already use stays that way.
fn scope_of(file: &ScriptFile, old: Option<&Block>, shared: bool) -> &'static str {
    let old = old.and_then(|old| file.text.get(old.span.clone()));
    if file.path.ends_with(".pory") {
        let masked = mask(old.unwrap_or_default(), &["//", "#"]);
        let head = masked.split('{').next().unwrap_or_default();
        let said = head
            .split_once('(')
            .and_then(|(_, rest)| rest.split_once(')'));
        return match said.map(|(word, _)| word.trim()) {
            Some("global") => "(global)",
            Some("local") => "(local)",
            _ => "",
        };
    }
    let (_, rest) = old.map_or(("", ""), first_word);
    if shared || rest.starts_with("::") {
        "::"
    } else {
        ":"
    }
}

pub(super) fn label_in_use(label: &str, path: &str) -> crate::sdk::AuthoringDiagnostic {
    let message = format!("{path} already has a script called {label}.");
    let fix = "Use another name, or give this label as the script's id to replace it.";
    problem("SCRIPT_LABEL_IN_USE", Some("/id"), message, fix)
        .with("label", label)
        .with("file", path)
}

/// For a name that something other than a script has.
pub(super) fn name_in_use(name: &str, path: &str) -> crate::sdk::AuthoringDiagnostic {
    let message = format!("{path} already uses the name {name}.");
    let taken = problem(
        "SCRIPT_LABEL_IN_USE",
        Some("/id"),
        message,
        "Use another name.",
    );
    taken.with("label", name).with("file", path)
}

/// Reads the result back: every new block is there once, and every other one is as it was.
fn is_exact(file: &ScriptFile, new: &[NewBlock], after: &str, pory: bool) -> bool {
    let blocks = if pory {
        pory_blocks(after)
    } else {
        asm_blocks(after)
    };
    let is_new = |b: &&Block| new.iter().any(|n| n.label == b.label);
    let part = |text: &str, b: &Block| text.get(b.span.clone()).map(|t| t.trim_end().to_string());
    let old: Vec<_> = file
        .blocks
        .iter()
        .filter(|b| !is_new(b))
        .map(|b| part(&file.text, b))
        .collect();
    let kept: Vec<_> = blocks
        .iter()
        .filter(|b| !is_new(b))
        .map(|b| part(after, b))
        .collect();
    old == kept && blocks.iter().filter(is_new).count() == new.len()
}

impl Content {
    fn kind(&self) -> Kind {
        match self {
            Self::Commands(_) => Kind::Commands,
            Self::Text(_) => Kind::Text,
            Self::Movement(_) => Kind::Movement,
        }
    }
}

impl NewBlock {
    /// `scope` is the label's colons.
    fn asm(&self, scope: &str) -> String {
        let mut out = format!("{}{scope}\n", self.label);
        out.push_str(&self.asm_body());
        out
    }

    fn asm_body(&self) -> String {
        let mut out = String::new();
        match &self.content {
            Content::Commands(commands) => {
                for (name, args) in commands {
                    out.push_str(&format!("\t{}\n", join(name, " ", &args.join(", "))));
                }
            }
            Content::Text(text) => {
                for line in text_lines(&format!("{text}$")) {
                    out.push_str(&format!("\t.string \"{line}\"\n"));
                }
            }
            Content::Movement(steps) => {
                for (step, count) in steps {
                    out.push_str(&format!("\t{step}\n").repeat((*count).into()));
                }
                out.push_str("\tstep_end\n");
            }
        }
        out
    }

    /// `scope` is `(local)`, `(global)` or nothing, which leaves it to Poryscript.
    fn pory(&self, scope: &str) -> String {
        let (keyword, lines): (_, Vec<String>) = match &self.content {
            Content::Commands(commands) => {
                let call = |(name, args): &(String, Vec<String>)| match args.is_empty() {
                    true => name.clone(),
                    false => format!("{name}({})", args.join(", ")),
                };
                ("script", commands.iter().map(call).collect())
            }
            Content::Text(text) => (
                "text",
                text_lines(text)
                    .iter()
                    .map(|l| format!("\"{l}\""))
                    .collect(),
            ),
            Content::Movement(steps) => (
                "movement",
                steps.iter().map(|(s, n)| format!("{s} * {n}")).collect(),
            ),
        };
        let lines: String = lines.iter().map(|line| format!("    {line}\n")).collect();
        format!("{keyword}{scope} {} {{\n{lines}}}\n", self.label)
    }
}

fn join(name: &str, gap: &str, args: &str) -> String {
    if args.is_empty() {
        name.into()
    } else {
        format!("{name}{gap}{args}")
    }
}

/// One line of source for each line the game shows.
pub(super) fn text_lines(text: &str) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut chars = text.chars();
    while let Some(letter) = chars.next() {
        let line = lines.last_mut();
        let Some(line) = line else { break };
        line.push(letter);
        if letter == '\\' {
            line.extend(chars.next());
            lines.push(String::new());
        }
    }
    if lines.len() > 1 && lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}
