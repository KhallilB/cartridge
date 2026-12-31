//! Every script label in the folder, and the text of each one's block.

use std::collections::BTreeMap;
use std::ops::Range;

use super::c_scan::is_word;
use super::problem::{line_of, unreadable};
use super::source::Source;
use crate::sdk::WorkspaceResult;

/// A label and everything up to the next one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Block {
    pub label: String,
    /// From the label to the block's last line, without comments that lead into the next one.
    pub span: Range<usize>,
}

#[derive(Debug, Clone)]
pub(super) struct ScriptFile {
    pub path: String,
    pub text: String,
    pub blocks: Vec<Block>,
}

/// Every hand-written script file: a `.pory` stands in for the `.inc` made from it.
#[derive(Debug, Default)]
pub(super) struct ScriptFiles {
    pub files: Vec<ScriptFile>,
    /// The file each label is in.
    labels: BTreeMap<String, usize>,
}

impl ScriptFiles {
    pub fn load(source: &Source<'_>) -> WorkspaceResult<Self> {
        let mut paths = Vec::new();
        for map in source.maps()? {
            paths.push(script_path(
                source,
                &format!("data/maps/{}", map.folder),
                "scripts",
            ));
        }
        for name in source.files.list("data/scripts")? {
            if let Some(stem) = name
                .strip_suffix(".inc")
                .or_else(|| name.strip_suffix(".pory"))
            {
                paths.push(script_path(source, "data/scripts", stem));
            }
        }
        paths.push("data/event_scripts.s".into());
        paths.sort();
        paths.dedup();
        let mut all = Self::default();
        for path in paths {
            let Some(text) = source.read_if_any(&path)? else {
                continue;
            };
            let pory = path.ends_with(".pory");
            refuse_unclosed(&path, &text, pory)?;
            let blocks = if pory {
                pory_blocks(&text)
            } else {
                asm_blocks(&text)
            };
            let index = all.files.len();
            for block in &blocks {
                all.labels.entry(block.label.clone()).or_insert(index);
            }
            all.files.push(ScriptFile { path, text, blocks });
        }
        Ok(all)
    }

    pub fn find(&self, label: &str) -> Option<(&ScriptFile, &Block)> {
        let file = self.files.get(*self.labels.get(label)?)?;
        Some((file, file.blocks.iter().find(|b| b.label == label)?))
    }

    pub fn labels(&self) -> impl Iterator<Item = &str> {
        self.labels.keys().map(String::as_str)
    }
}

/// The file a person edits: the `.pory` when there is one, since its `.inc` is generated.
pub(super) fn script_path(source: &Source<'_>, dir: &str, stem: &str) -> String {
    let pory = format!("{dir}/{stem}.pory");
    if source.files.exists(&pory) {
        return pory;
    }
    format!("{dir}/{stem}.inc")
}

/// Refuses a file whose end is hidden by something never closed, as uses there would be missed.
pub(super) fn refuse_unclosed(path: &str, text: &str, pory: bool) -> WorkspaceResult<()> {
    let comments: &[&str] = if pory { PORY_COMMENTS } else { ASM_COMMENTS };
    let comment = mask_and_open(text, comments).1;
    let block = || read_pory(text).1.filter(|_| pory);
    let (at, what) = match (comment, block) {
        (Some(at), _) => (at, "comment"),
        (None, block) => match block() {
            Some(at) => (at, "block"),
            None => return Ok(()),
        },
    };
    let why = format!("this {what} never ends, so the rest of the file can't be read");
    Err(vec![unreadable(path, line_of(text, at), why)])
}

const ASM_COMMENTS: &[&str] = &["@", "//", "#"];
const PORY_COMMENTS: &[&str] = &["//", "#"];

/// The same length as `text`, with comments and quoted text blanked out and lines kept.
pub(super) fn mask(text: &str, line_comments: &[&str]) -> String {
    mask_and_open(text, line_comments).0
}

/// Also gives where a comment that never ends starts.
fn mask_and_open(text: &str, line_comments: &[&str]) -> (String, Option<usize>) {
    let mut out = String::with_capacity(text.len());
    let (mut rest, mut open) = (text, None);
    while let Some(first) = rest.chars().next() {
        let hidden = if rest.starts_with("/*") {
            let end = rest.find("*/").map(|n| n + 2);
            open = end.is_none().then_some(out.len());
            end.unwrap_or(rest.len())
        } else if line_comments.iter().any(|c| rest.starts_with(c)) {
            rest.find('\n').unwrap_or(rest.len())
        } else if first == '"' {
            quoted_len(rest)
        } else {
            out.push(first);
            rest = rest.get(first.len_utf8()..).unwrap_or_default();
            continue;
        };
        let (gone, after) = rest.split_at_checked(hidden).unwrap_or((rest, ""));
        out.extend(gone.bytes().map(|b| {
            if matches!(b, b'\n' | b'\r') {
                b as char
            } else {
                ' '
            }
        }));
        rest = after;
    }
    (out, open)
}

