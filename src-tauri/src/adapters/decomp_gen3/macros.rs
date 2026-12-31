//! The script commands this folder defines, read from its assembler macros.

use super::labels::mask_uses;
use super::macro_calls::{definitions, Macro};
use super::problem::{problem, Details};
use super::source::Source;
use crate::sdk::{AuthoringDiagnostic, WorkspaceResult};

#[derive(Debug, Clone)]
pub(super) struct Macros {
    path: &'static str,
    all: Vec<Macro>,
}

impl Macros {
    pub fn load(source: &Source<'_>, path: &'static str) -> WorkspaceResult<Self> {
        let all = definitions(&mask_uses(&source.read(path)?));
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
        let most = found.args.len();
        if args >= found.needed_args().count() && (found.takes_any || args <= most) {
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
        let needed = self.args.iter().filter(|arg| !arg.optional);
        needed.map(|arg| arg.name.as_str())
    }
}
