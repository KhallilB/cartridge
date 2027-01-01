//! Whether a script stops at its end or goes on into the next one: the one answer for every part.

use super::commands::statements;
use super::labels::{conditions, first_word, Block, ScriptFile};
use super::macro_text::without_macros;

/// How many blocks inside `#if` one block is followed past.
const MOST_SKIPPED: usize = 200;

/// Each block that doesn't end, with each one it can go on into. One nobody can be sure of
/// counts. `stops` says whether a script always ends at a command.
pub(super) fn run_ons<'f>(
    file: &'f ScriptFile,
    stops: &dyn Fn(&str) -> bool,
) -> Vec<(&'f str, &'f str)> {
    let text = without_macros(&file.masked);
    let pory = file.path.ends_with(".pory");
    let (mut at, mut depth) = (0, 0);
    let mut depths = Vec::with_capacity(file.blocks.len());
    for block in &file.blocks {
        // Poryscript's own comments start with `#` too.
        let between = text.get(at..block.span.start).filter(|_| !pory);
        depth += conditions(between.unwrap_or(""));
        at = block.span.start;
        depths.push(depth);
    }
    let blocks: Vec<_> = file.blocks.iter().zip(depths).collect();
    let mut found = Vec::new();
    for (n, (block, depth)) in blocks.iter().enumerate() {
        // Poryscript ends its own blocks, but not those in a `raw` section.
        let raw = || first_word(text.get(block.span.clone()).unwrap_or_default());
        if (pory && !raw().1.starts_with(':')) || ends(body(&text, block), stops) {
            continue;
        }
        let below = blocks.get(n + 1..).unwrap_or_default();
        // A build without what an `#if` holds goes on to what comes after it.
        let below = below.get(..MOST_SKIPPED).unwrap_or(below);
        let last = below.iter().position(|(_, inside)| inside <= depth);
        let into = below.get(..last.map_or(below.len(), |last| last + 1));
        let into = into.unwrap_or_default().iter();
        let into = into.map(|(b, _)| (block.label.as_str(), b.label.as_str()));
        found.extend(into);
    }
    found
}

pub(super) fn body<'a>(masked: &'a str, block: &Block) -> &'a str {
    let text = masked.get(block.span.clone()).unwrap_or_default();
    let rest = text.split_once(':').map_or("", |(_, rest)| rest);
    rest.strip_prefix(':').unwrap_or(rest)
}

/// Whether the game stops at the end of these lines, or never runs them because they are data.
fn ends(body: &str, stops: &dyn Fn(&str) -> bool) -> bool {
    let (mut depth, mut words, mut repeats) = (0, Vec::new(), 0);
    for line in body.lines() {
        depth += conditions(line);
        for (word, _) in statements(line).map(first_word).filter(puts_something) {
            match word {
                ".rept" | ".irp" | ".irpc" => repeats += 1,
                ".endr" => repeats -= 1,
                _ => words.push((word, depth)),
            }
        }
    }
    let (Some((first, _)), Some((last, depth))) = (words.first(), words.last()) else {
        return false;
    };
    let is_data = || {
        let mut words = words.iter();
        // A label inside what is repeated cuts it in two.
        repeats == 0 && !first.starts_with(".if") && words.all(|(word, _)| word.starts_with('.'))
    };
    let stops = || *last == "step_end" || stops(last);
    first.starts_with("map_script") || is_data() || (*depth <= 0 && stops())
}

/// Lines that put nothing in the game.
const SILENT: &[&str] = &[
    ".set",
    ".equ",
    ".equiv",
    ".align",
    ".balign",
    ".p2align",
    ".global",
    ".globl",
    ".section",
    ".text",
    ".data",
    ".previous",
    ".type",
    ".size",
    ".syntax",
    ".thumb",
];

/// Whether a statement, as its first word and the rest, adds to the script it is in.
pub(super) fn puts_something((word, rest): &(&str, &str)) -> bool {
    let rest = rest.trim();
    let blank = word.is_empty() && (rest.is_empty() || rest.starts_with('#'));
    !blank && !SILENT.contains(word) && !rest.starts_with('=')
}
