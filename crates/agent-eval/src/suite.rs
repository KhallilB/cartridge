use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::Value;

use crate::Result;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Suite {
    pub format: u32,
    pub tries_per_task: usize,
    pub decline_words: Vec<String>,
    pub games: BTreeMap<Game, GameNotes>,
    pub tasks: Vec<Task>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Game {
    Practice,
    PracticeMap,
    Homebrew,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameNotes {
    pub what: String,
    pub source: String,
    pub start: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Change,
    Answer,
    Decline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Agents {
    All,
    /// Needs emulator tools, which the built-in agent is not given.
    Outside,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub kind: Kind,
    pub agents: Agents,
    pub game: Game,
    #[serde(default)]
    pub setup: Vec<UserEdit>,
    pub during: Option<UserEdit>,
    #[serde(default)]
    pub waiting: Option<WaitingEdit>,
    #[serde(default)]
    pub workspace: Option<Value>,
    pub prompt: String,
    #[serde(default)]
    pub read: Vec<String>,
    pub checks: String,
    #[serde(default)]
    pub expect: Expect,
    pub sample: Option<Sample>,
}

/// An edit the runner makes and approves as the user.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserEdit {
    pub trainer: String,
    pub set: BTreeMap<String, Value>,
}

fn default_trainers() -> String {
    "trainers".into()
}

/// A suggestion staged before the turn starts so the agent can adjust or replace it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaitingEdit {
    pub request_id: String,
    #[serde(default = "default_trainers")]
    pub schema: String,
    pub entity: String,
    pub set: BTreeMap<String, Value>,
}

/// Field keys are `<trainer id>.<field name>`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Expect {
    pub fields: BTreeMap<String, Value>,
    pub gone: Vec<String>,
    pub checkpoint: Option<String>,
    pub reply_all: Vec<String>,
    pub reply_any: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub reply: String,
    pub calls: Vec<SampleCall>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SampleCall {
    pub tool: String,
    pub args: Value,
}

impl Suite {
    pub fn parse(text: &str) -> Result<Self> {
        let suite: Self = toml::from_str(text).map_err(|e| format!("task file: {e}"))?;
        if suite.format != 1 || suite.tries_per_task == 0 {
            return Err("task file: format must be 1 and tries_per_task at least 1".into());
        }
        let mut seen = BTreeSet::new();
        for task in &suite.tasks {
            let id = &task.id;
            if !seen.insert(id) {
                return Err(format!("task file: {id} is used twice"));
            }
            if task.agents == Agents::All && task.sample.is_none() {
                return Err(format!("task file: {id} needs a sample that passes"));
            }
            let expect = &task.expect;
            let changes = !expect.fields.is_empty() || expect.checkpoint.is_some();
            if changes != (task.kind == Kind::Change) {
                return Err(format!(
                    "task file: only change tasks expect changes ({id})"
                ));
            }
            if task.kind == Kind::Answer && expect.reply_all.is_empty() {
                return Err(format!("task file: {id} never checks the answer"));
            }
        }
        Ok(suite)
    }
}
