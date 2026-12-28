//! One chat with an agent program, from its first message until the chat ends.

use std::future::Future;
use std::pin::pin;
use std::time::Duration;

use tokio::sync::broadcast::{self, error::TryRecvError};
use tokio::sync::{Mutex, OwnedRwLockReadGuard};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use super::CliChat;
use crate::agent::config::AgentError;
use crate::agent::host::tool_ended;
use crate::mcp::chat_key::ChatKey;
use crate::mcp::protocol::JsonRpcError;
use crate::runtime::events::{EventBus, StudioEvent, StudioEventKind};

/// How long a stopped reply gets to end before the program is ended instead.
const STOP_LIMIT: Duration = Duration::from_secs(3);

/// The program starts with the first message and ends, at the latest, when this is dropped.
#[derive(Default)]
pub struct ProgramChat {
    ended: CancellationToken,
    /// Held for a whole message, so the next one waits until a stopped reply has ended.
    running: Mutex<Option<Running>>,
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
    pub events: &'a EventBus,
    pub cancel: &'a CancellationToken,
}

impl ProgramChat {
    /// Ends the program even in the middle of a reply.
    pub fn end(&self) {
        self.ended.cancel();
    }

    /// Returns the whole reply and how many tools it called. The program is kept only after a
    /// whole reply or a confirmed stop, so any other way out ends it.
    pub async fn ask(
        &self,
        start: impl Future<Output = Result<Running, AgentError>>,
        question: Question<'_>,
        on_text: impl FnMut(&str) + Send,
    ) -> Result<(String, usize), AgentError> {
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
            () = question.cancel.cancelled() => return Err(AgentError::Cancelled),
            ready = ready => ready?,
        };
        let answer = tokio::select! {
            biased;
            () = self.ended.cancelled() => None,
            answer = running.answer(question, on_text) => answer,
        };
        if matches!(answer, Some(Ok(_) | Err(AgentError::Cancelled))) {
            *slot = Some(running);
        }
        answer.unwrap_or(Err(AgentError::Cancelled))
    }
}

impl Running {
    /// `None` if a stopped reply may still be going.
    async fn answer(
        &mut self,
        question: Question<'_>,
        mut on_text: impl FnMut(&str) + Send,
    ) -> Option<Result<(String, usize), AgentError>> {
        let cancel = question.cancel;
        let mut calls = ToolCalls {
            turn_id: question.turn_id,
            seen: question.events.subscribe(),
            open: Vec::new(),
            started: 0,
            lost: false,
        };
        let tools = self.key.answer(question.turn_id);
        let on_text = |text: &str| {
            if !cancel.is_cancelled() {
                on_text(text);
            }
        };
        let mut reply = pin!(self.chat.send(question.prompt, cancel, on_text));
        let ended = loop {
            tokio::select! {
                biased;
                () = cancel.cancelled() => break None,
                ended = &mut reply => break Some(ended),
                () = calls.next() => {}
            }
        };
        let text = match ended {
            Some(Ok(text)) => text,
            Some(Err(error)) => return Some(Err(error)),
            None => {
                drop(tools);
                let ended = timeout(STOP_LIMIT, reply).await;
                let confirmed = matches!(ended, Ok(Ok(_) | Err(AgentError::Cancelled)));
                return confirmed.then_some(Err(AgentError::Cancelled));
            }
        };
        // Dropping `tools` cancels calls without showing that they ended.
        let waited = cancel.run_until_cancelled(calls.all_ended()).await;
        drop(tools);
        if waited.is_none() {
            return Some(Err(AgentError::Cancelled));
        }
        calls.show_the_rest_as_ended(question.events);
        Some(Ok((text, calls.started)))
    }
}

/// The tool calls of one message, as the chat shows them.
struct ToolCalls<'a> {
    turn_id: &'a str,
    seen: broadcast::Receiver<StudioEvent>,
    open: Vec<StudioEvent>,
    started: usize,
    /// Events were missed, so an open call may have ended already.
    lost: bool,
}

impl ToolCalls<'_> {
    async fn next(&mut self) {
        match self.seen.recv().await {
            Ok(event) => self.note(event),
            Err(_) => self.lost = true,
        }
    }

    fn catch_up(&mut self) {
        loop {
            match self.seen.try_recv() {
                Ok(event) => self.note(event),
                Err(TryRecvError::Lagged(_)) => self.lost = true,
                Err(TryRecvError::Empty | TryRecvError::Closed) => return,
            }
        }
    }

    fn note(&mut self, event: StudioEvent) {
        let is_tool = event.kind == StudioEventKind::AgentToolCall;
        if !is_tool || event.payload["turn_id"] != self.turn_id {
            return;
        }
        if event.payload["status"] == "started" {
            self.started += 1;
            self.open.push(event);
        } else {
            let id = &event.payload["call_id"];
            self.open.retain(|call| call.payload["call_id"] != *id);
        }
    }

    async fn all_ended(&mut self) {
        loop {
            self.catch_up();
            if self.lost || self.open.is_empty() {
                return;
            }
            self.next().await;
        }
    }

    fn show_the_rest_as_ended(&mut self, events: &EventBus) {
        self.catch_up();
        for call in self.open.drain(..) {
            let said = |key: &str| call.payload[key].as_str().unwrap_or_default();
            let cut_off = Err(JsonRpcError::cancelled().to_payload());
            let ended = tool_ended(self.turn_id, said("call_id"), said("tool"), cut_off);
            events.publish(call.project_id.as_str(), call.kind.clone(), ended);
        }
    }
}
