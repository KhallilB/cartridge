use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};

use tokio_util::sync::CancellationToken;

use crate::agent::config::{AgentConfig, AgentError, AgentStatus};
use crate::agent::providers::ChatMessage;

const MAX_TURNS: usize = 20;
/// Roughly 50k tokens, which leaves most hosted models room for tools and a reply.
const MAX_BYTES: usize = 200_000;

/// The open project's chat: its running turn, and the finished turns the next request replays.
#[derive(Default)]
pub struct Conversation(Mutex<State>);

#[derive(Default)]
struct State {
    active: Option<(u64, CancellationToken)>,
    chat: Option<Chat>,
}

struct Chat {
    project_id: String,
    config: AgentConfig,
    turns: VecDeque<Vec<ChatMessage>>,
}

impl Chat {
    /// Drops whole turns only, so a tool call never loses its result.
    fn push(&mut self, turn: Vec<ChatMessage>) {
        self.turns.push_back(turn);
        let size = |t: &Vec<ChatMessage>| t.iter().map(ChatMessage::byte_size).sum::<usize>();
        let mut bytes: usize = self.turns.iter().map(size).sum();
        while self.turns.len() > 1 && (self.turns.len() > MAX_TURNS || bytes > MAX_BYTES) {
            bytes -= self.turns.pop_front().as_ref().map_or(0, size);
        }
    }
}

impl Conversation {
    /// Cancels any running turn, starts `turn`, and returns the messages it should replay.
    /// A chat held for another project or other provider settings is dropped first.
    pub fn begin(
        &self,
        turn: u64,
        project_id: &str,
        config: &AgentConfig,
    ) -> (ActiveTurn<'_>, Vec<ChatMessage>) {
        let mut state = self.lock();
        let cancel = CancellationToken::new();
        if let Some((_, prev)) = state.active.replace((turn, cancel.clone())) {
            prev.cancel();
        }
        state
            .chat
            .take_if(|c| c.project_id != project_id || c.config != *config);
        let chat = state.chat.get_or_insert_with(|| Chat {
            project_id: project_id.into(),
            config: config.clone(),
            turns: VecDeque::new(),
        });
        let history = chat.turns.iter().flatten().cloned().collect();
        let active = ActiveTurn {
            owner: self,
            turn,
            cancel,
        };
        (active, history)
    }

    pub fn cancel(&self) -> bool {
        self.lock().active.take().is_some_and(|(_, token)| {
            token.cancel();
            true
        })
    }

    /// Forgets the chat if it belongs to `project_id`, stopping its running turn.
    pub fn clear(&self, project_id: &str) -> bool {
        self.clear_if(|c| c.project_id == project_id).is_some()
    }

    /// Forgets a chat held with other provider settings, and returns its project.
    pub fn clear_unless_using(&self, status: &AgentStatus) -> Option<String> {
        self.clear_if(|c| {
            status.provider != Some(c.config.provider)
                || status.model.as_ref() != Some(&c.config.model)
                || status.base_url != c.config.base_url
        })
    }

    fn clear_if(&self, stale: impl Fn(&Chat) -> bool) -> Option<String> {
        let mut state = self.lock();
        let chat = state.chat.take_if(|c| stale(c))?;
        if let Some((_, token)) = state.active.take() {
            token.cancel();
        }
        Some(chat.project_id)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A running turn; dropping it unfinished leaves nothing in the history.
pub struct ActiveTurn<'a> {
    owner: &'a Conversation,
    turn: u64,
    pub cancel: CancellationToken,
}

impl ActiveTurn<'_> {
    /// Adds the turn to the history, unless it was stopped, replaced or cleared meanwhile.
    pub fn finish(self, messages: Vec<ChatMessage>) -> Result<(), AgentError> {
        let mut state = self.owner.lock();
        state
            .active
            .take_if(|(id, _)| *id == self.turn)
            .ok_or(AgentError::Cancelled)?;
        if let Some(chat) = state.chat.as_mut() {
            chat.push(messages);
        }
        Ok(())
    }
}

impl Drop for ActiveTurn<'_> {
    fn drop(&mut self) {
        let mut state = self.owner.lock();
        state.active.take_if(|(id, _)| *id == self.turn);
    }
}
