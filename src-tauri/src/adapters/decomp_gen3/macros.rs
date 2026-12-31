//! The script commands this folder defines, read from its assembler macros.

use super::labels::{first_word, mask_asm};
use super::problem::{problem, Details};
use super::source::Source;
use crate::sdk::{AuthoringDiagnostic, WorkspaceResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Macro {
    name: String,
    /// Each argument's name, and whether it can be left out.
    args: Vec<(String, bool)>,
    takes_any: bool,
}

#[derive(Debug)]
pub(super) struct Macros {
    path: &'static str,
    all: Vec<Macro>,
}

impl Macros {
    pub fn load(source: &Source<'_>, path: &'static str) -> WorkspaceResult<Self> {
        let masked = mask_asm(&source.read(path)?);
        let all = masked.lines().filter_map(definition).collect();
        Ok(Self { path, all })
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
