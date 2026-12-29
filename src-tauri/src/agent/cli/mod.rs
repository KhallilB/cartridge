pub mod chat;
pub mod claude;
pub mod codex;
pub mod process;

#[cfg(test)]
mod chat_tests;
#[cfg(test)]
mod claude_tests;
#[cfg(test)]
mod codex_tests;
#[cfg(test)]
mod process_tests;
#[cfg(test)]
mod tests;

use std::env::consts::EXE_SUFFIX;
use std::fs::{self, File};
use std::future::Future;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use crate::agent::config::AgentError;
use crate::agent::usage::{ChatUsage, PlanUsage};
use crate::mcp::outside_agents::{is_program, AgentPlaces};
use process::Launch;

/// What an agent calls Cartridge's tool server. The person may already have a `cartridge` one.
pub const SERVER_NAME: &str = "cartridge_chat";
const VERSION_LIMIT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CliKind {
    ClaudeCode,
    Codex,
    Agy,
    #[cfg(test)]
    Scripted,
}

impl CliKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Agy => "agy",
            #[cfg(test)]
            Self::Scripted => "scripted",
        }
    }

    pub fn program(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Codex => "codex",
            Self::Agy => "agy",
            #[cfg(test)]
            Self::Scripted => "scripted",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Billing {
    SignIn,
    ApiKey,
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AgentState {
    Ready {
        billing: Billing,
        sign_in_ends: Option<String>,
    },
    SignedOut,
    NotFound,
    Unusable {
        reason: String,
    },
    HelperMissing,
}

/// How hard a model thinks. Agents name others too: Codex's `ultra` hands work to other agents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effort {
    #[serde(rename = "none")]
    Off,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    /// `None` for a level Cartridge doesn't know, so that it is never offered.
    fn known(level: &Value) -> Option<Self> {
        Self::deserialize(level).ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentModel {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub efforts: Vec<Effort>,
    /// `None` if the agent names none that Cartridge knows.
    pub default_effort: Option<Effort>,
}

/// agy can't be kept to Cartridge's tools yet, so no screen or command may pick it.
pub fn choosable(cli: CliKind) -> Result<CliKind, AgentError> {
    match cli {
        CliKind::Agy => Err(AgentError::NotLimited(cli)),
        _ => Ok(cli),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CliAgent {
    pub kind: CliKind,
    pub state: AgentState,
    /// Empty still leaves the agent's default model.
    pub models: Vec<AgentModel>,
}

/// An agent that hangs or can't list models still gets an answer.
pub async fn look(
    kind: CliKind,
    limit: Duration,
    state: impl Future<Output = AgentState>,
    models: impl Future<Output = Result<Vec<AgentModel>, AgentError>>,
) -> CliAgent {
    let state = timeout(limit, state).await;
    let state = state.unwrap_or_else(|_| AgentState::Unusable {
        reason: format!("{} took too long to answer.", kind.name()),
    });
    // Asking starts the program again, which only a ready agent is worth.
    let models = match state {
        AgentState::Ready { .. } => timeout(limit, models).await.ok().and_then(Result::ok),
        _ => None,
    };
    let mut models = models.unwrap_or_default();
    // The window refuses the whole answer over one blank id or name.
    models.retain(|model| !model.id.trim().is_empty() && !model.name.trim().is_empty());
    CliAgent {
        kind,
        state,
        models,
    }
}

pub struct StartOptions {
    pub program: PathBuf,
    /// `mcp-stdio-shim`, to be started with `--manifest` and the next path.
    pub helper: PathBuf,
    /// Holds the chat's key. Pass its path on, never what is in it.
    pub manifest: PathBuf,
    pub model: Option<String>,
    pub effort: Option<Effort>,
}

/// One running agent program and its conversation.
// There is one per chat, so the space a smaller variant wastes doesn't matter.
#[allow(clippy::large_enum_variant)]
pub enum CliChat {
    ClaudeCode(claude::Chat),
    Codex(codex::Chat),
    #[cfg(test)]
    Scripted(chat_tests::Scripted),
}

pub async fn start(cli: CliKind, options: StartOptions) -> Result<CliChat, AgentError> {
    match cli {
        CliKind::ClaudeCode => claude::start(options).await.map(CliChat::ClaudeCode),
        CliKind::Codex => codex::start(options).await.map(CliChat::Codex),
        #[cfg(test)]
        CliKind::Scripted => chat_tests::start(options).await.map(CliChat::Scripted),
        CliKind::Agy => Err(AgentError::NotLimited(cli)),
    }
}

impl CliChat {
    /// Streams the reply and returns what follows tools. `Cancelled` promises the stopped reply has
    /// ended, so the chat can go on. After any other error the caller ends the program.
    pub async fn send(
        &mut self,
        prompt: &str,
        cancel: &CancellationToken,
        on_text: impl FnMut(&str) + Send,
    ) -> Result<String, AgentError> {
        match self {
            Self::ClaudeCode(chat) => chat.send(prompt, cancel, on_text).await,
            Self::Codex(chat) => chat.send(prompt, cancel, on_text).await,
            #[cfg(test)]
            Self::Scripted(chat) => chat.send(prompt, cancel, on_text).await,
        }
    }

    /// The newest numbers the program gave by itself.
    pub fn usage(&self) -> ChatUsage {
        match self {
            Self::ClaudeCode(chat) => chat.meter.usage(),
            Self::Codex(chat) => chat.meter.usage(),
            #[cfg(test)]
            Self::Scripted(chat) => chat.1.usage(),
        }
    }
}

/// What the person would see for this agent. Sends nothing to a model.
pub async fn check(
    places: &AgentPlaces,
    cli: CliKind,
    helper: &Path,
    chosen: Option<&Path>,
) -> AgentState {
    match (cli, find(places, cli, helper, chosen)) {
        (_, Err(state)) => state,
        (CliKind::ClaudeCode, Ok(program)) => claude::check(&program).await,
        (CliKind::Codex, Ok(program)) => codex::check(&program).await,
        (CliKind::Agy, Ok(_)) => not_yet(),
        #[cfg(test)]
        (CliKind::Scripted, Ok(_)) => not_yet(),
    }
}

pub async fn models(cli: CliKind, program: &Path) -> Result<Vec<AgentModel>, AgentError> {
    match cli {
        CliKind::ClaudeCode => claude::models(program).await,
        CliKind::Codex => codex::models(program).await,
        CliKind::Agy => Err(AgentError::NotLimited(cli)),
        #[cfg(test)]
        CliKind::Scripted => Err(AgentError::NotLimited(cli)),
    }
}

/// How much of the person's plan is used. Sends nothing to a model.
pub async fn plan_usage(cli: CliKind, program: &Path) -> Result<PlanUsage, AgentError> {
    match cli {
        CliKind::ClaudeCode => claude::plan_usage(program).await,
        CliKind::Codex => codex::plan_usage(program).await,
        CliKind::Agy => Err(AgentError::NotLimited(cli)),
        #[cfg(test)]
        CliKind::Scripted => Err(AgentError::NotLimited(cli)),
    }
}

/// An old, slow or strange program only means that the numbers aren't available.
pub async fn read_plan(
    limit: Duration,
    read: impl Future<Output = Result<PlanUsage, AgentError>>,
) -> PlanUsage {
    let read = timeout(limit, read).await.ok().and_then(Result::ok);
    read.unwrap_or(PlanUsage::NotAvailable)
}

fn not_yet() -> AgentState {
    AgentState::Unusable {
        reason: "Cartridge can't chat with this agent yet.".into(),
    }
}

/// The program to start for a chat.
pub fn program(
    places: &AgentPlaces,
    cli: CliKind,
    helper: &Path,
    chosen: Option<&Path>,
) -> Result<PathBuf, AgentError> {
    #[cfg(test)]
    if cli == CliKind::Scripted {
        return Ok(scripted_agent::PROGRAM.into());
    }
    find(places, cli, helper, chosen).map_err(|state| {
        AgentError::Stopped(match state {
            AgentState::Unusable { reason } => reason,
            AgentState::HelperMissing => "Cartridge's helper is missing.".into(),
            _ => format!("{} was not found on this computer.", cli.name()),
        })
    })
}

/// Whether the system starts this file itself. One with no header would be handed to `/bin/sh`.
/// This only narrows the check: what is trusted is the person's own pick.
pub fn startable(path: &Path) -> bool {
    if !path.is_absolute() || !is_program(path) {
        return false;
    }
    let ending = path.extension();
    if cfg!(windows) && !ending.is_some_and(|ending| ending.eq_ignore_ascii_case("exe")) {
        return false;
    }
    // A script's `#!` line, or the start of a program for this system.
    let headers: &[&[u8]] = if cfg!(windows) {
        &[b"MZ"]
    } else if cfg!(target_os = "macos") {
        &[
            b"#!",
            b"\xcf\xfa\xed\xfe",
            b"\xce\xfa\xed\xfe",
            b"\xca\xfe\xba\xbe",
        ]
    } else {
        &[b"#!", b"\x7fELF"]
    };
    let mut start = Vec::new();
    let read = File::open(path).and_then(|file| file.take(4).read_to_end(&mut start));
    read.is_ok() && headers.iter().any(|header| start.starts_with(header))
}

/// Whether the program says which version it is, the way this agent words it.
pub async fn answers_as(cli: CliKind, program: &Path) -> bool {
    let launch = Launch {
        program: program.into(),
        args: vec!["--version".into()],
        env: Vec::new(),
    };
    let answer = process::run(launch, VERSION_LIMIT).await;
    let answer = answer.ok().filter(|answer| answer.success);
    answer.is_some_and(|answer| match cli {
        CliKind::ClaudeCode => answer.text.contains("(Claude Code)"),
        CliKind::Codex => answer.text.starts_with("codex-cli "),
        _ => false,
    })
}

/// The file picker may follow npm's link. `node` is beside the link, so that is what to keep.
pub fn as_linked(cli: CliKind, picked: &Path) -> PathBuf {
    let modules = picked
        .ancestors()
        .find(|folder| folder.ends_with("lib/node_modules"));
    let prefix = modules.and_then(|modules| modules.parent()?.parent());
    let link = prefix.map(|prefix| prefix.join("bin").join(cli.program()));
    let target = fs::canonicalize(picked).ok();
    let leads_there = |link: &PathBuf| target.is_some() && fs::canonicalize(link).ok() == target;
    link.filter(leads_there)
        .unwrap_or_else(|| picked.to_owned())
}

/// The program to start, or why this agent can't be used.
fn find(
    places: &AgentPlaces,
    cli: CliKind,
    helper: &Path,
    chosen: Option<&Path>,
) -> Result<PathBuf, AgentState> {
    let name = cli.program();
    // A chosen file that an update moved away gives way to the usual search.
    let chosen = chosen.filter(|path| startable(path)).map(Path::to_owned);
    match chosen.or_else(|| places.find_program(&format!("{name}{EXE_SUFFIX}"))) {
        Some(_) if !helper.is_file() => Err(AgentState::HelperMissing),
        Some(program) => Ok(program),
        // On Windows this is a `.cmd`, which only a shell can start.
        None if places.find_program(name).is_some() => Err(AgentState::Unusable {
            reason: "Cartridge can only start its .exe version.".into(),
        }),
        None => Err(AgentState::NotFound),
    }
}
