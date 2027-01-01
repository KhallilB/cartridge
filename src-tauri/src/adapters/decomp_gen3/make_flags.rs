//! The names a project's makefiles give the compiler with `-D`.

use std::collections::{BTreeMap, BTreeSet};

use super::c_scan::is_word;
use super::labels::join_lines;
use super::source::Source;

/// How many values one flag is tried with.
const MOST_VALUES: usize = 16;
/// The most letters in one flag.
const LONGEST: usize = 1_000;

/// Each flag as a `#define` line. Where nobody can tell a value, it is a plain number.
pub(super) fn defines(source: &Source<'_>) -> String {
    let mut next: Vec<_> = ["Makefile", "makefile", "GNUmakefile"]
        .map(String::from)
        .into();
    let (mut seen, mut text) = (BTreeSet::new(), String::new());
    while let Some(path) = next.pop() {
        source.budget.start();
        let is_new = source.budget.spend(path.len()) && seen.insert(path.clone());
        let found = is_new.then(|| source.read_if_any(&path).ok().flatten());
        for line in join_lines(&found.flatten().unwrap_or_default()).lines() {
            let line = line.split('#').next().unwrap_or_default();
            let mut words = line.trim_start_matches(['-', 's']).split_whitespace();
            if words.next() == Some("include") {
                next.extend(words.map(String::from));
            }
            text.push_str(line);
            text.push('\n');
        }
    }
    let mut values = BTreeMap::<&str, Vec<&str>>::new();
    for (name, value) in text.lines().filter_map(|line| line.split_once('=')) {
        let name = name.trim_end_matches([':', '?', '+', '!']).trim();
        values.entry(name).or_default().push(value.trim());
    }
    let mut all = String::new();
    for (at, _) in text.match_indices("-D") {
        let (before, rest) = text.split_at_checked(at).unwrap_or_default();
        if before.bytes().next_back().is_some_and(is_word) {
            continue;
        }
        let quote = before
            .chars()
            .next_back()
            .filter(|c| matches!(c, '\'' | '"'));
        let Some(flag) = flag(rest.get(2..).unwrap_or_default(), quote) else {
            continue;
        };
        for flag in written_out(source, flag, &values) {
            let (name, value) = flag.split_once('=').unwrap_or((&flag, "1"));
            let value = if value.contains('$') { "1" } else { value };
            if !name.contains('$') {
                all.push_str(&format!("#define {name} {value}\n"));
            }
        }
    }
    all
}

/// Everything up to the space that ends a flag, or the quote it is in. `None` for one too long.
fn flag(rest: &str, mut quote: Option<char>) -> Option<String> {
    let (mut flag, mut depth) = (String::new(), 0_usize);
    for letter in rest.trim_start_matches([' ', '\t']).chars() {
        match letter {
            '\n' => break,
            _ if Some(letter) == quote => quote = None,
            '\'' | '"' if quote.is_none() => quote = Some(letter),
            _ if letter.is_whitespace() && depth == 0 && quote.is_none() => break,
            '\\' => {}
            _ if flag.len() == LONGEST => return None,
            _ => flag.push(letter),
        }
        depth += usize::from(matches!(letter, '(' | '{'));
        depth = depth.saturating_sub(usize::from(matches!(letter, ')' | '}')));
    }
    Some(flag)
}

/// The flag with each `$(NAME)` as what the makefiles give it. One they don't stays.
fn written_out(
    source: &Source<'_>,
    flag: String,
    values: &BTreeMap<&str, Vec<&str>>,
) -> BTreeSet<String> {
    let (mut done, mut left) = (BTreeSet::new(), vec![flag]);
    source.budget.start();
    while let Some(flag) = left.pop() {
        let found = flag.match_indices('$').find_map(|(at, _)| {
            let rest = flag.get(at + 1..)?;
            let name = rest.strip_prefix(['(', '{'])?.split([')', '}']).next()?;
            Some((at, name.len() + 3, values.get(name)?))
        });
        let fits = source.budget.spend(flag.len()) && done.len() + left.len() < MOST_VALUES;
        let Some((at, length, all)) = found.filter(|_| fits) else {
            done.insert(flag);
            continue;
        };
        let (before, rest) = flag.split_at_checked(at).unwrap_or_default();
        let after = rest.get(length..).unwrap_or_default();
        left.extend(all.iter().map(|value| format!("{before}{value}{after}")));
    }
    done
}
