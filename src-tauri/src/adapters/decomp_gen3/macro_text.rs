//! How a macro is written: its arguments, its lines, and what goes where when it is used.

use std::borrow::Cow;
use std::collections::BTreeSet;

use super::c_scan::is_word;
use super::commands::{closes, statements};
use super::event_words::is_data;
use super::labels::{after_define, first_word, words};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Assembler,
    /// `#define NAME text`
    Name,
    /// `#define NAME(a) text`
    Call,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Macro {
    pub name: String,
    pub kind: Kind,
    pub args: Vec<Arg>,
    /// Whether the last argument is everything that is left.
    pub takes_any: bool,
    pub body: String,
    /// The file it is in.
    pub file: String,
    /// Whether it puts numbers it is given in the game as they are.
    pub writes_numbers: bool,
    /// Whether it puts a name together out of parts.
    pub joins: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Arg {
    pub name: String,
    pub optional: bool,
    pub default: String,
}

impl Macro {
    pub fn writes_what_it_is_given(&self) -> bool {
        let mut lines = statements(&self.body).map(first_word);
        lines.any(|(word, rest)| is_data(&word.to_ascii_lowercase()) && rest.contains('\\'))
    }

    /// Each word it writes, or gives an argument that is left out.
    pub fn words(&self) -> impl Iterator<Item = &str> {
        let defaults = self.args.iter().flat_map(|arg| words(&arg.default));
        words(&self.body).chain(defaults)
    }

    /// Whether it puts a name together out of parts.
    pub fn joins_parts(&self) -> bool {
        let is_joined = |(at, _): (usize, &str)| {
            let (before, after) = self.body.split_at_checked(at).unwrap_or_default();
            let after = after.strip_prefix('\\').unwrap_or_default();
            let word = after.bytes().take_while(|b| is_word(*b)).count();
            let next = after.get(word..).unwrap_or_default();
            after.starts_with("()")
                || before.bytes().next_back().is_some_and(is_word)
                || next.starts_with('\\')
        };
        self.body.match_indices('\\').any(is_joined)
    }

    /// What each argument is given, by its place. All that is left goes to one that takes any.
    pub fn given<'a>(&'a self, args: &'a [String], name: &str) -> Option<Cow<'a, str>> {
        let n = self.args.iter().position(|arg| arg.name == name)?;
        let given = args.get(n..).unwrap_or_default();
        if self.takes_any && n + 1 == self.args.len() && given.len() > 1 {
            return Some(given.join(", ").into());
        }
        let given = given.first().filter(|given| !given.is_empty());
        Some(given.unwrap_or(&self.args.get(n)?.default).as_str().into())
    }
}

/// The text without the quotes around it, as a macro gets it.
pub(super) fn unquoted(text: &str) -> &str {
    let text = text.trim();
    let inside = text.strip_prefix('"').and_then(|t| t.strip_suffix('"'));
    inside.unwrap_or(text)
}

/// Splits as the assembler does: at commas, and at spaces that aren't next to an operator.
pub(super) fn split_args(rest: &str) -> Vec<&str> {
    let bytes = rest.as_bytes();
    let starts = |b: u8| is_word(b) || matches!(b, b'.' | b'$' | b'\\' | b'"' | b'\'');
    let ends = |b: u8| starts(b) || b == b')';
    let (mut all, mut from, mut depth) = (Vec::new(), 0, 0_usize);
    let (mut quoted, mut last, mut comma) = (false, None, false);
    for (at, byte) in bytes.iter().enumerate() {
        let before = at.checked_sub(1).and_then(|n| bytes.get(n));
        if quoted {
            quoted = *byte != b'"' || before == Some(&b'\\');
            continue;
        }
        quoted = *byte == b'"';
        let spaced = before.is_some_and(u8::is_ascii_whitespace);
        match byte {
            b',' if depth == 0 => {
                all.push(rest.get(from..at).unwrap_or_default().trim());
                (from, last, comma) = (at + 1, None, true);
                continue;
            }
            b if b.is_ascii_whitespace() => continue,
            b if depth == 0 && spaced && starts(*b) && last.is_some_and(ends) => {
                all.push(rest.get(from..at).unwrap_or_default().trim());
                from = at;
            }
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        (last, comma) = (Some(*byte), false);
    }
    let left = rest.get(from..).unwrap_or_default().trim();
    if comma || !left.is_empty() {
        all.push(left);
    }
    all
}

/// `#define NAME text` or `#define NAME(a, b) text`, as if it were an assembler macro.
pub(super) fn c_macro(line: &str) -> Option<Macro> {
    let (name, rest) = first_word(after_define(line)?);
    let given = rest.strip_prefix('(').and_then(|r| r.split_once(')'));
    let (given, text) = given.map_or((None, rest), |(given, text)| (Some(given), text));
    let mut args = Vec::new();
    let mut takes_any = false;
    for arg in given.unwrap_or_default().split(',').map(str::trim) {
        let any = arg.strip_suffix("...").map(str::trim);
        takes_any |= any.is_some();
        let name = match any {
            Some("") => "__VA_ARGS__",
            any => any.unwrap_or(arg),
        };
        args.push(Arg {
            name: name.into(),
            optional: false,
            default: String::new(),
        });
    }
    args.retain(|arg| !arg.name.is_empty());
    let text = without_options(text.trim());
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut body = String::new();
    let names: BTreeSet<_> = args.iter().map(|arg| arg.name.as_str()).collect();
    for part in text.split("##").map(str::trim) {
        if !body.is_empty() {
            body.push_str("\\()");
        }
        for piece in part.split_inclusive(|c| !word(c)) {
            let name = piece.trim_end_matches(|c| !word(c));
            let after = piece.get(name.len()..).unwrap_or_default();
            let is_arg = names.contains(name);
            let in_quotes = is_arg && body.ends_with('#');
            if in_quotes {
                body.pop();
                body.push('"');
            }
            body.extend(is_arg.then_some('\\'));
            body.push_str(name);
            body.extend(in_quotes.then_some('"'));
            body.push_str(after);
        }
    }
    let kind = given.map_or(Kind::Name, |_| Kind::Call);
    Some(Macro {
        name: name.into(),
        kind,
        args,
        takes_any,
        body,
        file: String::new(),
        writes_numbers: false,
        joins: false,
    })
}

/// `__VA_OPT__(text)` as `text`: a build that leaves it out has nothing more to find.
fn without_options(text: &str) -> Cow<'_, str> {
    const OPTION: &str = "__VA_OPT__";
    if !text.contains(OPTION) {
        return text.into();
    }
    let mut parts = text.split(OPTION);
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let part = part.trim_start();
        let end = closes(part).filter(|_| part.starts_with('('));
        let inside = end.and_then(|end| part.get(1..end));
        out.push_str(inside.unwrap_or_default());
        out.push_str(end.map_or(part, |end| part.get(end + 1..).unwrap_or_default()));
    }
    out.into()
}

