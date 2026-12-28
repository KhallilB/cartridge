use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::io::AsyncReadExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Runtime;
use tokio::time::{sleep, timeout};

use super::process::{run, AgentProcess, Launch};
use crate::agent::config::AgentError;

pub(super) const DEADLINE: Duration = Duration::from_secs(30);
/// Longer than `DEADLINE`, so a program that sleeps this long didn't end by itself.
pub(super) const LONG_MS: u32 = 120_000;

/// Also for the tests of each agent's own file.
pub(super) struct Script(TempDir);

impl Script {
    pub(super) fn new() -> Self {
        Self(tempfile::tempdir().expect("folder"))
    }

    pub(super) fn save(&self, name: &str, steps: &Value) -> PathBuf {
        let path = self.0.path().join(name);
        std::fs::write(&path, steps.to_string()).expect("script");
        path
    }

    pub(super) fn launch(&self, steps: &Value) -> Launch {
        let script = self.save("agent.json", steps);
        Launch {
            program: scripted_agent::PROGRAM.into(),
            args: Vec::new(),
            env: vec![
                ("SCRIPTED_AGENT".into(), script.into()),
                ("CLAUDECODE".into(), "1".into()),
            ],
        }
    }

    pub(super) async fn start(&self, steps: Value) -> AgentProcess {
        let started = AgentProcess::start(self.launch(&steps)).await;
        started.unwrap_or_else(|e| panic!("did not start: {e}"))
    }
}

/// Gives up on each read quickly, so this also proves that no text is lost when a read is dropped.
async fn next(agent: &mut AgentProcess) -> Result<String, AgentError> {
    timeout(DEADLINE, async {
        loop {
            if let Ok(line) = timeout(Duration::from_millis(5), agent.next_line()).await {
                return line;
            }
        }
    })
    .await
    .expect("a line in time")
}

/// Notices when a program ends, because the system then closes its connection.
pub(super) struct Lifeline {
    listener: TcpListener,
    pub(super) address: String,
}

impl Lifeline {
    pub(super) async fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
        let address = listener.local_addr().expect("address").to_string();
        Self { listener, address }
    }

    /// Steps for a program that ignores closed input and its parent's exit.
    pub(super) fn stubborn(&self) -> Value {
        json!([{ "connect": self.address }, { "sleep_ms": LONG_MS }])
    }

    /// The same, for a program that also moves away from the one that started it.
    fn stubborn_after(&self, leave: &str) -> Value {
        json!([leave, { "connect": self.address }, { "sleep_ms": LONG_MS }])
    }

    pub(super) async fn connected(&self) -> TcpStream {
        let accepted = timeout(DEADLINE, self.listener.accept()).await;
        accepted.expect("started in time").expect("accept").0
    }
}

pub(super) async fn assert_ends(mut program: TcpStream) {
    let read = timeout(DEADLINE, program.read(&mut [0])).await;
    assert!(
        matches!(read.expect("still running"), Ok(0) | Err(_)),
        "a lifeline carries no data"
    );
}

#[tokio::test]
async fn reads_a_long_line_and_a_split_character_whole() {
    let long = "long ".repeat(100_000);
    let script = Script::new();
    let mut agent = script
        .start(json!([
            { "expect": "\"say\":\"go\"" },
            { "print": [long] },
            { "write": ["split ", [0xE3, 0x81]] },
            { "sleep_ms": 100 },
            { "write": [[0x82], "\r\n"] },
        ]))
        .await;

    agent.send(&json!({ "say": "wait" })).expect("send");
    agent.send(&json!({ "say": "go" })).expect("send");

    assert!(next(&mut agent).await.expect("long line") == long);
    assert_eq!(next(&mut agent).await.as_deref(), Ok("split あ"));
}

#[tokio::test]
async fn output_that_cannot_be_read_ends_the_program() {
    let lifeline = Lifeline::new().await;
    let script = Script::new();
    let endless = json!({ "flood": { "stream": "stdout", "bytes": 20 << 20 } });
    let not_text = json!({ "write": [[0xFF], "\n"] });
    for output in [endless, not_text] {
        let mut agent = script
            .start(json!([{ "connect": lifeline.address }, output, { "sleep_ms": LONG_MS }]))
            .await;
        let program = lifeline.connected().await;

        let error = next(&mut agent).await.expect_err("unreadable");

        assert_eq!(error.code(), "AGENT_STOPPED");
        assert_ends(program).await;
    }
}

#[tokio::test]
async fn a_program_that_logs_a_lot_keeps_answering() {
    let log = json!({ "stream": "stderr", "bytes": 1 << 20 });
    let script = Script::new();
    let mut agent = script
        .start(json!([{ "flood": log }, { "print": ["done"] }]))
        .await;

    assert_eq!(next(&mut agent).await.as_deref(), Ok("done"));
}

