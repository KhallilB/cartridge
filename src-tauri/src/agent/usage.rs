//! How much of the person's plan and of a chat is used. Kept in memory only: never store or log it.

use serde::{Deserialize, Serialize};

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
