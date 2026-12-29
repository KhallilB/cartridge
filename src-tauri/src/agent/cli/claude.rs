use std::path::Path;

use tokio_util::sync::CancellationToken;

use super::{not_yet, AgentModel, AgentState, CliKind, StartOptions};
use crate::agent::config::AgentError;

/// Never made until CRT-140, so no program can start.
pub struct Chat;

pub async fn check(_program: &Path) -> AgentState {
    not_yet()
}

pub async fn models(_program: &Path) -> Result<Vec<AgentModel>, AgentError> {
    Err(AgentError::NotLimited(CliKind::ClaudeCode))
}

pub async fn start(_options: StartOptions) -> Result<Chat, AgentError> {
    Err(AgentError::NotLimited(CliKind::ClaudeCode))
}

impl Chat {
    pub async fn send(
        &mut self,
        _prompt: &str,
        _cancel: &CancellationToken,
        _on_text: impl FnMut(&str) + Send,
    ) -> Result<String, AgentError> {
        Err(AgentError::NotLimited(CliKind::ClaudeCode))
    }
}
