//! What a command does once the assembler macros it goes through are written out.

use std::collections::BTreeMap;

use super::commands::{statements, Command};
use super::labels::{first_word, mask_uses, ScriptFile};

/// How many commands one line may stand for before it counts as unclear.
const MOST_CALLS: usize = 400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Macro {
    pub name: String,
    pub args: Vec<Arg>,
    pub takes_any: bool,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Arg {
    pub name: String,
    pub optional: bool,
    default: String,
}

/// A command with its arguments in the macro's order. One left out at the end isn't there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Call {
    pub name: String,
    pub args: Vec<String>,
    /// What the macro calls each argument, when its definition is known.
    pub names: Vec<String>,
}

/// Every macro in these files.
#[derive(Debug, Default)]
pub(super) struct Macros(BTreeMap<String, Macro>);

impl Macros {
    pub fn of(files: &[ScriptFile]) -> Self {
        let all = files.iter().flat_map(|f| definitions(&mask_uses(&f.text)));
        Self(all.map(|m| (m.name.clone(), m)).collect())
    }

    /// Whether `test` holds for this command, or for one its macros write out.
    /// `test` gives `None` to look further in. What goes on too long counts as holding.
    pub fn any(&self, command: &Command<'_>, test: &mut impl FnMut(&Call) -> Option<bool>) -> bool {
        let mut left = vec![self.call(command.name, &command.args)];
        let mut seen = 0;
        while let Some(call) = left.pop() {
            seen += 1;
            match test(&call) {
                _ if seen > MOST_CALLS => return true,
                Some(true) => return true,
                Some(false) => continue,
                None => left.extend(self.written_out(&call)),
            }
        }
        false
    }

    fn call(&self, name: &str, given: &[&str]) -> Call {
        let known = self.0.get(name);
        let names: Vec<_> = known.map_or_else(Vec::new, |m| {
            m.args.iter().map(|arg| arg.name.clone()).collect()
        });
        let (mut args, mut at) = (Vec::<String>::new(), 0);
        for arg in given {
            let named = first_word(arg);
            let value = named.1.trim_start().strip_prefix('=');
            let value = value.filter(|v| !named.0.is_empty() && !v.starts_with('='));
            let place = names.iter().position(|n| *n == named.0);
            let (place, value) = match value {
                Some(value) if known.is_none() || place.is_some() => (place, value.trim()),
                _ => (None, *arg),
            };
            let place = place.unwrap_or_else(|| {
                at += 1;
                at - 1
            });
            if args.len() <= place {
                args.resize(place + 1, String::new());
            }
            if let Some(slot) = args.get_mut(place) {
                *slot = value.into();
            }
        }
        while args.last().is_some_and(String::is_empty) {
            args.pop();
        }
        Call {
            name: name.into(),
            args,
            names,
        }
    }

    fn written_out(&self, call: &Call) -> Vec<Call> {
        let Some(found) = self.0.get(&call.name) else {
            return Vec::new();
        };
        let value = |name: &str| {
            let n = found.args.iter().position(|arg| arg.name == name)?;
            let given = call.args.get(n).filter(|given| !given.is_empty());
            Some(given.unwrap_or(&found.args.get(n)?.default).as_str())
        };
        let body = fill_in(&found.body, value);
        let lines = statements(&body).map(first_word);
        lines
            .filter(|(name, _)| !name.is_empty())
            .map(|(name, rest)| self.call(name, &split_args(rest)))
            .collect()
    }
}

pub(super) fn split_args(rest: &str) -> Vec<&str> {
    if rest.contains(',') {
        rest.split(',').map(str::trim).collect()
    } else {
        rest.split_whitespace().collect()
    }
}

/// Puts each `\arg` in place. One nobody knows stays, and so counts as unclear.
fn fill_in<'v>(body: &str, value: impl Fn(&str) -> Option<&'v str>) -> String {
    let mut parts = body.split('\\');
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        if let Some(rest) = part.strip_prefix("()") {
            out.push_str(rest);
            continue;
        }
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let end = part.find(|c| !word(c)).unwrap_or(part.len());
        let (name, rest) = part.split_at_checked(end).unwrap_or((part, ""));
        match value(name) {
            Some(value) => out.push_str(value),
            None => {
                out.push('\\');
                out.push_str(name);
            }
        }
        out.push_str(rest);
    }
    out
}

/// Each `.macro name a:req, b=0, rest:vararg`. Comments are blank in `masked`.
pub(super) fn definitions(masked: &str) -> Vec<Macro> {
    let (mut all, mut open): (_, Option<Macro>) = (Vec::new(), None);
    for line in masked.split_inclusive('\n') {
        if let Some(new) = definition(line) {
            all.extend(open.replace(new));
        } else if first_word(line).0 == ".endm" {
            all.extend(open.take());
        } else if let Some(open) = &mut open {
            open.body.push_str(line);
        }
    }
    all.extend(open);
    all
}

fn definition(line: &str) -> Option<Macro> {
    let (word, rest) = first_word(line);
    if word != ".macro" {
        return None;
    }
    let (name, rest) = first_word(rest);
    let mut found = Macro {
        name: name.into(),
        args: Vec::new(),
        takes_any: false,
        body: String::new(),
    };
    for word in rest.split([',', ' ', '\t', '\r', '\n']) {
        if word.is_empty() {
            continue;
        }
        found.takes_any |= word.ends_with(":vararg");
        if !word.ends_with(":vararg") {
            let end = word.find([':', '=']).unwrap_or(word.len());
            let default = word.split_once('=').map_or("", |(_, value)| value);
            found.args.push(Arg {
                name: word.get(..end).unwrap_or(word).into(),
                optional: !word.ends_with(":req"),
                default: default.into(),
            });
        }
    }
    Some(found)
}

/// The same length, with what macros hold blanked out: it does nothing until one is used.
pub(super) fn without_macros(masked: &str) -> String {
    let mut inside = false;
    let lines = masked.split_inclusive('\n').map(|line| {
        let starts = first_word(line).0 == ".macro";
        let hidden = inside || starts;
        inside = (inside || starts) && first_word(line).0 != ".endm";
        if hidden {
            let keep = |b: u8| {
                if matches!(b, b'\n' | b'\r') {
                    b as char
                } else {
                    ' '
                }
            };
            line.bytes().map(keep).collect()
        } else {
            line.to_string()
        }
    });
    lines.collect()
}