#[tokio::test]
async fn ending_a_chat_ends_its_children() {
    let lifeline = Lifeline::new().await;
    let script = Script::new();
    let near = script.save("near.json", &lifeline.stubborn());
    let moved = script.save("moved.json", &lifeline.stubborn_after("leave_group"));
    // The second number keeps the agent itself from ending when its input closes.
    for (child, ms) in [(&near, 0), (&near, LONG_MS), (&moved, 0), (&moved, LONG_MS)] {
        let agent = script
            .start(json!([{ "child": child }, { "sleep_ms": ms }]))
            .await;
        let child = lifeline.connected().await;

        timeout(DEADLINE, agent.end()).await.expect("ends in time");

        assert_ends(child).await;
    }
}

/// A child whose start is still in progress is easy to miss.
#[cfg(unix)]
#[tokio::test]
async fn ending_a_chat_while_it_starts_helpers_leaves_none() {
    let script = Script::new();
    let helper = script.save("helper.json", &json!([{ "sleep_ms": LONG_MS }]));
    let mut steps = vec![json!({ "report": [] })];
    steps.resize(200, json!({ "child": helper }));
    for round in 0..40 {
        let mut agent = script.start(json!(steps)).await;
        let report = next(&mut agent).await.expect("report");
        let report: Value = serde_json::from_str(&report).expect("report");
        let group = report["id"].as_i64().expect("id") as libc::pid_t;
        sleep(Duration::from_micros(round * 397 % 9000)).await;

        drop(agent);

        timeout(DEADLINE, async {
            // SAFETY: takes no pointers, and signal 0 only asks whether the group has a member.
            while unsafe { libc::killpg(group, 0) } == 0 {
                sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("round {round} left a helper running"));
    }
}

#[tokio::test]
async fn ending_a_chat_lets_the_agent_finish_first() {
    let lifeline = Lifeline::new().await;
    let script = Script::new();
    // More output than a pipe holds must not stop it from finishing.
    let goodbye = json!({ "stream": "stdout", "bytes": 256 << 10 });
    let mut agent = script
        .start(json!([
            { "print": ["ready"] },
            "closed",
            { "flood": goodbye },
            { "connect": lifeline.address },
        ]))
        .await;
    // Its time to finish must not have to cover its start as well.
    assert_eq!(next(&mut agent).await.as_deref(), Ok("ready"));

    agent.end().await;

    lifeline.connected().await;
}

#[test]
fn dropping_a_chat_outside_tokio_ends_everything() {
    let watching = Runtime::new().expect("runtime");
    let lifeline = watching.block_on(Lifeline::new());
    let script = Script::new();
    let child = script.save("child.json", &lifeline.stubborn());
    let steps = json!([{ "child": child }, { "report": [] }, { "sleep_ms": LONG_MS }]);

    let running = Runtime::new().expect("runtime");
    let mut agent = running.block_on(script.start(steps));
    let folder = folder_of(&running.block_on(next(&mut agent)).expect("report"));
    let child = watching.block_on(lifeline.connected());
    running.shutdown_background();
    drop(agent);

    watching.block_on(assert_ends(child));
    assert!(!folder.exists());
}

fn folder_of(report: &str) -> PathBuf {
    let report: Value = serde_json::from_str(report).expect("report");
    report["folder"].as_str().expect("folder").into()
}

#[tokio::test]
async fn runs_in_an_empty_private_folder() {
    let script = Script::new();
    let mut agent = script
        .start(json!([{ "report": ["CLAUDECODE", "SCRIPTED_AGENT"] }]))
        .await;

    let report = next(&mut agent).await.expect("report");

    let folder = folder_of(&report);
    assert_eq!(std::fs::read_dir(&folder).expect("folder").count(), 0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&folder).expect("folder").permissions();
        assert_eq!(mode.mode() & 0o777, 0o700);
    }
    let env = &serde_json::from_str::<Value>(&report).expect("report")["env"];
    assert_eq!(env["CLAUDECODE"], Value::Null);
    assert!(env["SCRIPTED_AGENT"].is_string());

    agent.end().await;
    assert!(!folder.exists());
}

#[tokio::test]
async fn puts_the_programs_own_folder_on_path() {
    let script = Script::new();
    let mut agent = script.start(json!([{ "report": ["PATH"] }])).await;

    let report = next(&mut agent).await.expect("report");

    let report: Value = serde_json::from_str(&report).expect("report");
    let path = report["env"]["PATH"].as_str().expect("PATH");
    let ours = std::env::var_os("PATH").expect("PATH");
    let own = Path::new(scripted_agent::PROGRAM).parent().expect("folder");
    let expected = std::iter::once(own.to_owned()).chain(std::env::split_paths(&ours));
    assert!(std::env::split_paths(path).eq(expected), "{path}");
}

#[tokio::test]
async fn an_exit_mid_reply_is_agent_stopped() {
    let lifeline = Lifeline::new().await;
    let script = Script::new();
    // The child holds the agent's output open, so the output alone never shows the exit.
    let child = script.save("child.json", &lifeline.stubborn());
    let mut agent = script
        .start(json!([
            { "child": child },
            { "expect": "go" },
            { "print": ["first"] },
            { "write": ["half a li"] },
            { "exit": 3 },
        ]))
        .await;
    let child = lifeline.connected().await;
    agent.send(&json!("go")).expect("send");

    assert_eq!(next(&mut agent).await.as_deref(), Ok("first"));
    let error = next(&mut agent).await.expect_err("half a line");

    assert_eq!(error.code(), "AGENT_STOPPED");
    assert_ends(child).await;
    timeout(DEADLINE, async {
        while agent.send(&json!("more")).is_ok() {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("sending fails once the agent is gone");
}

/// Fails only on Windows, where a read is never ready at once and so can lose to the wait.
#[tokio::test]
async fn a_slow_reader_still_gets_everything_sent_before_the_exit() {
    let line = "long ".repeat(4_000);
    let script = Script::new();
    let steps = json!([{ "print": [line, line, line] }, { "exit": 0 }]);
    let mut agent = script.start(steps).await;

    for _ in 0..3 {
        assert!(next(&mut agent).await.expect("a whole line") == line);
        // Longer than the wait for more output.
        sleep(Duration::from_millis(2_100)).await;
    }
    assert!(next(&mut agent).await.is_err());
}

/// A child in its own session is out of reach, so only the time limit ends the wait.
#[cfg(unix)]
#[tokio::test]
async fn an_exit_is_noticed_while_something_out_of_reach_holds_the_output() {
    let lifeline = Lifeline::new().await;
    let script = Script::new();
    let steps = json!(["leave_session", { "connect": lifeline.address }, "hung_up"]);
    let child = script.save("child.json", &steps);
    let mut agent = script
        .start(json!([{ "child": child }, { "expect": "go" }, { "exit": 0 }]))
        .await;
    let _child = lifeline.connected().await;
    agent.send(&json!("go")).expect("send");

    let error = next(&mut agent).await.expect_err("exited");

    assert_eq!(error.code(), "AGENT_STOPPED");
}

#[tokio::test]
async fn starts_only_a_full_path_to_a_real_program() {
    let script = Script::new();
    let mut programs = vec![PathBuf::from("scripted-agent")];
    if cfg!(windows) {
        programs.push(script.save("agent.cmd", &json!("")));
    }
    for program in programs {
        let launch = Launch {
            program,
            ..script.launch(&json!([]))
        };
        let error = AgentProcess::start(launch).await.err().expect("refused");
        assert_eq!(error.code(), "INVALID_PARAMS");
    }
}

#[tokio::test]
async fn a_single_command_returns_what_it_printed_and_whether_it_worked() {
    let script = Script::new();
    for (code, success) in [(0, true), (3, false)] {
        let steps = json!(["closed", { "write": ["signed in\nas someone"] }, { "exit": code }]);

        let answer = run(script.launch(&steps), DEADLINE).await.expect("answer");

        assert_eq!(answer.text, "signed in\nas someone");
        assert_eq!(answer.success, success);
    }
}

#[tokio::test]
async fn a_single_command_answers_even_if_it_leaves_a_child_behind() {
    let lifeline = Lifeline::new().await;
    let script = Script::new();
    // The child holds the command's output open.
    let child = script.save("child.json", &lifeline.stubborn());
    let steps = json!([{ "child": child }, { "print": ["signed in"] }, { "exit": 0 }]);

    let answer = run(script.launch(&steps), DEADLINE).await;

    let answer = answer.unwrap_or_else(|e| panic!("no answer: {e}"));
    assert_eq!(answer.text, "signed in\n");
    assert!(answer.success);
}

#[tokio::test]
async fn a_single_command_that_prints_too_much_is_an_error() {
    let script = Script::new();
    let endless = json!({ "stream": "stdout", "bytes": 16 << 20 });

    let answer = run(script.launch(&json!([{ "flood": endless }])), DEADLINE).await;

    assert_eq!(answer.err().expect("too much").code(), "AGENT_STOPPED");
}

#[tokio::test]
async fn a_single_command_that_never_finishes_is_ended() {
    let lifeline = Lifeline::new().await;
    let script = Script::new();
    let launch = script.launch(&lifeline.stubborn());
    let running = tokio::spawn(run(launch, Duration::from_secs(3)));
    let program = lifeline.connected().await;

    let error = running.await.expect("join").err().expect("no answer");

    assert_eq!(error.code(), "AGENT_STOPPED");
    assert_ends(program).await;
}
