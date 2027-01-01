//! Writes macros out, C ones first and then the assembler's, as a build would.

use std::borrow::Cow;

use super::c_scan::is_word;
use super::commands::{closes, command, statements};
use super::labels::first_word;
use super::macro_calls::{Call, Macros};
use super::macro_text::{
    definitions, fill, pieces, split_args, unquoted, with_backslashes, without_macros, Filled,
    Kind, Macro,
};

/// How many macros inside each other are written out.
const MOST_DEEP: usize = 40;
/// How many ways one text may be written, when macros have several meanings.
const MOST_WAYS: usize = 16;

/// Writes out the text of one file.
pub(super) struct Writer<'m> {
    macros: &'m Macros,
    /// The file of the text, or of the macro it is from.
    pub file: &'m str,
    /// Whether a name for a plain number or another name is written out too.
    pub every_name: bool,
    deep: usize,
    /// The C macros the text is from, which don't write themselves out again.
    inside: Vec<&'m str>,
    /// Something couldn't be written out in full.
    pub unclear: bool,
    /// Each name put together from parts, and the file that does it. `None` when nobody asked.
    pub joined: Option<Vec<(String, &'m str)>>,
    /// Whether a 0 in what was joined can stand for any number.
    pub counts: bool,
    /// Each macro the text makes.
    pub made: Vec<Macro>,
}

impl<'m> Writer<'m> {
    pub fn new(macros: &'m Macros, file: &'m str, every_name: bool) -> Self {
        Self {
            macros,
            file,
            every_name,
            deep: 0,
            inside: Vec::new(),
            unclear: false,
            joined: None,
            counts: false,
            made: Vec::new(),
        }
    }

    /// Takes work from the edit's budget. Without any left, the text stays as it is.
    fn spend(&mut self, letters: usize) -> bool {
        let enough = self.macros.budget.spend(letters);
        self.unclear |= !enough;
        enough
    }

    /// Whether there is work left to put these arguments in place.
    fn fits(&mut self, found: &Macro, args: &[String]) -> bool {
        let letters = args.iter().map(String::len).sum::<usize>() + found.args.len();
        let times = found.body.matches('\\').count();
        self.spend(found.body.len() + letters.saturating_mul(times))
    }

    fn keep(&mut self, filled: Filled) -> String {
        self.counts |= filled.counts;
        if let Some(joined) = &mut self.joined {
            joined.extend(filled.joined().map(|name| (name.to_string(), self.file)));
        }
        filled.text
    }

    /// A file's text with each list and repeated part written out, and whether that is all of it.
    pub fn file(macros: &'m Macros, path: &'m str, text: &str) -> (String, bool) {
        macros.budget.start();
        let mut writer = Self::new(macros, path, false);
        (writer.unrolled(text).into_owned(), !writer.unclear)
    }

