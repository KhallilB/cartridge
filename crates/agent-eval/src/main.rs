use std::fs::File;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agent_eval::outside::{Outside, OutsideKind};
use agent_eval::run::{Agent, Model, Outcome, DEFAULT_TIME_LIMIT};
use agent_eval::score::{run_suite, Scores};
use agent_eval::suite::Suite;
use agent_eval::Result;
use cartridge_lib::agent::config::ProviderKind;
use cartridge_lib::persistence::blobs::sha256_hex;
use serde::Serialize;
use serde_json::json;

const HELP: &str = "\
Runs Cartridge's agent test tasks against a real model and scores them.

  cargo run -p agent-eval -- --provider <name> --model <model> [options]

  --provider   for the built-in agent: anthropic, openai, gemini, or local (any
               OpenAI-compatible server); for an agent installed here: claude-code or codex
  --model      the model's name
  --base-url   server address; required for local, such as http://localhost:11434/v1
  --task       run only this task; repeat it for more than one
  --tries      tries per task (default: the number in the task file)
  --time-limit seconds allowed per try (default: 300); raise it for slow local models

Hosted providers need a key and may charge for each run. Set the matching one:
CARTRIDGE_EVAL_ANTHROPIC_KEY, CARTRIDGE_EVAL_OPENAI_KEY or CARTRIDGE_EVAL_GEMINI_KEY.
claude-code and codex use the account you are signed in to there, and its limits. They
need the connector first: cargo build -p mcp-stdio-shim
Reports are saved in target/agent-eval/.";

#[derive(Clone, Copy, Serialize)]
#[serde(untagged)]
enum Provider {
    BuiltIn(ProviderKind),
    Outside(OutsideKind),
}

struct Options {
    provider: Provider,
    model: String,
    agent: Agent,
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

    let scores = run_suite(
        &suite,
        &options.agent,
        &options.only,
        tries,
        |task, number, result| {
            let mark = match result.outcome {
                Outcome::Pass => "pass",
                Outcome::Fail => "FAIL",
                Outcome::Unclear => "NEEDS READING",
                Outcome::TimedOut => "TIMED OUT",
                Outcome::Error => "ERROR",
            };
            let (id, seconds) = (&task.id, result.seconds);
            println!("{id} try {number}: {mark} ({seconds:.1}s) {}", task.title);
            for problem in &result.problems {
                println!("    {problem}");
            }
            if result.outcome == Outcome::Unclear {
                println!("    {}", result.reply.replace('\n', "\n    "));
            }
        },
    )
    .await?;

    let finished = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let report = json!({
        "finished_at_unix": finished,
        "provider": options.provider,
        "model": options.model,
        "cartridge_commit": git(&root, &["rev-parse", "HEAD"]),
        "uncommitted_changes": git(&root, &["status", "--porcelain"]).map(|s| !s.is_empty()),
        "task_file_sha256": sha256_hex(tasks.as_bytes()),
        "tries_per_task": tries,
        "time_limit_seconds": options.agent.time_limit().as_secs(),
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
    let to_read = scores.tasks.iter().filter(|t| t.only_needs_reading());
    let to_read: Vec<&str> = to_read.map(|t| t.id.as_str()).collect();
    if !to_read.is_empty() {
        let ids = to_read.join(", ");
        println!("These would too, if the replies marked NEEDS READING really say no: {ids}.");
    }
    if !scores.not_run.is_empty() {
        let ids = scores.not_run.join(", ");
        println!("Not run, because the model could not be reached three times in a row: {ids}.");
    }
    if !scores.skipped.is_empty() {
        let ids = scores.skipped.join(", ");
        println!("Skipped, because the built-in agent has no emulator tools: {ids}.");
    }
    for task in scores.tasks.iter().filter(|t| t.passed + t.unclear > 0) {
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
                    "anthropic" => Provider::BuiltIn(ProviderKind::Anthropic),
                    "openai" => Provider::BuiltIn(ProviderKind::OpenAi),
                    "gemini" => Provider::BuiltIn(ProviderKind::Gemini),
                    "local" => Provider::BuiltIn(ProviderKind::OpenAiCompatible),
                    "claude-code" => Provider::Outside(OutsideKind::ClaudeCode),
                    "codex" => Provider::Outside(OutsideKind::Codex),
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
    let model: String = name.ok_or("--model is required; try --help")?;
    let agent = match provider {
        Provider::BuiltIn(provider) => Agent::BuiltIn(Model {
            provider,
            name: model.clone(),
            base_url,
            api_key: key_for(provider)?,
            time_limit,
        }),
        Provider::Outside(_) if base_url.is_some() => {
            return Err("--base-url only works with the built-in agent".into());
        }
        Provider::Outside(kind) => Agent::Outside(Outside {
            kind,
            program: kind.program().into(),
            connector: connector()?,
            model: model.clone(),
            time_limit,
        }),
    };
    Ok(Options {
        provider,
        model,
        agent,
        only,
        tries,
    })
}

fn connector() -> Result<PathBuf> {
    let name = format!("mcp-stdio-shim{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name(name);
    if path.is_file() {
        return Ok(path);
    }
    Err("build the connector first: cargo build -p mcp-stdio-shim".into())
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
