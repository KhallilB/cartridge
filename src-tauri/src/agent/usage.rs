//! How much of the person's plan and of a chat is used. Kept in memory only: never store or log it.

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

/// The newest numbers a chat has seen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatUsage {
    /// Only the limits the agent has named in this chat, so often fewer than the plan has.
    pub limits: Vec<PlanLimit>,
    pub tokens: Option<ChatTokens>,
}

impl ChatUsage {
    /// Takes the place of an older number for the same limit.
    pub fn note(&mut self, limit: PlanLimit) {
        let same = |old: &&mut PlanLimit| old.minutes == limit.minutes && old.model == limit.model;
        match self.limits.iter_mut().find(same) {
            Some(old) => *old = limit,
            None => self.limits.push(limit),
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
