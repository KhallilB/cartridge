//! The script commands this folder defines, read from its assembler macros.

use super::commands::statements;
use super::labels::{conditions, first_word, mask_uses};
use super::problem::{problem, Details};
use super::source::Source;
use crate::adapters::gen3_script::GEN3_OPCODE_SPECS;
use crate::sdk::{AuthoringDiagnostic, WorkspaceResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Macro {
    name: String,
    /// Each argument's name, and whether it can be left out.
    args: Vec<(String, bool)>,
    takes_any: bool,
    /// A script always stops at the end of it.
    ends: bool,
}

#[derive(Debug, Clone)]
pub(super) struct Macros {
    path: &'static str,
    all: Vec<Macro>,
}

impl Macros {
    pub fn load(source: &Source<'_>, path: &'static str) -> WorkspaceResult<Self> {
        let masked = mask_uses(&source.read(path)?);
        let mut macros = Self {
            path,
            all: Vec::new(),
        };
        macros.add(&masked);
        Ok(macros)
    }

    /// Also knows the macros a script file defines for itself. `masked` is from `mask_uses`.
    pub fn with(&self, masked: &str) -> Self {
        let mut all = self.clone();
        all.add(masked);
        all
    }

    fn add(&mut self, masked: &str) {
        let mut open: Option<Macro> = None;
        let mut has_if = false;
        for line in masked.lines() {
            if let Some(new) = definition(line) {
                self.all.extend(open.replace(new));
                has_if = false;
            } else if first_word(line).0 == ".endm" {
                self.all.extend(open.take());
            } else if let Some(open) = &mut open {
                has_if |= conditions(line) > 0;
                for (word, _) in statements(line).map(first_word).filter(puts_something) {
                    has_if |= word.starts_with(".if");
                    open.ends = !has_if && self.ends(word);
                }
            }
        }
        self.all.extend(open);
    }

    /// Whether a script always stops at this command.
    pub fn ends(&self, name: &str) -> bool {
        const ENDINGS: &[&str] = &["gotostd", "gotobeatenscript", "gotopostbattlescript"];
        let mut specs = GEN3_OPCODE_SPECS.iter();
        ENDINGS.contains(&name)
            || specs.any(|spec| spec.terminates_block && spec.mnemonic == name)
            || self.find(name).is_some_and(|found| found.ends)
    }

    pub fn find(&self, name: &str) -> Option<&Macro> {
        self.all.iter().find(|m| m.name == name)
    }

    /// Refuses a command this folder lacks, or one that takes other arguments here.
    pub fn check(
        &self,
        field: &str,
        name: &str,
        args: usize,
    ) -> Result<(), Box<AuthoringDiagnostic>> {
        let Some(found) = self.find(name) else {
            let message = format!("This folder's scripts have no command called {name}.");
            let fix = format!("Leave it out, or define it in {}.", self.path);
            let missing = problem("SCRIPT_COMMAND_MISSING", Some(field), message, fix);
            return Err(Box::new(missing.with("command", name)));
        };
        let needed = found.args.iter().filter(|(_, optional)| !optional).count();
        if args >= needed && (found.takes_any || args <= found.args.len()) {
            return Ok(());
        }
        let message = format!("{name} takes other arguments in this folder than Cartridge knows.");
        let fix = "Write this part of the script by hand.";
        Err(Box::new(
            problem("SCRIPT_COMMAND_DIFFERS", Some(field), message, fix).with("command", name),
        ))
    }
}

impl Macro {
    pub fn needed_args(&self) -> impl Iterator<Item = &str> {
        self.args
            .iter()
            .filter(|(_, optional)| !optional)
            .map(|(name, _)| name.as_str())
    }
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

/// `.macro name a:req, b=0, rest:vararg`
fn definition(line: &str) -> Option<Macro> {
    let (word, rest) = first_word(line);
    if word != ".macro" {
        return None;
    }
    let (name, rest) = first_word(rest);
    let words = rest
        .split([',', ' ', '\t'])
        .map(str::trim)
        .filter(|w| !w.is_empty());
    let mut found = Macro {
        name: name.into(),
        args: Vec::new(),
        takes_any: false,
        ends: false,
    };
    for word in words {
        if word.ends_with(":vararg") {
            found.takes_any = true;
        } else {
            let end = word.find([':', '=']).unwrap_or(word.len());
            let name = word.get(..end).unwrap_or(word);
            found.args.push((name.into(), !word.ends_with(":req")));
        }
    }
    Some(found)
}
