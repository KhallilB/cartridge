//! How much of the person's plan and of a chat is used. Kept in memory only: never store or log it.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One limit of a plan, which starts over when its time is up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanLimit {
    /// How long it runs, if the agent says.
    pub minutes: Option<u64>,
    /// Set when only this model counts towards it.
    pub model: Option<String>,
    pub used_percent: u32,
    /// Seconds since 1970.
    pub resets_at: Option<u64>,
}

impl PlanLimit {
    /// `None` for a share that can't be one.
    pub fn new(minutes: Option<u64>, used_percent: f64, resets_at: Option<u64>) -> Option<Self> {
        (0.0..1e6).contains(&used_percent).then(|| Self {
            minutes,
            model: None,
            used_percent: used_percent.round() as u32,
            resets_at,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PlanUsage {
    Limits {
        limits: Vec<PlanLimit>,
    },
    /// Billed to an API key or another service.
    NoPlanLimit,
    NotAvailable,
}

impl PlanUsage {
    pub fn of(limits: Vec<PlanLimit>) -> Self {
        if limits.is_empty() {
            return Self::NotAvailable;
        }
        Self::Limits { limits }
    }
}

/// How full a chat is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatTokens {
    pub used: u64,
    /// How many the model can hold, if the agent says.
    pub window: Option<u64>,
}

/// What a reply brings along.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatUsage {
    /// Only those the agent named during this message, so an older one can't replace a newer read.
    pub limits: Vec<PlanLimit>,
    pub tokens: Option<ChatTokens>,
}

/// What an agent program has said about usage during one chat.
#[derive(Default)]
pub struct Meter {
    /// By the agent's own name for each, as two limits can look the same.
    limits: BTreeMap<String, PlanLimit>,
    /// The names heard during this message.
    heard: BTreeSet<String>,
    tokens: Option<ChatTokens>,
    /// The model that `tokens` has the size of.
    model: String,
}

impl Meter {
    /// Call once whatever was left over from the message before has been read.
    pub fn begin(&mut self) {
        self.heard.clear();
    }

    pub fn knows(&self, name: &str) -> bool {
        self.limits.contains_key(name)
    }

    /// An agent may leave out what it said before, which then still holds.
    pub fn note(&mut self, name: &str, mut limit: PlanLimit) {
        if let Some(old) = self.limits.remove(name) {
            limit.minutes = limit.minutes.or(old.minutes);
            limit.model = limit.model.or(old.model);
            limit.resets_at = limit.resets_at.or(old.resets_at);
        }
        self.limits.insert(name.into(), limit);
        self.heard.insert(name.into());
    }

    /// Another model may hold more or less, so the size known so far ends with the old one.
    pub fn answered_by(&mut self, model: &str) {
        if self.model != model {
            self.model = model.into();
            if let Some(tokens) = &mut self.tokens {
                tokens.window = None;
            }
        }
    }

    pub fn fill(&mut self, used: u64, window: Option<u64>) {
        let window = window.or(self.tokens.as_ref().and_then(|old| old.window));
        self.tokens = Some(ChatTokens { used, window });
    }

    pub fn set_window(&mut self, window: Option<u64>) {
        if let Some(tokens) = &mut self.tokens {
            tokens.window = window.or(tokens.window);
        }
    }

    pub fn usage(&self) -> ChatUsage {
        let heard = self.heard.iter().filter_map(|name| self.limits.get(name));
        ChatUsage {
            limits: heard.cloned().collect(),
            tokens: self.tokens.clone(),
        }
    }
}

/// Counts one reply's tokens from the events of Anthropic's stream.
#[derive(Default)]
pub struct AnthropicTokens {
    /// `None` until the reply has said how much it read.
    read: Option<u64>,
}

impl AnthropicTokens {
    /// What the chat holds after this event, once that is known.
    pub fn count(&mut self, event: &Value) -> Option<u64> {
        if event["type"] == "message_start" {
            let usage = &event["message"]["usage"];
            let cached = ["cache_creation_input_tokens", "cache_read_input_tokens"];
            let cached = cached.iter().filter_map(|part| usage[part].as_u64());
            let new = usage["input_tokens"].as_u64();
            self.read = new.map(|new| cached.fold(new, u64::saturating_add));
        }
        let written = event["usage"]["output_tokens"].as_u64()?;
        Some(self.read?.saturating_add(written))
    }
}