/// A macro's text with what it is given in place.
#[derive(Debug, Default)]
pub(super) struct Filled {
    pub text: String,
    /// Each place where two parts may have become one name.
    seams: Vec<usize>,
    /// Whether a number only the assembler counts is in it, shown as 0.
    pub counts: bool,
}

impl Filled {
    /// Each name put together from parts.
    pub fn joined(&self) -> impl Iterator<Item = &str> {
        let bytes = self.text.as_bytes();
        let word = |at: usize| bytes.get(at).is_some_and(|b| is_word(*b));
        let mut last = 0;
        self.seams.iter().filter_map(move |seam| {
            if *seam < last || !word(*seam) || !seam.checked_sub(1).is_some_and(word) {
                return None;
            }
            let start = (0..*seam).rev().take_while(|at| word(*at)).last()?;
            last = (*seam..bytes.len())
                .find(|at| !word(*at))
                .unwrap_or(bytes.len());
            self.text.get(start..last)
        })
    }
}

/// Puts each `\arg` in place. One nobody knows stays, and so counts as unclear.
/// `value` is also told whether the argument is joined to what is next to it.
pub(super) fn fill<'v>(
    body: &str,
    value: &mut dyn FnMut(&str, bool) -> Option<Cow<'v, str>>,
) -> Filled {
    let mut parts = body.split('\\').peekable();
    let mut out = Filled::default();
    out.text.push_str(parts.next().unwrap_or_default());
    let mut after_join = false;
    while let Some(part) = parts.next() {
        if let Some(rest) = part.strip_prefix("()") {
            out.seams.push(out.text.len());
            out.text.push_str(rest);
            after_join = rest.is_empty();
            continue;
        }
        let end = part.bytes().position(|b| !is_word(b)).unwrap_or(part.len());
        let (name, rest) = part.split_at_checked(end).unwrap_or((part, ""));
        let joins_next = rest.is_empty() && parts.peek().is_some_and(|next| next.starts_with("()"));
        // The count of macros used so far is some number.
        let count = rest.strip_prefix(['@', '+']).filter(|_| name.is_empty());
        out.seams.push(out.text.len());
        match (count, value(name, after_join || joins_next)) {
            (Some(_), _) => {
                out.counts = true;
                out.text.push('0');
            }
            (None, Some(value)) => out.text.push_str(&value),
            (None, None) => {
                out.text.push('\\');
                out.text.push_str(name);
            }
        }
        out.seams.push(out.text.len());
        out.text.push_str(count.unwrap_or(rest));
        after_join = false;
    }
    out
}

