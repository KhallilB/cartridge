//! Unified diffs of text files, in the form `git apply` reads.

use std::fmt::Write;
use std::ops::Range;

const CONTEXT: usize = 3;
/// Past this many changed lines the middle is shown as replaced whole, which is still correct.
const MAX_STEPS: usize = 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Diff {
    pub text: String,
    /// Whole hunks were left out to stay within the limit.
    pub truncated: bool,
}

/// `None` when either side isn't text.
pub(super) fn unified(
    path: &str,
    before: Option<&[u8]>,
    after: &[u8],
    limit: usize,
) -> Option<Diff> {
    let old = std::str::from_utf8(before.unwrap_or_default()).ok()?;
    let new = std::str::from_utf8(after).ok()?;
    if old.contains('\0') || new.contains('\0') {
        return None;
    }
    let (a, b): (Vec<_>, Vec<_>) = (
        old.split_inclusive('\n').collect(),
        new.split_inclusive('\n').collect(),
    );
    let from = if before.is_some() {
        format!("a/{path}")
    } else {
        "/dev/null".into()
    };
    let mut diff = Diff {
        text: format!("--- {from}\n+++ b/{path}\n"),
        truncated: false,
    };
    for group in hunks(&changes(&a, &b)) {
        let hunk = render(&a, &b, group);
        if diff.text.len().saturating_add(hunk.len()) > limit {
            diff.truncated = true;
            break;
        }
        diff.text.push_str(&hunk);
    }
    Some(diff)
}

/// Lines of the old text replaced by lines of the new; either side can be empty.
type Change = (Range<usize>, Range<usize>);

/// Groups changes whose surrounding lines would touch.
fn hunks(changes: &[Change]) -> impl Iterator<Item = &[Change]> {
    changes.chunk_by(|(a, _), (b, _)| b.start - a.end <= 2 * CONTEXT)
}

fn render(a: &[&str], b: &[&str], group: &[Change]) -> String {
    let (Some((first, first_new)), Some((last, last_new))) = (group.first(), group.last()) else {
        return String::new();
    };
    let lead = first.start.min(CONTEXT);
    let tail = (a.len() - last.end).min(CONTEXT);
    let old = first.start - lead..last.end + tail;
    let new = first_new.start - lead..last_new.end + tail;
    let mut out = String::new();
    // An empty side is numbered by the line before it.
    let start = |side: &Range<usize>| side.start + usize::from(!side.is_empty());
    let _ = writeln!(
        out,
        "@@ -{},{} +{},{} @@",
        start(&old),
        old.len(),
        start(&new),
        new.len()
    );
    let mut at = old.start;
    for (gone, added) in group {
        push(&mut out, ' ', a, at..gone.start);
        push(&mut out, '-', a, gone.clone());
        push(&mut out, '+', b, added.clone());
        at = gone.end;
    }
    push(&mut out, ' ', a, at..old.end);
    out
}

fn push(out: &mut String, sign: char, lines: &[&str], range: Range<usize>) {
    for line in lines.get(range).unwrap_or_default() {
        out.push(sign);
        out.push_str(line);
        if !line.ends_with('\n') {
            out.push_str("\n\\ No newline at end of file\n");
        }
    }
}

fn changes(a: &[&str], b: &[&str]) -> Vec<Change> {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (rest_a, rest_b) = (
        a.get(start..).unwrap_or_default(),
        b.get(start..).unwrap_or_default(),
    );
    let end = rest_a
        .iter()
        .rev()
        .zip(rest_b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let middle_a = rest_a.get(..rest_a.len() - end).unwrap_or_default();
    let middle_b = rest_b.get(..rest_b.len() - end).unwrap_or_default();
    if middle_a.is_empty() && middle_b.is_empty() {
        return Vec::new();
    }
    let whole = || vec![(0..middle_a.len(), 0..middle_b.len())];
    let found = shortest(middle_a, middle_b).unwrap_or_else(whole);
    let moved = |r: Range<usize>| r.start + start..r.end + start;
    found
        .into_iter()
        .map(|(x, y)| (moved(x), moved(y)))
        .collect()
}

/// Myers' shortest edit script, or `None` when it would take too many steps.
fn shortest(a: &[&str], b: &[&str]) -> Option<Vec<Change>> {
    let (n, m) = (a.len(), b.len());
    // `furthest[k + offset]` is how far along `a` the path on diagonal `k` has come.
    let most = MAX_STEPS.min(n + m);
    let offset = most + 1;
    let mut furthest = vec![0_usize; 2 * offset + 1];
    let mut trace = Vec::new();
    for steps in 0..=most {
        trace.push(furthest.get(offset - steps..=offset + steps)?.to_vec());
        for k in (offset - steps..=offset + steps).step_by(2) {
            let (below, above) = (*furthest.get(k - 1)?, *furthest.get(k + 1)?);
            let down = k == offset - steps || (k != offset + steps && below < above);
            let mut x = if down { above } else { below + 1 };
            let mut y = (x + offset).checked_sub(k)?;
            while x < n && y < m && a.get(x) == b.get(y) {
                (x, y) = (x + 1, y + 1);
            }
            *furthest.get_mut(k)? = x;
            if x >= n && y >= m {
                return walk_back(&trace, (n, m), offset);
            }
        }
    }
    None
}

fn walk_back(trace: &[Vec<usize>], end: (usize, usize), offset: usize) -> Option<Vec<Change>> {
    let (mut x, mut y) = end;
    let mut all: Vec<Change> = Vec::new();
    for (steps, row) in trace.iter().enumerate().skip(1).rev() {
        let k = (x + offset).checked_sub(y)?;
        // Each row was saved before its own step, so it holds the step before's results.
        let at = |k: usize| {
            (k + steps)
                .checked_sub(offset)
                .and_then(|i| row.get(i))
                .copied()
        };
        let down = k == offset - steps || (k != offset + steps && at(k - 1)? < at(k + 1)?);
        let from_k = if down { k + 1 } else { k - 1 };
        let from_x = at(from_k)?;
        let from_y = (from_x + offset).checked_sub(from_k)?;
        let change = if down {
            (from_x..from_x, from_y..from_y + 1)
        } else {
            (from_x..from_x + 1, from_y..from_y)
        };
        match all.last_mut() {
            Some(last) if last.0.start == change.0.end && last.1.start == change.1.end => {
                last.0.start = change.0.start;
                last.1.start = change.1.start;
            }
            _ => all.push(change),
        }
        (x, y) = (from_x, from_y);
    }
    all.reverse();
    Some(all)
}

#[cfg(test)]
#[path = "file_diff_tests.rs"]
mod tests;
