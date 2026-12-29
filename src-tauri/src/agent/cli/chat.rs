//! One chat with an agent program, from its first message until the chat ends.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::time::Duration;

use tokio::sync::{Mutex, OwnedRwLockReadGuard};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use super::CliChat;
use crate::agent::config::AgentError;
use crate::agent::usage::ChatUsage;
use crate::mcp::chat_key::ChatKey;

/// How long a stopped reply gets to end before the program is ended instead.
const STOP_LIMIT: Duration = Duration::from_secs(3);

/// The program starts with the first message and ends, at the latest, when this is dropped.
#[derive(Default)]
pub struct ProgramChat {
    ended: CancellationToken,
    /// Held for a whole message, so the next one waits until a stopped reply has ended.
    running: Mutex<Option<Running>>,
    /// What the last start ran, links followed.
    started: std::sync::Mutex<Option<PathBuf>>,
}

/// The fields drop in this order: the program first, then its key.
pub struct Running {
    pub chat: CliChat,
    pub key: ChatKey,
    /// Quitting waits until every one of these is gone.
    pub hold: OwnedRwLockReadGuard<()>,
}

pub struct Question<'a> {
    pub turn_id: &'a str,
    pub prompt: &'a str,
    pub cancel: &'a CancellationToken,
}

impl ProgramChat {
    /// Ends the program even in the middle of a reply.
    pub fn end(&self) {
        self.ended.cancel();
    }

    /// Call before starting it, so a pick made meanwhile is compared with it.
    pub fn starting(&self, program: &Path) {
        let program = resolved(program);
        *self.started.lock().unwrap_or_else(|e| e.into_inner()) = Some(program);
    }

    /// False until a start.
    pub fn runs(&self, program: &Path) -> bool {
        let started = self.started.lock().unwrap_or_else(|e| e.into_inner());
        *started == Some(resolved(program))
    }

    /// The whole reply, how many tools it called and the usage, and whether the program ended.
    /// It is kept only after a whole reply or a confirmed stop.
    pub async fn ask(
        &self,
        start: impl Future<Output = Result<Running, AgentError>>,
        question: Question<'_>,
        on_text: impl FnMut(&str) + Send,
    ) -> (Result<(String, usize, ChatUsage), AgentError>, bool) {
        let ready = async {
            let mut slot = self.running.lock().await;
            let running = match slot.take() {
                Some(running) => running,
                None => start.await?,
            };
            Ok((slot, running))
        };
        let (mut slot, mut running) = tokio::select! {
            biased;
            () = question.cancel.cancelled() => return (Err(AgentError::Cancelled), false),
            ready = ready => match ready {
                Ok(ready) => ready,
                Err(error) => return (Err(error), false),
            },
        };
        let answer = tokio::select! {
            biased;
            () = self.ended.cancelled() => None,
            answer = running.answer(question, on_text) => answer,
        };
        let ended = !matches!(answer, Some(Ok(_) | Err(AgentError::Cancelled)));
        let answer = answer.unwrap_or(Err(AgentError::Cancelled));
        let answer = answer.map(|(text, calls)| (text, calls, running.chat.usage().clone()));
        if !ended {
            *slot = Some(running);
        }
        (answer, ended)
    }
}

fn resolved(program: &Path) -> PathBuf {
    std::fs::canonicalize(program).unwrap_or_else(|_| program.to_owned())
}

impl Running {
    /// `None` if a stopped reply may still be going.
    async fn answer(
        &mut self,
        question: Question<'_>,
        mut on_text: impl FnMut(&str) + Send,
    ) -> Option<Result<(String, usize), AgentError>> {
        let cancel = question.cancel;
        let tools = self.key.answer(question.turn_id);
        let on_text = |text: &str| {
            if !cancel.is_cancelled() {
                on_text(text);
            }
        };
        let mut reply = pin!(self.chat.send(question.prompt, cancel, on_text));
        let text = match cancel.run_until_cancelled(&mut reply).await {
            Some(Ok(text)) => text,
            Some(Err(error)) => return Some(Err(error)),
            None => {
                drop(tools);
                let ended = timeout(STOP_LIMIT, reply).await;
                let confirmed = matches!(ended, Ok(Ok(_) | Err(AgentError::Cancelled)));
                return confirmed.then_some(Err(AgentError::Cancelled));
            }
        };
        // Dropping `tools` would cancel calls without showing that they ended.
        let calls = cancel.run_until_cancelled(tools.finish()).await;
        Some(
            calls
                .map(|calls| (text, calls))
                .ok_or(AgentError::Cancelled),
        )
    }
}