/// The same body, with a backslash before each argument that is named without one.
pub(super) fn with_marks(found: &Macro) -> String {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let names: BTreeSet<_> = found.args.iter().map(|arg| arg.name.as_str()).collect();
    let mut out = String::with_capacity(found.body.len());
    for piece in found.body.split_inclusive(|c| !word(c)) {
        let name = piece.trim_end_matches(|c| !word(c));
        let marked = out.ends_with('\\');
        let is_arg = !name.is_empty() && names.contains(name);
        out.extend((is_arg && !marked).then_some('\\'));
        out.push_str(piece);
    }
    out
}

/// Each line, with those that share one apart, and each with the mark it ends with.
pub(super) fn pieces(masked: &str) -> impl Iterator<Item = &str> {
    masked.split_inclusive(['\n', ';'])
}

/// Each `.macro name a:req, b=0, rest:vararg`. Comments are blank in `masked`.
pub(super) fn definitions(masked: &str) -> Vec<Macro> {
    let (mut all, mut open, mut inside): (_, Option<Macro>, _) = (Vec::new(), None, 0_usize);
    for piece in pieces(masked) {
        let word = first_word(piece).0;
        match (word, &mut open) {
            (".macro", None) => open = Some(definition(piece)),
            (".endm", Some(_)) if inside == 0 => all.extend(open.take()),
            (_, Some(open)) => {
                inside += usize::from(word == ".macro");
                inside = inside.saturating_sub(usize::from(word == ".endm"));
                open.body.push_str(piece);
            }
            _ => {}
        }
    }
    all.extend(open);
    for found in all.iter_mut().filter(|found| found.body.contains('&')) {
        let names: BTreeSet<_> = found.args.iter().map(|arg| arg.name.as_str()).collect();
        found.body = with_backslashes(&found.body, &|name| names.contains(name));
    }
    all
}

/// The same text with `&name&` as `\name\()`, which mean the same.
pub(super) fn with_backslashes(body: &str, is_arg: &dyn Fn(&str) -> bool) -> String {
    let mut parts = body.split('&');
    let mut out = parts.next().unwrap_or_default().to_string();
    let mut closes = false;
    for part in parts {
        let end = part.bytes().position(|b| !is_word(b)).unwrap_or(part.len());
        let (name, rest) = part.split_at_checked(end).unwrap_or((part, ""));
        if is_arg(name) {
            out.push_str(&format!("\\{name}\\(){rest}"));
            closes = rest.is_empty();
            continue;
        }
        out.extend((!std::mem::take(&mut closes)).then_some('&'));
        out.push_str(part);
    }
    out
}

fn definition(piece: &str) -> Macro {
    let (_, rest) = first_word(piece);
    let rest = rest.trim().trim_end_matches(';');
    // A name still to be filled in is kept, so whoever uses it is told.
    let end = rest.find([' ', '\t', ',', '(']).unwrap_or(rest.len());
    let (name, rest) = rest.split_at_checked(end).unwrap_or((rest, ""));
    let rest = rest.trim().trim_start_matches(',').trim();
    let inside = rest.strip_prefix('(').and_then(|r| r.strip_suffix(')'));
    let mut takes_any = false;
    let args = split_args(inside.unwrap_or(rest)).into_iter();
    let args = args.filter(|arg| !arg.is_empty()).map(|arg| {
        let (named, default) = arg.split_once('=').unwrap_or((arg, ""));
        let (name, how) = named.split_once(':').unwrap_or((named, ""));
        takes_any |= how.trim().eq_ignore_ascii_case("vararg");
        Arg {
            name: name.trim().into(),
            optional: !how.trim().eq_ignore_ascii_case("req"),
            default: unquoted(default).into(),
        }
    });
    let args = args.collect();
    Macro {
        name: name.into(),
        kind: Kind::Assembler,
        args,
        takes_any,
        body: String::new(),
        file: String::new(),
        writes_numbers: false,
        joins: false,
    }
}

/// The same length, with what macros hold blanked out: it does nothing until one is used.
pub(super) fn without_macros(masked: &str) -> String {
    let mut inside = 0_usize;
    let mut out = String::with_capacity(masked.len());
    for piece in pieces(masked) {
        let word = first_word(piece).0;
        let starts = word == ".macro";
        if !starts && inside == 0 {
            out.push_str(piece);
            continue;
        }
        inside += usize::from(starts);
        inside -= usize::from(word == ".endm");
        let keep = |b: u8| {
            if matches!(b, b'\n' | b'\r') {
                b as char
            } else {
                ' '
            }
        };
        out.extend(piece.bytes().map(keep));
    }
    out
}
