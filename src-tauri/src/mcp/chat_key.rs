use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::Value;

use crate::agent::host::{chat_tool, MAX_TOOL_ROUNDS};
use crate::mcp::http::constant_time_eq;
use crate::mcp::manifest::{generate_session_token, ManifestGuard, SessionManifest};
use crate::mcp::McpError;
use crate::runtime::registry::{CommandMeta, RiskLevel, RuntimeError};
use crate::runtime::writer::WriteGate;

const OTHER_PROJECT: &str = "This chat can only suggest changes in the project it was opened for";

/// One in-app chat's access to the MCP server. Dropping it deletes its file and ends the key.
pub struct ChatKey {
    keys: ChatKeys,
    chat: Arc<Chat>,
}

impl ChatKey {
    pub fn manifest_path(&self) -> &Path {
        &self.chat.path
    }

    /// Tools answer only while the guard lives.
    pub fn answer(&self, turn_id: &str) -> AnswerGuard<'_> {
        let message = Arc::new(Message {
            turn_id: turn_id.into(),
            calls: AtomicUsize::new(0),
            gate: WriteGate::default(),
        });
        self.chat.replace_message(Some(Arc::clone(&message)));
        AnswerGuard {
            chat: &self.chat,
            message,
        }
    }
}

impl Drop for ChatKey {
    fn drop(&mut self) {
        lock(&self.keys.0).retain(|chat| !Arc::ptr_eq(chat, &self.chat));
        self.chat.end();
    }
}

/// Dropping it cancels the message's calls. After that, nothing they suggested can appear.
#[must_use = "tools answer only while this lives"]
pub struct AnswerGuard<'a> {
    chat: &'a Chat,
    message: Arc<Message>,
}

impl Drop for AnswerGuard<'_> {
    fn drop(&mut self) {
        lock(&self.chat.message).take_if(|now| Arc::ptr_eq(now, &self.message));
        self.message.gate.close();
    }
}

pub(crate) struct Chat {
    token: String,
    pub(crate) project_id: String,
    pub(crate) agent: String,
    path: PathBuf,
    file: Mutex<ManifestGuard>,
    message: Mutex<Option<Arc<Message>>>,
}

impl Chat {
    fn replace_message(&self, next: Option<Arc<Message>>) {
        let previous = std::mem::replace(&mut *lock(&self.message), next);
        if let Some(previous) = previous {
            previous.gate.close();
        }
    }

    fn end(&self) {
        self.replace_message(None);
        lock(&self.file).remove();
    }
}

/// One message being answered, and what its calls share.
pub(crate) struct Message {
    pub(crate) turn_id: String,
    calls: AtomicUsize,
    pub(crate) gate: WriteGate,
}

impl Message {
    /// An id for the next call, or `None` once the message has used all of its calls.
    pub(crate) fn next_call(&self) -> Option<String> {
        let used = self.calls.fetch_add(1, Ordering::Relaxed);
        (used < MAX_TOOL_ROUNDS).then(|| format!("{}-call-{}", self.turn_id, used + 1))
    }
}

/// A chat's request, tied to the message that was being answered when it arrived.
#[derive(Clone)]
pub struct ChatCaller {
    pub(crate) chat: Arc<Chat>,
    pub(crate) message: Option<Arc<Message>>,
}

impl ChatCaller {
    /// Refuses tools that do more than read or suggest, and suggestions outside the chat's project.
    pub(crate) fn check(
        &self,
        tools: &[CommandMeta],
        name: &str,
        args: &Value,
    ) -> Result<(), RuntimeError> {
        let suggests = chat_tool(tools, name)?.risk != RiskLevel::ReadOnly;
        let project_id = args.get("project_id").and_then(Value::as_str);
        if suggests && project_id != Some(&self.chat.project_id) {
            return Err(RuntimeError::EditRefused(OTHER_PROJECT.into()));
        }
        Ok(())
    }
}

/// The keys of every open chat.
#[derive(Clone, Default)]
pub(crate) struct ChatKeys(Arc<Mutex<Vec<Arc<Chat>>>>);

impl ChatKeys {
    pub(crate) fn open(
        &self,
        dir: &Path,
        port: u16,
        project_id: &str,
        agent: &str,
    ) -> Result<ChatKey, McpError> {
        let token = generate_session_token()?;
        let filename = format!("mcp-chat-{}.json", generate_session_token()?);
        let manifest = SessionManifest::new(port, token.clone());
        let file = ManifestGuard::write_atomic(dir, &filename, &manifest)?;
        let chat = Arc::new(Chat {
            token,
            project_id: project_id.into(),
            agent: agent.into(),
            path: file.path().to_path_buf(),
            file: Mutex::new(file),
            message: Mutex::new(None),
        });
        lock(&self.0).push(Arc::clone(&chat));
        Ok(ChatKey {
            keys: self.clone(),
            chat,
        })
    }

    pub(crate) fn find(&self, token: &str) -> Option<ChatCaller> {
        let mut found = None;
        // No early exit, so the time taken doesn't say which key came close.
        for chat in lock(&self.0).iter() {
            if constant_time_eq(chat.token.as_bytes(), token.as_bytes()) {
                found = Some(Arc::clone(chat));
            }
        }
        let chat = found?;
        let message = lock(&chat.message).clone();
        Some(ChatCaller { chat, message })
    }

    /// Quitting skips `Drop`, so the server ends the keys of chats that are still open.
    pub(crate) fn end_all(&self) {
        let chats = std::mem::take(&mut *lock(&self.0));
        chats.iter().for_each(|chat| chat.end());
    }
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}
