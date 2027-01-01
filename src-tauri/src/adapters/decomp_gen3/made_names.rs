//! Names that nobody writes down, because a macro puts them together out of parts.

use std::collections::{BTreeMap, BTreeSet};

use super::c_scan::is_word;
use super::c_uses::Texts;
use super::commands::Commands;
use super::labels::words;
use super::macro_calls::{Found, Macros};
use super::macro_text::without_macros;
use super::write_out::Writer;

#[derive(Debug, Default)]
pub(super) struct MadeNames {
    /// Each name, and the file whose macro makes it.
    names: BTreeMap<String, String>,
    /// The same for names with a number in them that only the assembler counts, without it.
    counted: BTreeMap<String, String>,
    /// Uses that couldn't be written out, and their files.
    unclear: Vec<(String, String)>,
    /// The text that macros put next to what they are given.
    parts: BTreeSet<String>,
}

impl MadeNames {
    pub fn find(texts: &Texts, macros: &Macros) -> Self {
        let (wanted, parts) = macros.joining();
        let mut made = Self {
            parts: parts.into_iter().map(String::from).collect(),
            ..Self::default()
        };
        for file in &texts.scripts.files {
            made.add_script(macros, &wanted, &file.path, &file.masked);
        }
        if wanted.iter().any(|name| macros.in_c(name).is_some()) {
            let quick = Quick::of(&wanted);
            for (path, text) in &texts.c {
                if !path.ends_with(".json") {
                    made.add_c(macros, &wanted, &quick, path, text);
                }
            }
        }
        made
    }

    pub fn has(&self, name: &str) -> bool {
        self.names.contains_key(name)
    }

    /// The file that makes this name, or that may do.
    pub fn maker(&self, macros: &Macros, name: &str) -> Option<&str> {
        let known = self.names.get(name).map(String::as_str);
        let known = known.or_else(|| {
            let counted = self.counted.get(&without_numbers(name));
            counted.map(String::as_str)
        });
        known.or_else(|| {
            let mut unclear = self.unclear.iter();
            let found = unclear.find(|(text, _)| {
                let given = macros.words_behind(text);
                given.is_none_or(|given| {
                    is_made_of(name, &|part| {
                        given.contains(part) || self.parts.contains(part)
                    })
                })
            });
            found.map(|(_, file)| file.as_str())
        })
    }

    /// Each name like this that is put together somewhere.
    pub fn starting_with<'m>(&'m self, prefix: &'m str) -> impl Iterator<Item = &'m str> {
        let from = self.names.range(prefix.to_string()..);
        from.map(|(name, _)| name.as_str())
            .take_while(move |name| name.starts_with(prefix))
    }

    fn add(&mut self, writer: Writer<'_>, text: String, unclear: bool, macros: &Macros) {
        // Without any work left the whole edit is said to be unclear.
        if unclear && !macros.budget.ran_out() {
            self.unclear.push((text, writer.file.into()));
        }
        for (name, file) in writer.joined.into_iter().flatten() {
            if writer.counts {
                let shown = without_numbers(&name);
                self.counted.entry(shown).or_insert_with(|| file.into());
            }
            self.names.entry(name).or_insert_with(|| file.into());
        }
    }

    fn add_script(&mut self, macros: &Macros, wanted: &BTreeSet<String>, path: &str, masked: &str) {
        let text = without_macros(masked);
        let mut writer = writer(macros, path);
        macros.budget.start();
        let text = writer.unrolled(&text).into_owned();
        let unclear = writer.unclear;
        self.add(writer, String::new(), unclear, macros);
        if wanted.is_empty() {
            return;
        }
        let is_wanted =
            |word: &str| wanted.contains(word) || wanted.contains(&word.to_ascii_lowercase());
        for command in Commands::read(path, &text).all {
            let given = || command.args.iter().flat_map(|arg| words(arg));
            if !is_wanted(command.name) && !given().any(is_wanted) {
                continue;
            }
            let mut writer = self::writer(macros, path);
            let found = macros.each(&mut writer, &command, &mut |_| None);
            let text = format!("{} {}", command.name, command.args.join(", "));
            self.add(writer, text, found == Found::Unclear, macros);
        }
    }