fn quoted_len(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut at = 1;
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'\\' if bytes.get(at + 1).is_some_and(u8::is_ascii) => at += 2,
            b'"' => return at + 1,
            // An unclosed quote hides only its own line.
            b'\n' => return at,
            _ => at += 1,
        }
    }
    text.len()
}

pub(super) fn mask_asm(text: &str) -> String {
    mask(text, ASM_COMMENTS)
}

/// Like `mask_asm` but with each `#define`, which can use a name anywhere its own is written.
pub(super) fn mask_uses(text: &str) -> String {
    let masked = mask_asm(text);
    let lines = text.split_inclusive('\n').zip(masked.split_inclusive('\n'));
    let shown = lines.map(|(line, masked)| match after_define(line) {
        Some(_) => mask(line, &["@", "//"]),
        None => masked.to_string(),
    });
    shown.collect()
}

/// What follows `#define`.
pub(super) fn after_define(line: &str) -> Option<&str> {
    let (word, rest) = first_word(line.trim_start().strip_prefix('#')?);
    (word == "define").then_some(rest)
}

/// The word a line starts with, and what follows it.
pub(super) fn first_word(line: &str) -> (&str, &str) {
    let line = line.trim_start();
    let word = |b: u8| is_word(b) || b == b'.';
    let end = line.bytes().position(|b| !word(b)).unwrap_or(line.len());
    line.split_at_checked(end).unwrap_or((line, ""))
}

pub(super) fn asm_blocks(text: &str) -> Vec<Block> {
    let masked = mask_asm(text);
    let mut blocks: Vec<Block> = Vec::new();
    let mut at = 0;
    for line in masked.split_inclusive('\n') {
        let end = at + line.len();
        let (word, rest) = first_word(line);
        if rest.starts_with(':') && !word.is_empty() && !word.starts_with('.') {
            blocks.push(Block {
                label: word.into(),
                span: at..end,
            });
        } else if matches!(word, ".align" | ".balign") {
            // Padding belongs to what comes after it, unless the block goes on.
        } else if !line.trim().is_empty() {
            if let Some(block) = blocks.last_mut() {
                block.span.end = end;
            }
        }
        at = end;
    }
    blocks
}

const PORY_BLOCKS: &[&str] = &["script", "text", "movement", "mart", "mapscripts"];

pub(super) fn is_block_word(word: &str) -> bool {
    word == "raw" || PORY_BLOCKS.contains(&word)
}

/// Poryscript's `script Label { }` and its other named blocks.
pub(super) fn pory_blocks(text: &str) -> Vec<Block> {
    read_pory(text).0
}

/// Also gives where a block that never ends starts.
fn read_pory(text: &str) -> (Vec<Block>, Option<usize>) {
    let masked = mask(text, PORY_COMMENTS);
    let (mut blocks, mut depth, mut open) = (Vec::new(), 0_usize, 0);
    let mut raw_from = None;
    for (at, byte) in masked.bytes().enumerate() {
        match (byte, raw_from) {
            (b'`', None) => raw_from = Some(at + 1),
            (b'`', Some(from)) => {
                raw_from = None;
                // Labels inside `raw` sections are real labels too.
                let raw = text.get(from..at).map(asm_blocks).unwrap_or_default();
                blocks.extend(raw.into_iter().map(|b| Block {
                    label: b.label,
                    span: b.span.start + from..b.span.end + from,
                }));
            }
            (_, Some(_)) => {}
            (b'{', None) => {
                if depth == 0 {
                    open = at;
                }
                depth += 1;
            }
            (b'}', None) => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    blocks.extend(pory_block(&masked, open, at + 1));
                }
            }
            _ => {}
        }
    }
    (blocks, raw_from.or((depth > 0).then_some(open)))
}

fn pory_block(masked: &str, open: usize, end: usize) -> Option<Block> {
    let before = masked.get(..open)?;
    let from = before.rfind(['}', '`']).map_or(0, |n| n + 1);
    let head = before.get(from..)?;
    let words = head.split(|c: char| !c.is_ascii_alphanumeric() && c != '_');
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    let label = *words.last()?;
    let keyword = words
        .iter()
        .rev()
        .skip(1)
        .find(|w| !matches!(**w, "local" | "global"))?;
    if !PORY_BLOCKS.contains(keyword) {
        return None;
    }
    let ahead = head.get(..head.rfind(label)?)?;
    let is_whole = |at: &usize| {
        let edge = |b: Option<&u8>| b.is_none_or(|b| !is_word(*b));
        let bytes = ahead.as_bytes();
        edge(at.checked_sub(1).and_then(|n| bytes.get(n))) && edge(bytes.get(at + keyword.len()))
    };
    let mut found = ahead.rmatch_indices(keyword).map(|(at, _)| at);
    let start = from + found.find(is_whole)?;
    Some(Block {
        label: label.into(),
        span: start..end,
    })
}

#[cfg(test)]
#[path = "labels_tests.rs"]
mod tests;
