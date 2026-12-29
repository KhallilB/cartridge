use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use tokio_util::sync::CancellationToken;

use crate::agent::cli::chat::ProgramChat;
use crate::agent::cli::CliKind;
use crate::agent::config::{AgentError, SavedAgent};
use crate::agent::providers::ChatMessage;

const MAX_TURNS: usize = 20;
/// Roughly 50k tokens, which leaves most hosted models room for tools and a reply.
const MAX_BYTES: usize = 200_000;
/// One large tool result would otherwise push every earlier turn out of the history.
const MAX_STORED_RESULT_BYTES: usize = 16_000;

/// The open project's chat: its running turn, and the finished turns the next request replays.
#[derive(Default)]
pub struct Conversation(Mutex<State>);

#[derive(Default)]
struct State {
    active: Option<(u64, CancellationToken)>,
    chat: Option<Chat>,
    /// Bumped by Stop and clearing, so a turn that has not begun yet sees them too.
    generation: u64,
    /// Set while quitting, so that no turn begins any more.
    closed: bool,
}

struct Chat {
    project_id: String,
    agent: SavedAgent,
    turns: VecDeque<Vec<ChatMessage>>,
    /// Never started when the agent is an API.
    program: Arc<ProgramChat>,
}

impl Drop for Chat {
    fn drop(&mut self) {
        self.program.end();
    }
}

impl Chat {
    /// Drops whole turns only, so a tool call never loses its result.
    fn push(&mut self, mut turn: Vec<ChatMessage>) {
        for msg in &mut turn {
            if let ChatMessage::ToolResult { content, .. } = msg {
                shorten(content);
            }
        }
        self.turns.push_back(turn);
        let size = |t: &Vec<ChatMessage>| t.iter().map(ChatMessage::byte_size).sum::<usize>();
        let mut bytes: usize = self.turns.iter().map(size).sum();
        while self.turns.len() > 1 && (self.turns.len() > MAX_TURNS || bytes > MAX_BYTES) {
            bytes -= self.turns.pop_front().as_ref().map_or(0, size);
        }
    }
}

fn shorten(content: &mut String) {
    if content.len() > MAX_STORED_RESULT_BYTES {
        let total = content.len();
        content.truncate(content.floor_char_boundary(MAX_STORED_RESULT_BYTES));
        content.push_str(&format!("… [cut from {total} bytes]"));
    }
}

impl Conversation {
    /// Cancels any running turn, starts `turn`, and returns the messages it should replay.
    /// Fails if Stop or a clear came after `ticket`; a chat for another project or other
    /// agent settings is dropped first.
    pub fn begin(
        &self,
        ticket: Ticket,
        turn: u64,
        project_id: &str,
        agent: &SavedAgent,
    ) -> Result<(ActiveTurn<'_>, Vec<ChatMessage>), AgentError> {
        let mut state = self.lock();
        if state.closed || state.generation != ticket.0 {
            return Err(AgentError::Cancelled);
        }
        let cancel = CancellationToken::new();
        if let Some((_, prev)) = state.active.replace((turn, cancel.clone())) {
            prev.cancel();
        }
        let replaced = state
            .chat
            .take_if(|c| c.project_id != project_id || c.agent != *agent);
        let chat = state.chat.get_or_insert_with(|| Chat {
            project_id: project_id.into(),
            agent: agent.clone(),
            turns: VecDeque::new(),
            program: Arc::default(),
        });
        let history = chat.turns.iter().flatten().cloned().collect();
        let active = ActiveTurn {
            owner: self,
            turn,
            cancel,
            replayed: chat.turns.iter().map(Vec::len).collect(),
            dropped: 0,
            program: Arc::clone(&chat.program),
        };
        // Ending a program takes a moment, so it must not hold up the lock.
        drop(state);
        drop(replaced);
        Ok((active, history))
    }

    /// Taken before the slow setup of a turn; `begin` rejects it if Stop or a clear came since.
    pub fn ticket(&self) -> Ticket {
        Ticket(self.lock().generation)
    }

    pub fn cancel(&self) -> bool {
        let mut state = self.lock();
        state.generation += 1;
        state.active.take().is_some_and(|(_, token)| {
            token.cancel();
            true
        })
    }

    /// Forgets the chat if it belongs to `project_id`, stopping its running turn.
    pub fn clear(&self, project_id: &str) -> bool {
        self.clear_if(|c| c.project_id == project_id).is_some()
    }

    /// Forgets a chat held with another agent or other settings, and returns its project.
    pub fn clear_unless_using(&self, agent: &SavedAgent) -> Option<String> {
        let chat = self.clear_if(|c| c.agent != *agent)?;
        Some(chat.project_id.clone())
    }

    /// Forgets a chat with this agent unless it runs `picked`, and returns its project.
    pub fn clear_program(&self, used: CliKind, picked: &Path) -> Option<String> {
        let uses = |c: &Chat| matches!(c.agent, SavedAgent::Cli { cli, .. } if cli == used);
        let stale = |c: &Chat| uses(c) && !c.program.runs(picked);
        Some(self.clear_if(stale)?.project_id.clone())
    }

    /// Forgets the chat for good: no turn begins after this.
    pub fn close(&self) {
        self.lock().closed = true;
        self.clear_if(|_| true);
    }

    pub fn is_closed(&self) -> bool {
        self.lock().closed
    }

    /// The caller drops the chat, which ends its program, once the lock is free.
    fn clear_if(&self, stale: impl Fn(&Chat) -> bool) -> Option<Chat> {
        let mut state = self.lock();
        state.generation += 1;
        let chat = state.chat.take_if(|c| stale(c))?;
        if let Some((_, token)) = state.active.take() {
            token.cancel();
        }
        Some(chat)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct Ticket(u64);

/// A running turn; dropping it unfinished leaves nothing in the history.
pub struct ActiveTurn<'a> {
    owner: &'a Conversation,
    turn: u64,
    pub cancel: CancellationToken,
    pub program: Arc<ProgramChat>,
    /// Message counts of the replayed turns still at the front of the request, oldest first.
    replayed: VecDeque<usize>,
    dropped: usize,
}

impl ActiveTurn<'_> {
    /// How many messages at the front of the request were replayed from the history.
    pub fn replayed_len(&self) -> usize {
        self.replayed.iter().sum()
    }

    /// Drops the older half of the replayed turns from `messages`; false if none are left.
    /// The history loses them too once the turn finishes.
    pub fn drop_oldest_history(&mut self, messages: &mut Vec<ChatMessage>) -> bool {
        let n = self.replayed.len().div_ceil(2);
        let len: usize = self.replayed.drain(..n).sum();
        messages.drain(..len);
        self.dropped += n;
        n > 0
    }

    /// Adds the turn to the history, unless it was stopped, replaced or cleared meanwhile.
    pub fn finish(self, messages: Vec<ChatMessage>) -> Result<(), AgentError> {
        let mut state = self.owner.lock();
        state
            .active
            .take_if(|(id, _)| *id == self.turn)
            .ok_or(AgentError::Cancelled)?;
        if let Some(chat) = state.chat.as_mut() {
            chat.turns.drain(..self.dropped.min(chat.turns.len()));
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