    fn add_c(
        &mut self,
        macros: &Macros,
        wanted: &BTreeSet<String>,
        quick: &Quick,
        path: &str,
        text: &str,
    ) {
        let is_call = |name: &str| macros.in_c(name).is_some();
        // How many brackets are open, and where the outermost macro starts: any, and a wanted one.
        let (mut open, mut outer, mut from) = (0_usize, None, None::<(usize, usize)>);
        let mut last = None::<(usize, &str)>;
        let mut add = |start: usize, end: usize| {
            let used = text.get(start..end).unwrap_or_default();
            macros.budget.start();
            let mut writer = writer(macros, path);
            writer.in_c(used);
            let unclear = writer.unclear;
            self.add(writer, used.into(), unclear, macros);
        };
        for (at, end) in code(text) {
            let word = text.get(at..end).unwrap_or_default();
            match word.as_bytes() {
                [b'('] => {
                    let (start, name) = last.take().unwrap_or((at, ""));
                    if outer.is_none() && is_call(name) {
                        outer = Some((start, open));
                    }
                    open += 1;
                }
                [b')'] => {
                    open = open.saturating_sub(1);
                    outer = outer.filter(|(_, deep)| *deep < open);
                    if let Some((start, _)) = from.filter(|(_, deep)| open <= *deep) {
                        add(start, end);
                        from = None;
                    }
                    last = None;
                }
                [b';'] if from.is_none() => (open, outer) = (0, None),
                [b, ..] if is_word(*b) => {
                    last = Some((at, word));
                    if from.is_some() || !quick.may_have(word) || !wanted.contains(word) {
                        continue;
                    }
                    let rest = text.get(end..).unwrap_or_default();
                    let calls = rest.trim_start().starts_with('(');
                    from = outer.or(calls.then_some((at, open)));
                    if from.is_none() {
                        add(at, end);
                    }
                }
                _ => last = None,
            }
        }
        // Brackets that are never closed can hold anything.
        if let Some((start, _)) = from {
            add(start, text.len());
        }
    }
}

fn writer<'m>(macros: &'m Macros, path: &'m str) -> Writer<'m> {
    let mut writer = Writer::new(macros, path, true);
    writer.joined = Some(Vec::new());
    writer
}

/// Tells most words from the wanted ones by their ends alone.
struct Quick(Vec<bool>);

impl Quick {
    fn place(word: &str) -> usize {
        let ends = (word.bytes().next(), word.bytes().next_back());
        let (first, last) = (ends.0.unwrap_or(0), ends.1.unwrap_or(0));
        usize::from(first) << 8 | usize::from(last)
    }

    fn of(wanted: &BTreeSet<String>) -> Self {
        let mut all = vec![false; 1 << 16];
        for place in wanted.iter().map(|name| Self::place(name)) {
            if let Some(slot) = all.get_mut(place) {
                *slot = true;
            }
        }
        Self(all)
    }

    fn may_have(&self, word: &str) -> bool {
        self.0.get(Self::place(word)).copied().unwrap_or(false)
    }
}

/// Where each word and mark of C code is, without comments, quoted text and `#` lines.
fn code(text: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    let bytes = text.as_bytes();
    let (mut at, mut fresh) = (0, true);
    std::iter::from_fn(move || loop {
        let byte = *bytes.get(at)?;
        let rest = bytes.get(at..).unwrap_or_default();
        let start = at;
        at += match rest {
            [b'\n', ..] => {
                fresh = true;
                1
            }
            [b, ..] if b.is_ascii_whitespace() => 1,
            [b'/', b'*', ..] => {
                let end = text.get(at + 2..).and_then(|rest| rest.find("*/"));
                end.map_or(rest.len(), |end| end + 4)
            }
            [b'/', b'/', ..] => line_end(rest),
            [b'#', ..] if fresh => line_end(rest),
            [b'"' | b'\'', ..] => quoted_end(rest),
            _ => {
                fresh = false;
                let word = rest.iter().take_while(|b| is_word(**b)).count();
                at += word.max(1);
                if word > 0 || matches!(byte, b'(' | b')' | b';') {
                    return Some((start, at));
                }
                0
            }
        };
    })
}

/// Where a line ends, with the ones a backslash joins to it.
fn line_end(rest: &[u8]) -> usize {
    let mut before = (0, 0);
    let end = rest.iter().position(|b| {
        let joined = before.1 == b'\\' || (before.1 == b'\r' && before.0 == b'\\');
        before = (before.1, *b);
        *b == b'\n' && !joined
    });
    end.unwrap_or(rest.len())
}

fn quoted_end(rest: &[u8]) -> usize {
    let quote = rest.first().copied();
    let mut escaped = false;
    let end = rest.iter().skip(1).position(|b| {
        let ends = !escaped && (Some(*b) == quote || *b == b'\n');
        escaped = *b == b'\\' && !escaped;
        ends
    });
    end.map_or(rest.len(), |end| end + 2)
}

/// The same name whatever its numbers are.
fn without_numbers(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for letter in name.chars() {
        let shown = if letter.is_ascii_digit() { '0' } else { letter };
        if shown != '0' || !out.ends_with('0') {
            out.push(shown);
        }
    }
    out
}

/// Whether a name is two or more of these parts, one after the other.
fn is_made_of(name: &str, known: &dyn Fn(&str) -> bool) -> bool {
    let mut starts = BTreeSet::from([0]);
    for end in 1..=name.len() {
        let whole = |from: &usize| *from == 0 && end == name.len();
        let part = |from: &usize| name.get(*from..end).is_some_and(known);
        if starts.iter().any(|from| !whole(from) && part(from)) {
            starts.insert(end);
        }
    }
    starts.contains(&name.len())
}
