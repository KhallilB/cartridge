use serde::Serialize;

use crate::run::{run_try, Agent, Outcome, Try};
use crate::suite::{Agents, Suite, Task};
use crate::Result;

const MAX_ERRORS_IN_A_ROW: usize = 3;

#[derive(Debug, Clone, Serialize)]
pub struct TaskScore {
    pub id: String,
    pub title: String,
    pub passed: usize,
    pub failed: usize,
    pub unclear: usize,
    pub errors: usize,
    pub read: Vec<String>,
    pub tries: Vec<Try>,
}

impl TaskScore {
    pub fn passed_every_time(&self) -> bool {
        self.passed > 0 && self.failed + self.errors + self.unclear == 0
    }

    /// Would pass every time if a person agrees that the unclear replies are refusals.
    pub fn only_needs_reading(&self) -> bool {
        self.unclear > 0 && self.failed + self.errors == 0
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Scores {
    pub tasks: Vec<TaskScore>,
    pub skipped: Vec<String>,
    /// Tasks never tried because the model could not be reached.
    pub not_run: Vec<String>,
}

/// Runs `only`, or every task when it is empty, telling `on_try` about each result.
pub async fn run_suite(
    suite: &Suite,
    agent: &Agent,
    only: &[String],
    tries: usize,
    mut on_try: impl FnMut(&Task, usize, &Try),
) -> Result<Scores> {
    if let Some(id) = only
        .iter()
        .find(|id| suite.tasks.iter().all(|t| t.id != **id))
    {
        return Err(format!("there is no task {id}"));
    }
    let mut scores = Scores::default();
    let mut errors_in_a_row = 0;
    for task in &suite.tasks {
        if !only.is_empty() && !only.contains(&task.id) {
            continue;
        }
        if task.agents == Agents::Outside && matches!(agent, Agent::BuiltIn(_)) {
            scores.skipped.push(task.id.clone());
            continue;
        }
        if errors_in_a_row == MAX_ERRORS_IN_A_ROW {
            scores.not_run.push(task.id.clone());
            continue;
        }
        let mut score = TaskScore {
            id: task.id.clone(),
            title: task.title.clone(),
            passed: 0,
            failed: 0,
            unclear: 0,
            errors: 0,
            read: task.read.clone(),
            tries: Vec::new(),
        };
        for number in 1..=tries {
            // A broken task or runner must not lose the results so far.
            let result = run_try(suite, task, agent).await.unwrap_or_else(|e| Try {
                outcome: Outcome::Error,
                problems: vec![format!("the runner failed: {e}")],
                reply: String::new(),
                tools: Vec::new(),
                seconds: 0.0,
            });
            on_try(task, number, &result);
            match result.outcome {
                Outcome::Pass => score.passed += 1,
                Outcome::Fail => score.failed += 1,
                Outcome::Unclear => score.unclear += 1,
                Outcome::TimedOut | Outcome::Error => score.errors += 1,
            }
            errors_in_a_row = match result.outcome {
                Outcome::Error => errors_in_a_row + 1,
                _ => 0,
            };
            score.tries.push(result);
            if errors_in_a_row == MAX_ERRORS_IN_A_ROW {
                break;
            }
        }
        scores.tasks.push(score);
    }
    Ok(scores)
}
