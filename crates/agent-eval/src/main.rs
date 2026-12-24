use std::fs::File;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agent_eval::run::{Model, Outcome, DEFAULT_TIME_LIMIT};
use agent_eval::score::{run_suite, Scores};
use agent_eval::suite::Suite;
use agent_eval::Result;
use cartridge_lib::agent::config::ProviderKind;
use cartridge_lib::persistence::blobs::sha256_hex;
use serde_json::json;

const HELP: &str = "\
Runs Cartridge's agent test tasks against a real model and scores them.

  cargo run -p agent-eval -- --provider <name> --model <model> [options]

  --provider   anthropic, openai, gemini, or local (any OpenAI-compatible server)
  --model      the model's name
  --base-url   server address; required for local, such as http://localhost:11434/v1
  --task       run only this task; repeat it for more than one
  --tries      tries per task (default: the number in the task file)
  --time-limit seconds allowed per try (default: 300); raise it for slow local models

Hosted providers need a key and may charge for each run. Set the matching one:
CARTRIDGE_EVAL_ANTHROPIC_KEY, CARTRIDGE_EVAL_OPENAI_KEY or CARTRIDGE_EVAL_GEMINI_KEY.
Reports are saved in target/agent-eval/.";

struct Options {
    model: Model,
    only: Vec<String>,
    tries: Option<usize>,
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    match run(&args).await {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Returns false when the model could not be reached, not when tasks fail.
async fn run(args: &[String]) -> Result<bool> {
    let options = parse(args)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tasks = std::fs::read_to_string(root.join("docs/agents/test-tasks.toml"))
        .map_err(|e| format!("task file: {e}"))?;
    let suite = Suite::parse(&tasks)?;
    let tries = options.tries.unwrap_or(suite.tries_per_task);

    let model = &options.model;
    let scores = run_suite(
        &suite,
        model,
        &options.only,
        tries,
        |task, number, result| {
            let mark = match result.outcome {
                Outcome::Pass => "pass",
                Outcome::Fail => "FAIL",
                Outcome::TimedOut => "TIMED OUT",
                Outcome::Error => "ERROR",
            };
            let (id, seconds) = (&task.id, result.seconds);
            println!("{id} try {number}: {mark} ({seconds:.1}s) {}", task.title);
            for problem in &result.problems {
                println!("    {problem}");
            }
        },
    )
    .await?;

    let finished = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let report = json!({
        "finished_at_unix": finished,
        "provider": model.provider,
        "model": model.name,
        "cartridge_commit": git(&root, &["rev-parse", "HEAD"]),
        "uncommitted_changes": git(&root, &["status", "--porcelain"]).map(|s| !s.is_empty()),
        "task_file_sha256": sha256_hex(tasks.as_bytes()),
        "tries_per_task": tries,
        "time_limit_seconds": model.time_limit.as_secs(),
        "scores": scores,
    });
    let path = save(&root, finished, &report)?;
    summarize(&scores, tries);
    println!("Report: {}", path.display());
    Ok(scores.tasks.iter().all(|t| t.errors == 0))
}

fn summarize(scores: &Scores, tries: usize) {
    let every_time = scores
        .tasks
        .iter()
        .filter(|t| t.passed_every_time())
        .count();
    let total = scores.tasks.len();
    println!("\n{every_time} of {total} tasks passed every time ({tries} tries each).");
    if !scores.not_run.is_empty() {
        let ids = scores.not_run.join(", ");
        println!("Not run, because the model could not be reached three times in a row: {ids}.");
    }
    if !scores.skipped.is_empty() {
        let ids = scores.skipped.join(", ");
        println!("Skipped, because the built-in agent has no emulator tools: {ids}.");
    }
    for task in scores.tasks.iter().filter(|t| t.passed > 0) {
        for question in &task.read {
            println!("Read the {} replies: {question}", task.id);
        }
    }
}

/// One key per company, so changing `--provider` never sends a key to someone else's server.
fn key_for(provider: ProviderKind) -> Result<Option<String>> {
    let variable = match provider {
        ProviderKind::Anthropic => "CARTRIDGE_EVAL_ANTHROPIC_KEY",
        ProviderKind::OpenAi => "CARTRIDGE_EVAL_OPENAI_KEY",
        ProviderKind::Gemini => "CARTRIDGE_EVAL_GEMINI_KEY",
        ProviderKind::OpenAiCompatible => return Ok(None),
    };
    let key = std::env::var(variable).ok().filter(|k| !k.is_empty());
    key.map(Some)
        .ok_or_else(|| format!("set {variable} to use this provider"))
}

fn parse(args: &[String]) -> Result<Options> {
    let (mut provider, mut name, mut base_url) = (None, None, None);
    let (mut only, mut tries) = (Vec::new(), None);
    let mut time_limit = DEFAULT_TIME_LIMIT;
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--provider" => {
                provider = Some(match value.as_str() {
                    "anthropic" => ProviderKind::Anthropic,
                    "openai" => ProviderKind::OpenAi,
                    "gemini" => ProviderKind::Gemini,
                    "local" => ProviderKind::OpenAiCompatible,
                    other => return Err(format!("unknown provider {other}")),
                });
            }
            "--model" => name = Some(value.clone()),
            "--base-url" => base_url = Some(value.clone()),
            "--task" => only.push(value.clone()),
            "--tries" => {
                let count = value.parse().ok().filter(|n| *n > 0);
                tries = Some(count.ok_or("--tries needs a number above 0")?);
            }
            "--time-limit" => {
                let seconds = value.parse().ok().filter(|n| *n > 0);
                time_limit =
                    Duration::from_secs(seconds.ok_or("--time-limit needs a number above 0")?);
            }
            other => return Err(format!("unknown option {other}; try --help")),
        }
    }
    let provider = provider.ok_or("--provider is required; try --help")?;
    Ok(Options {
        model: Model {
            provider,
            name: name.ok_or("--model is required; try --help")?,
            base_url,
            api_key: key_for(provider)?,
            time_limit,
        },
        only,
        tries,
    })
}

/// Never replaces a report: runs that finish in the same second get a number added.
fn save(root: &Path, finished: u64, report: &serde_json::Value) -> Result<PathBuf> {
    let dir = root.join("target/agent-eval");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dir = dir.canonicalize().map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(report).map_err(|e| e.to_string())?;
    let mut path = dir.join(format!("{finished}.json"));
    let mut copy = 1;
    loop {
        match File::create_new(&path) {
            Ok(mut file) => {
                file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
                return Ok(path);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                copy += 1;
                path = dir.join(format!("{finished}-{copy}.json"));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_that_finish_in_the_same_second_keep_both_reports() {
        let root = tempfile::tempdir().expect("dir");
        let paths = ["first", "second"].map(|r| save(root.path(), 7, &json!(r)).expect("save"));
        let saved = paths.map(|p| std::fs::read_to_string(p).expect("report"));
        assert_eq!(saved, ["\"first\"", "\"second\""]);
    }
}