    /// The text with each list and repeated part written out.
    pub fn unrolled<'t>(&mut self, text: &'t str) -> Cow<'t, str> {
        if !text.contains(".irp") && !text.contains(".rept") {
            return text.into();
        }
        // The text of a file itself is read once.
        if self.deep > 0 && (self.deep >= MOST_DEEP || !self.spend(text.len())) {
            self.unclear = true;
            return text.into();
        }
        let mut out = String::with_capacity(text.len());
        let (mut block, mut inside) = (None::<(&str, String)>, 0_usize);
        for piece in pieces(text) {
            let word = first_word(piece).0;
            let starts = matches!(word, ".irp" | ".irpc" | ".rept");
            match &mut block {
                None if starts => block = Some((piece, String::new())),
                None => out.push_str(piece),
                Some(_) if word == ".endr" && inside == 0 => {
                    let block = block.take();
                    out.extend(block.map(|(head, body)| self.repeated(head, &body)));
                    out.push('\n');
                }
                Some((_, body)) => {
                    inside += usize::from(starts);
                    inside = inside.saturating_sub(usize::from(word == ".endr"));
                    body.push_str(piece);
                }
            }
        }
        // One that is never closed is as unclear as what it holds.
        out.extend(block.map(|(head, body)| self.repeated(head, &body)));
        out.into()
    }

    fn repeated(&mut self, head: &str, body: &str) -> String {
        let (_, rest) = first_word(head.trim().trim_end_matches(';'));
        let all = split_args(rest);
        let (Some(name), given) = (all.first(), all.get(1..).unwrap_or_default()) else {
            return self.repeat(body);
        };
        let mut letters: Vec<_> = match first_word(head).0 {
            ".rept" => return self.repeat(body),
            ".irpc" => given.iter().flat_map(|g| unquoted(g).split("")).collect(),
            _ => given.iter().map(|given| unquoted(given)).collect(),
        };
        let body = with_backslashes(body, &|arg| arg == *name);
        letters.retain(|given| !given.is_empty());
        if letters.is_empty() {
            // The assembler still writes the lines once.
            letters.push("");
        }
        let mut out = String::new();
        let times = body.matches('\\').count();
        for given in letters {
            if !self.spend(body.len() + given.len() * times) {
                break;
            }
            let filled = fill(&body, &mut |arg, _| (arg == *name).then(|| given.into()));
            let text = self.keep(filled);
            out.push_str(&self.again(&text));
            out.push('\n');
        }
        out
    }

    /// Lines that are the same each time, apart from a count.
    fn repeat(&mut self, body: &str) -> String {
        if !body.contains("\\+") {
            return self.again(body);
        }
        let filled = fill(body, &mut |_, _| None);
        let text = self.keep(filled);
        self.again(&text)
    }

    /// The lines of a list, which can hold another one.
    fn again(&mut self, text: &str) -> String {
        self.deep += 1;
        let text = self.unrolled(text).into_owned();
        self.deep -= 1;
        text
    }

    /// Each way a build may write this text once its C macros are written out.
    pub fn in_c(&mut self, text: &str) -> Vec<String> {
        let names = &self.macros.opens;
        let mut all = super::labels::words(text);
        let first = first_word(text).0;
        let has = match self.every_name {
            true => all.any(|word| self.macros.in_c(word).is_some()),
            false => all.any(|word| names.contains(word)) || self.macros.in_c(first).is_some(),
        };
        if !has {
            return vec![text.into()];
        }
        self.c_text(text, true)
    }

    /// `leads` when the text starts a line, where any name can stand for a command.
    fn c_text(&mut self, text: &str, leads: bool) -> Vec<String> {
        if self.deep >= MOST_DEEP || !self.spend(text.len()) {
            self.unclear = true;
            return vec![text.into()];
        }
        self.deep += 1;
        let mut ways = vec![String::with_capacity(text.len())];
        let (mut rest, mut first) = (text, leads);
        while !rest.is_empty() {
            let end = match rest.as_bytes() {
                [b'"', inside @ ..] => {
                    let mut before = 0;
                    let close = inside.iter().position(|b| {
                        let closes = *b == b'"' && before != b'\\';
                        before = *b;
                        closes
                    });
                    close.map_or(rest.len(), |at| at + 2)
                }
                [b, ..] if is_word(*b) => {
                    let end = rest.bytes().position(|b| !is_word(b));
                    end.unwrap_or(rest.len())
                }
                _ => {
                    let end = rest.bytes().position(|b| is_word(b) || b == b'"');
                    end.unwrap_or(rest.len())
                }
            };
            let (word, after) = rest.split_at_checked(end).unwrap_or((rest, ""));
            let (mut new, used) = self.c_word(word, after, first);
            rest = after.get(used..).unwrap_or_default();
            first &= word.trim().is_empty();
            if new.is_empty() {
                new.push(word.into());
            }
            if new.len() > 1 && ways.len() * new.len() > MOST_WAYS {
                self.unclear = true;
                new.truncate(1);
            }
            let letters = ways.iter().map(String::len).sum::<usize>();
            if new.len() > 1 && !self.spend(letters * new.len()) {
                new.truncate(1);
            }
            if let [new] = new.as_slice() {
                ways.iter_mut().for_each(|way| way.push_str(new));
            } else {
                let each = ways
                    .iter()
                    .flat_map(|way| new.iter().map(move |new| way.clone() + new));
                ways = each.collect();
            }
        }
        self.deep -= 1;
        ways
    }

    /// Each way a word is written out, and how much of what follows goes with it.
    fn c_word(&mut self, word: &str, after: &str, leads: bool) -> (Vec<String>, usize) {
        let Some((name, all)) = self.macros.in_c(word) else {
            return (Vec::new(), 0);
        };
        if self.inside.contains(&name) {
            return (Vec::new(), 0);
        }
        let given = self.given(all, after);
        let used = given.as_ref().map_or(0, |(_, used)| *used);
        let shown = leads || self.every_name || self.macros.opens.contains(word);
        let mut ways = Vec::new();
        for found in all {
            let filled = match (found.kind, &given) {
                (Kind::Call, Some((args, _))) => self.c_filled(found, args),
                (Kind::Call, None) => continue,
                _ if !shown => continue,
                _ if !self.spend(found.body.len()) => break,
                _ => Some(fill(&found.body, &mut |_, _| None)),
            };
            let Some(filled) = filled else {
                break;
            };
            let from = std::mem::replace(&mut self.file, &found.file);
            let text = self.keep(filled);
            self.inside.push(name);
            let mut new = self.c_text(&text, leads);
            self.inside.pop();
            self.file = from;
            let rest = after.get(used..).unwrap_or_default();
            for way in &mut new {
                self.call_after(way, rest);
            }
            ways.extend(new);
        }
        ways.sort();
        ways.dedup();
        (ways, used)
    }

    /// What a C macro is given, and where that ends.
    fn given(&mut self, all: &[Macro], after: &str) -> Option<(Vec<String>, usize)> {
        let starts = after.trim_start();
        if !all.iter().any(|m| m.kind == Kind::Call) || !starts.starts_with('(') {
            return None;
        }
        let Some(end) = self.spend(starts.len()).then(|| closes(starts)).flatten() else {
            self.unclear = true;
            return None;
        };
        let args = commas(starts.get(1..end).unwrap_or_default());
        let used = after.len() - starts.len() + end + 1;
        Some((args.into_iter().map(String::from).collect(), used))
    }

    /// A C macro's text with what it is given, which is written out first unless it is joined.
    fn c_filled(&mut self, found: &'m Macro, args: &[String]) -> Option<Filled> {
        let shown = match self.macros.joins.contains(&found.name) {
            true => self.in_full(args),
            false => args.iter().map(|arg| self.one_way(arg)).collect(),
        };
        let fits = self.fits(found, args) && self.fits(found, &shown);
        fits.then(|| {
            fill(&found.body, &mut |name, joined| {
                found.given(if joined { args } else { &shown }, name)
            })
        })
    }

    /// Notes a macro whose name is made by another and whose brackets come after it.
    fn call_after(&mut self, way: &mut String, rest: &str) {
        let start = way
            .trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_')
            .len();
        let name = way.get(start..).unwrap_or_default().to_string();
        let calls = |(_, all): (&str, &[Macro])| all.iter().any(|m| m.kind == Kind::Call);
        let is_call =
            rest.trim_start().starts_with('(') && self.macros.in_c(&name).is_some_and(calls);
        if !is_call {
            return;
        }
        let (new, _) = self.c_word(&name, rest, false);
        way.truncate(start);
        way.push_str(new.first().map_or(&name, |new| new));
        self.unclear |= new.len() != 1;
    }

    /// Each command a macro writes, with its C macros written out.
    pub fn written_out(&mut self, call: &Call<'m>) -> Vec<Call<'m>> {
        let Some(found) = call.made else {
            return Vec::new();
        };
        self.file = &found.file;
        let args = self.worked_out(found, &call.args);
        let args = self.for_joining(found, &args);
        if !self.fits(found, &args) {
            return Vec::new();
        }
        let filled = fill(&found.body, &mut |name, _| found.given(&args, name));
        let mut text = self.keep(filled);
        if text.contains(".macro") {
            self.made.extend(definitions(&text));
            text = without_macros(&text);
        }
        let text = self.unrolled(&text).into_owned();
        self.commands(&text)
    }

    /// `%count` is the number it stands for, which nobody knows when it is joined to a name.
    fn worked_out<'a>(&mut self, found: &Macro, args: &'a [String]) -> Cow<'a, [String]> {
        if !args.iter().any(|arg| arg.starts_with('%')) {
            return args.into();
        }
        // The same number may also be used as it is.
        self.counts |= found.joins;
        self.unclear |= found.joins;
        let one = |arg: &String| match arg.strip_prefix('%') {
            Some(_) if found.joins => "0".into(),
            Some(sum) => sum.into(),
            None => arg.clone(),
        };
        args.iter().map(one).collect()
    }

    /// What a macro is given. A part of a name is what C makes of it, not the name for it.
    fn for_joining<'a>(&mut self, found: &Macro, args: &'a [String]) -> Cow<'a, [String]> {
        let is_c = |arg: &String| super::labels::words(arg).any(|w| self.macros.in_c(w).is_some());
        if !found.joins || self.every_name || !args.iter().any(is_c) {
            return args.into();
        }
        self.in_full(args).into()
    }

    /// Each text with every C name in it written out, as a part of a longer name has to be.
    fn in_full(&mut self, args: &[String]) -> Vec<String> {
        let every_name = std::mem::replace(&mut self.every_name, true);
        let all = args.iter().map(|arg| self.one_way(arg)).collect();
        self.every_name = every_name;
        all
    }

    fn one_way(&mut self, text: &str) -> String {
        let mut ways = self.c_text(text, false);
        self.unclear |= ways.len() > 1;
        ways.pop().unwrap_or_default()
    }

    /// The commands on these lines.
    pub fn commands(&mut self, text: &str) -> Vec<Call<'m>> {
        let mut all = Vec::new();
        for line in statements(text) {
            for way in self.in_c(line) {
                for line in statements(&way) {
                    let rest = first_word(line).1;
                    // Nobody knows which command `\what` is.
                    self.unclear |= rest.starts_with('\\') && !line.starts_with('.');
                    let calls = command(line).map(|c| self.macros.calls(&c));
                    all.extend(calls.into_iter().flatten());
                }
            }
        }
        all
    }
}

/// Splits at commas outside brackets and quotes, as C does.
fn commas(text: &str) -> Vec<&str> {
    let (mut depth, mut quoted, mut before) = (0_usize, false, ' ');
    let parts = text.split(|c| {
        let escaped = std::mem::replace(&mut before, c) == '\\';
        quoted ^= c == '"' && !escaped;
        depth += usize::from(c == '(' && !quoted);
        depth = depth.saturating_sub(usize::from(c == ')' && !quoted));
        c == ',' && depth == 0 && !quoted
    });
    parts.map(str::trim).collect()
}
