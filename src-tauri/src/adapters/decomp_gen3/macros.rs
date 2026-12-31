//! The script commands this folder defines, read from its assembler macros.

use super::commands::statements;
use super::labels::{conditions, first_word, mask_uses};
use super::macro_calls::{definitions, Macro as Definition};
use super::problem::{problem, Details};
use super::source::Source;
use crate::adapters::gen3_script::GEN3_OPCODE_SPECS;
use crate::sdk::{AuthoringDiagnostic, WorkspaceResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Macro {
    found: Definition,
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
        for found in definitions(masked) {
            let (mut ends, mut has_if) = (false, false);
            for line in found.body.lines() {
                has_if |= conditions(line) > 0;
                for (word, _) in statements(line).map(first_word).filter(puts_something) {
                    has_if |= word.starts_with(".if");
                    ends = !has_if && self.ends(word);
                }
            }
            self.all.push(Macro { found, ends });
        }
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
        self.all.iter().find(|m| m.found.name == name)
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
        let most = found.found.args.len();
        if args >= found.needed_args().count() && (found.found.takes_any || args <= most) {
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
        let needed = self.found.args.iter().filter(|arg| !arg.optional);
        needed.map(|arg| arg.name.as_str())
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
