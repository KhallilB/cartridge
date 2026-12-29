use std::collections::BTreeSet;
use std::env::consts::EXE_SUFFIX;
use std::future::Future;
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};
use tauri::test::{mock_builder, mock_context, noop_assets};
use tokio::sync::{broadcast, Semaphore};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

use super::chat::ProgramChat;
use super::process::{AgentProcess, Launch};
use super::process_tests::{assert_ends, Lifeline, Script, DEADLINE, LONG_MS};
use super::{CliKind, StartOptions};
use crate::agent::config::{AgentConfigStore, AgentError};
use crate::agent::config_tests::MemorySecretStore;
use crate::agent::host::{AgentHost, AgentSendInput, AgentTurnReply};
use crate::agent::usage::{ChatTokens, ChatUsage, Meter, PlanLimit};
use crate::mcp::{start_mcp_server, McpConfig, McpServerHandle};
use crate::persistence::store::ProjectStore;
use crate::runtime::events::{EventBus, StudioEvent, StudioEventKind};
use crate::runtime::registry::{CommandMeta, CommandRegistry, RiskLevel};
use crate::runtime::writer::ProjectWriter;

/// A script of this name prints `unlimited`, and its program is refused while it starts.
const REFUSES: &str = "refuses.json";

/// A made-up agent. Its model is the path of the script it plays.
pub struct Scripted(AgentProcess, pub(super) Meter);

pub async fn start(options: StartOptions) -> Result<Scripted, AgentError> {
    let script = PathBuf::from(options.model.expect("a script"));
    let refuses = script.ends_with(REFUSES);
    let launch = Launch {
        program: options.program,
        args: Vec::new(),
        env: vec![("SCRIPTED_AGENT".into(), script.into())],
    };
    let mut agent = AgentProcess::start(launch).await?;
    if refuses {
        assert_eq!(agent.next_line().await?, "unlimited");
        return Err(AgentError::NotLimited(CliKind::Scripted));
    }
    Ok(Scripted(agent, Meter::default()))
}

impl Scripted {
    /// Reads `{"text": ..}`, `"done"`, `"stopped"` and `"unlimited"`, one on each line.
    pub async fn send(
        &mut self,
        prompt: &str,
        cancel: &CancellationToken,
        mut on_text: impl FnMut(&str) + Send,
    ) -> Result<String, AgentError> {
        self.0.send(&json!({ "say": prompt }))?;
        self.1.begin();
        let (mut reply, mut asked_to_stop) = (String::new(), false);
        loop {
            let line = tokio::select! {
                () = cancel.cancelled(), if !asked_to_stop => {
                    asked_to_stop = true;
                    self.0.send(&json!({ "stop": true }))?;
                    continue;
                }
                line = self.0.next_line() => line?,
            };
            match line.as_str() {
                "done" => return Ok(reply),
                "stopped" => return Err(AgentError::Cancelled),
                "unlimited" => return Err(AgentError::NotLimited(CliKind::Scripted)),
                line => {
                    let line: Value = serde_json::from_str(line).expect("a line of JSON");
                    if let Some(usage) = line.get("usage") {
                        let usage = ChatUsage::deserialize(usage).expect("usage");
                        for limit in usage.limits {
                            self.1.note("made-up", limit);
                        }
                        if let Some(tokens) = usage.tokens {
                            self.1.fill(tokens.used, tokens.window);
                        }
                        continue;
                    }
                    let text = line["text"].as_str().expect("text");
                    on_text(text);
                    reply.push_str(text);
                }
            }
        }
    }
}

type Answer = JoinHandle<Result<AgentTurnReply, AgentError>>;
type EndChat = fn(&App);

/// The chat, its tool server and a scripted agent. The tool `wait` runs until a test lets it end.
struct App {
    host: Arc<AgentHost>,
    server: Arc<McpServerHandle>,
    events: EventBus,
    seen: broadcast::Receiver<StudioEvent>,
    tools_begun: Arc<AtomicUsize>,
    let_tool_end: Arc<Semaphore>,
    /// Made once, because making one takes longer than a burst of text.
    client: reqwest::Client,
    script: Script,
    folder: tempfile::TempDir,
}

impl App {
    async fn new(steps: Value) -> Self {
        Self::with_bus(steps, EventBus::default()).await
    }

    async fn with_bus(steps: Value, events: EventBus) -> Self {
        let folder = tempfile::tempdir().expect("folder");
        let store = ProjectStore::open_unchecked(folder.path()).expect("store");
        let writer = ProjectWriter::spawn(store, events.clone()).expect("writer");
        let mut registry = CommandRegistry::new();
        let let_tool_end = Arc::new(Semaphore::new(0));
        let ends = Arc::clone(&let_tool_end);
        let tools_begun = Arc::new(AtomicUsize::new(0));
        let begun = Arc::clone(&tools_begun);
        let wait = CommandMeta {
            name: "wait".into(),
            description: "Waits".into(),
            risk: RiskLevel::ReadOnly,
            required_capabilities: vec![],
            input_schema: json!({ "type": "object" }),
        };
        let waits = Arc::new(move |_, _| -> crate::runtime::registry::CommandFuture {
            begun.fetch_add(1, Ordering::SeqCst);
            let ends = Arc::clone(&ends);
            Box::pin(async move {
                ends.acquire().await.expect("open").forget();
                Ok(json!({ "waited": true }))
            })
        });
        registry.register(wait, waits).expect("register");
        let registry = Arc::new(registry);
        let capabilities = Arc::new(RwLock::new(BTreeSet::new()));
        let server = start_mcp_server(
            McpConfig::new(folder.path().to_path_buf()),
            Arc::clone(&registry),
            writer.clone(),
            events.clone(),
            Arc::clone(&capabilities),
        );
        let server = Arc::new(server.await.expect("server"));
        let config = AgentConfigStore::new(folder.path(), Arc::new(MemorySecretStore::new()));
        let keys = Arc::clone(&server);
        let host = AgentHost::new(config, registry, writer, events.clone(), capabilities)
            .expect("host")
            .with_programs(move |project_id, agent| {
                Ok((keys.open_chat_key(project_id, agent)?, PathBuf::new()))
            });
        let app = Self {
            host: Arc::new(host),
            server,
            seen: events.subscribe(),
            events,
            tools_begun,
            let_tool_end,
            client: reqwest::Client::new(),
            script: Script::new(),
            folder,
        };
        app.choose(steps);
        app
    }

    /// Picks the scripted agent with these steps. The same file keeps the chat.
    fn choose(&self, steps: Value) {
        self.choose_file("agent.json", steps);
    }

    fn choose_file(&self, name: &str, steps: Value) {
        let model = self
            .script
            .save(name, &steps)
            .to_string_lossy()
            .into_owned();
        self.host
            .choose_cli(CliKind::Scripted, Some(model), None)
            .expect("choose");
    }

    fn send_to(&self, project_id: &str, prompt: &str) -> Answer {
        let (host, project_id, prompt) = (
            Arc::clone(&self.host),
            project_id.to_owned(),
            prompt.to_owned(),
        );
        tokio::spawn(async move {
            host.send_message(AgentSendInput { project_id, prompt })
                .await
        })
    }

    fn send(&self, prompt: &str) -> Answer {
        self.send_to("p1", prompt)
    }

    /// The next event of this kind, skipping the others.
    async fn next(&mut self, kind: StudioEventKind) -> Value {
        loop {
            let event = within(self.seen.recv()).await.expect("event");
            if event.kind == kind {
                return event.payload;
            }
        }
    }

    async fn next_text(&mut self) -> Value {
        self.next(StudioEventKind::AgentMessage).await["delta"].take()
    }

    fn seen_so_far(&mut self) -> Vec<StudioEvent> {
        std::iter::from_fn(|| self.seen.try_recv().ok()).collect()
    }

    /// The files that hold the keys of open chats.
    fn key_files(&self) -> Vec<PathBuf> {
        let files = std::fs::read_dir(self.folder.path()).expect("folder");
        let paths = files.map(|file| file.expect("file").path());
        let is_key = |path: &PathBuf| path.to_string_lossy().contains("mcp-chat-");
        paths.filter(is_key).collect()
    }

    /// Calls `wait` as the running agent would, with its chat's key.
    fn call_tool(&self) -> JoinHandle<Value> {
        let [file] = &self.key_files()[..] else {
            panic!("one open chat");
        };
        let manifest = std::fs::read_to_string(file).expect("key file");
        let manifest: Value = serde_json::from_str(&manifest).expect("JSON");
        let token = manifest["token"].as_str().expect("token").to_owned();
        let url = format!("http://{}/mcp", self.server.addr());
        let body = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "wait" }
        });
        let client = self.client.clone();
        tokio::spawn(async move {
            let request = client.post(url).bearer_auth(token).json(&body);
            let answer = request.send().await.expect("answer");
            answer.json().await.expect("JSON")
        })
    }
}

async fn within<T>(wait: impl Future<Output = T>) -> T {
    timeout(DEADLINE, wait).await.expect("in time")
}

async fn answer(sent: Answer) -> Result<String, AgentError> {
    within(sent).await.expect("join").map(|reply| reply.content)
}

fn text(text: &str) -> Value {
    json!({ "print": [{ "text": text }] })
}

fn cancelled(answer: &Value) -> bool {
    answer["error"]["data"]["code"] == "CANCELLED"
}

#[tokio::test]
async fn one_program_answers_each_message_with_the_chats_own_key() {
    let mut app = App::new(json!([
        { "expect": "Active Cartridge project_id: p1\\n\\nfirst" },
        text("One "), text("lamp"), { "print": ["done"] },
        { "expect": "second" }, text("Two"), { "print": ["done"] },
    ]))
    .await;
    assert!(
        app.key_files().is_empty(),
        "nothing starts before a message"
    );

    let first = within(app.send("first"))
        .await
        .expect("join")
        .expect("reply");
    let key = app.key_files();
    let shown = app.seen_so_far();

    assert_eq!((first.content.as_str(), first.tool_calls), ("One lamp", 0));
    let id = &first.turn_id;
    let shown: Vec<_> = shown.into_iter().map(|e| (e.kind, e.payload)).collect();
    let message = StudioEventKind::AgentMessage;
    assert_eq!(
        shown,
        [
            (
                StudioEventKind::AgentPrompt,
                json!({ "turn_id": id, "text": "first" })
            ),
            (
                message.clone(),
                json!({ "turn_id": id, "delta": "One ", "done": false })
            ),
            (
                message.clone(),
                json!({ "turn_id": id, "delta": "lamp", "done": false })
            ),
            (
                message,
                json!({ "turn_id": id, "content": "One lamp", "done": true })
            ),
        ]
    );
    let after = within(app.call_tool()).await.expect("join");
    assert!(cancelled(&after), "no tools between messages: {after}");
    assert_eq!(answer(app.send("second")).await.as_deref(), Ok("Two"));
    assert_eq!(
        (key.len(), app.key_files()),
        (1, key),
        "the same chat and key"
    );
}

/// Every file under the folder whose text holds one of these.
pub(super) fn files_with(folder: &std::path::Path, marks: &[&str]) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).expect("folder");
    let entries = entries.map(|entry| entry.expect("entry").path());
    entries
        .flat_map(|path| match path.is_dir() {
            true => files_with(&path, marks),
            false => {
                let text = std::fs::read(&path).unwrap_or_default();
                let text = String::from_utf8_lossy(&text);
                let found = marks.iter().any(|mark| text.contains(mark));
                found.then_some(path).into_iter().collect()
            }
        })
        .collect()
}

/// The project's events are kept on disk, so these numbers may travel with the reply only.
#[tokio::test]
async fn a_reply_brings_the_newest_usage_which_no_event_or_file_holds() {
    let usage = ChatUsage {
        limits: vec![PlanLimit {
            minutes: Some(300),
            model: None,
            used_percent: 41,
            resets_at: Some(7_100_200_300),
        }],
        tokens: Some(ChatTokens {
            used: 7_400_500_600,
            window: Some(7_700_800_900),
        }),
    };
    let mut app = App::new(json!([
        { "expect": "first" }, text("One"), { "print": [{ "usage": usage }, "done"] },
        { "expect": "second" }, text("Two"), { "print": ["done"] },
    ]))
    .await;

    // The program names no numbers the second time. A plan read in between may know better limits.
    let later = ChatUsage {
        limits: Vec::new(),
        ..usage.clone()
    };
    for (prompt, usage) in [("first", usage), ("second", later)] {
        let reply = within(app.send(prompt)).await.expect("join");
        assert_eq!(reply.expect("reply").usage, usage, "{prompt}");
    }

    let marks = ["7100200300", "7400500600", "7700800900"];
    let seen = app.seen_so_far();
    let told = |e: &&StudioEvent| {
        marks
            .iter()
            .any(|mark| e.payload.to_string().contains(mark))
    };
    assert!(!seen.is_empty());
    assert_eq!(seen.iter().find(told), None);
    assert_eq!(files_with(app.folder.path(), &marks), Vec::<PathBuf>::new());
}

#[tokio::test]
async fn the_message_after_stop_waits_until_the_stopped_reply_has_ended() {
    let gate = Lifeline::new().await;
    let mut app = App::new(json!([
        { "expect": "first" }, text("One"),
        { "expect": "stop" }, { "connect": gate.address }, "hung_up",
        text("late"), { "print": ["stopped"] },
        { "expect": "second" }, text("Two"), { "print": ["done"] },
    ]))
    .await;
    let first = app.send("first");
    let turn = app.next(StudioEventKind::AgentPrompt).await["turn_id"].take();
    assert_eq!(app.next_text().await, "One");
    let running = app.call_tool();
    app.next(StudioEventKind::AgentToolCall).await;

    assert!(app.host.cancel_turn());
    let ended = within(running).await.expect("join");
    let second = app.send("second");
    let stopping = within(gate.connected()).await;
    let refused = within(app.call_tool()).await.expect("join");
    drop(stopping);

    assert!(cancelled(&ended), "{ended}");
    assert!(cancelled(&refused), "{refused}");
    assert_eq!(answer(first).await, Err(AgentError::Cancelled));
    assert_eq!(answer(second).await.as_deref(), Ok("Two"));
    let shown = app.seen_so_far();
    let errors: Vec<_> = shown
        .iter()
        .filter(|e| e.kind == StudioEventKind::AgentError)
        .map(|e| {
            (
                &e.payload["turn_id"],
                &e.payload["code"],
                &e.payload["chat_ended"],
            )
        })
        .collect();
    let kept = json!(false);
    assert_eq!(errors, [(&turn, &json!("TURN_CANCELLED"), &kept)]);
    assert!(!shown.iter().any(|e| e.payload["delta"] == "late"));
}

#[tokio::test]
async fn picking_another_program_for_the_chats_agent_ends_its_chat() {
    let program = Lifeline::new().await;
    let mut app = App::new(json!([
        { "connect": program.address },
        { "expect": "say" }, text("One"), { "print": ["done"] },
        { "expect": "say" }, text("Two"), { "print": ["done"] },
    ]))
    .await;
    let first = PathBuf::from(scripted_agent::PROGRAM);
    let second = app.folder.path().join(format!("other{EXE_SUFFIX}"));
    std::fs::copy(&first, &second).expect("copy");
    let pick = |app: &App, cli, path| app.host.set_program(cli, path).expect("picked");

    pick(&app, CliKind::Scripted, &first);
    assert_eq!(answer(app.send("a")).await.as_deref(), Ok("One"));
    let running = program.connected().await;

    pick(&app, CliKind::Scripted, &first);
    pick(&app, CliKind::Codex, &second);
    assert_eq!(answer(app.send("b")).await.as_deref(), Ok("Two"));
    let cleared = |e: &StudioEvent| e.kind == StudioEventKind::AgentChatCleared;
    assert!(!app.seen_so_far().iter().any(cleared));

    pick(&app, CliKind::Scripted, &second);
    assert_ends(running).await;
    assert!(app.seen_so_far().iter().any(cleared));
    assert_eq!(answer(app.send("c")).await.as_deref(), Ok("One"));
}

#[cfg(unix)]
#[test]
fn a_chat_started_by_a_link_runs_what_the_link_leads_to() {
    let folder = tempfile::tempdir().expect("folder");
    let target = folder.path().join("target");
    std::fs::write(&target, "").expect("file");
    let link = folder.path().join("link");
    std::os::unix::fs::symlink(&target, &link).expect("link");
    let chat = ProgramChat::default();

    chat.starting(&link);

    assert!(chat.runs(&target));
}

#[cfg(unix)]
#[tokio::test]
async fn picking_where_the_saved_link_leads_keeps_the_chat() {
    let mut app = App::new(json!([
        { "expect": "say" }, text("One"), { "print": ["done"] },
        { "expect": "say" }, text("Two"), { "print": ["done"] },
    ]))
    .await;
    let program = Path::new(scripted_agent::PROGRAM);
    let link = app.folder.path().join("link");
    std::os::unix::fs::symlink(program, &link).expect("link");
    let pick = |app: &App, path| app.host.set_program(CliKind::Scripted, path);
    pick(&app, &link).expect("picked");
    assert_eq!(answer(app.send("a")).await.as_deref(), Ok("One"));

    pick(&app, program).expect("picked");

    assert_eq!(answer(app.send("b")).await.as_deref(), Ok("Two"));
    let cleared = |e: &StudioEvent| e.kind == StudioEventKind::AgentChatCleared;
    assert!(!app.seen_so_far().iter().any(cleared));
}

#[tokio::test]
async fn picking_the_saved_program_once_it_is_back_ends_a_chat_that_ran_another() {
    let program = Lifeline::new().await;
    let mut app = App::new(json!([
        { "connect": program.address },
        { "expect": "say" }, text("One"), { "print": ["done"] },
    ]))
    .await;
    let saved = app.folder.path().join(format!("saved{EXE_SUFFIX}"));
    let put_back = || std::fs::copy(scripted_agent::PROGRAM, &saved).expect("copy");
    let pick = |app: &App| app.host.set_program(CliKind::Scripted, &saved);
    put_back();
    pick(&app).expect("picked");
    std::fs::remove_file(&saved).expect("removed, as by an update");
    // The scripted kind starts its own program, as the usual search would.
    assert_eq!(answer(app.send("a")).await.as_deref(), Ok("One"));
    let running = program.connected().await;

    put_back();
    pick(&app).expect("picked");

    assert_ends(running).await;
    let cleared = |e: &StudioEvent| e.kind == StudioEventKind::AgentChatCleared;
    assert!(app.seen_so_far().iter().any(cleared));
}

#[tokio::test]
async fn a_program_that_does_not_confirm_a_stop_is_ended() {
    let lifeline = Lifeline::new().await;
    let steps = json!([
        { "connect": lifeline.address }, { "expect": "first" }, text("One"), { "sleep_ms": LONG_MS },
    ]);
    let mut app = App::new(steps).await;
    let first = app.send("first");
    let program = lifeline.connected().await;
    app.next_text().await;
    app.choose(json!([{ "expect": "second" }, text("New"), { "print": ["done"] }]));

    app.host.cancel_turn();
    let second = app.send("second");

    assert_eq!(answer(first).await, Err(AgentError::Cancelled));
    assert_ends(program).await;
    assert_eq!(answer(second).await.as_deref(), Ok("New"));
    assert_eq!(
        app.next(StudioEventKind::AgentError).await["chat_ended"],
        true
    );
}

#[tokio::test]
async fn new_chat_project_close_and_another_choice_end_the_program_and_its_child() {
    let (program, child) = (Lifeline::new().await, Lifeline::new().await);
    let end_chat: [(&str, EndChat); 3] = [
        // The app also starts a new chat when a project closes.
        ("new chat or project close", |app| app.host.new_chat("p1")),
        ("another choice", |app| {
            app.choose_file("other.json", json!([]))
        }),
        ("another project", |app| drop(app.send_to("p2", "hello"))),
    ];
    for (how, end_chat) in end_chat {
        for ending in ["done", "{\"text\":\"still answering\"}"] {
            let mut app = App::new(json!([])).await;
            let child_script = app.script.save("child.json", &child.stubborn());
            app.choose(json!([
                { "connect": program.address }, { "child": child_script },
                { "expect": "first" }, text("One"), { "print": [ending] }, { "sleep_ms": LONG_MS },
            ]));
            let first = app.send("first");
            let running = [program.connected().await, child.connected().await];
            assert_eq!(app.next_text().await, "One");
            let unfinished = if ending == "done" {
                assert_eq!(answer(first).await.as_deref(), Ok("One"), "{how}");
                None
            } else {
                app.next_text().await;
                Some(first)
            };
            let key = app.key_files();
            assert_eq!(key.len(), 1);
            // Only for a program that starts after this one.
            app.choose(json!([]));

            end_chat(&app);

            for program in running {
                assert_ends(program).await;
            }
            if let Some(first) = unfinished {
                assert_eq!(answer(first).await, Err(AgentError::Cancelled), "{how}");
            }
            within(async {
                while key.iter().any(|file| file.exists()) {
                    sleep(Duration::from_millis(5)).await;
                }
            })
            .await;
        }
    }
}

#[test]
fn quitting_ends_the_program_before_the_app_is_gone() {
    for ending in ["done", "{\"text\":\"still answering\"}"] {
        let (mut app, lifeline, program, first) = tauri::async_runtime::block_on(async {
            let lifeline = Lifeline::new().await;
            let mut app = App::new(json!([
                { "connect": lifeline.address }, { "expect": "first" },
                text("One"), { "print": [ending] }, { "sleep_ms": LONG_MS },
            ]))
            .await;
            let first = app.send("first");
            let program = lifeline.connected().await;
            app.next(StudioEventKind::AgentMessage).await;
            app.next(StudioEventKind::AgentMessage).await;
            (app, lifeline, program, first)
        });
        let window = mock_builder()
            .manage(Arc::clone(&app.host))
            .build(mock_context(noop_assets()))
            .expect("app");
        assert_eq!(app.key_files().len(), 1);

        crate::on_run_event(window.handle(), tauri::RunEvent::Exit);

        assert!(app.key_files().is_empty(), "ended before the hook returned");
        tauri::async_runtime::block_on(async {
            assert_ends(program).await;
            let _ = answer(first).await;
            app.seen_so_far();
            let late = answer(app.send("late")).await;
            assert_eq!(late, Err(AgentError::Cancelled));
            assert!(
                app.seen_so_far().is_empty(),
                "nothing starts while quitting"
            );
        });
        drop(lifeline);
    }
}

#[tokio::test]
async fn a_message_already_on_its_way_starts_nothing_after_quitting() {
    let app = App::new(json!([])).await;
    let model = app.script.save("agent.json", &json!([]));
    let model = model.to_string_lossy().into_owned();

    app.host.shut_down().await;
    // Where a message is once it has passed its last check for Stop.
    let chat = ProgramChat::default();
    let start = app
        .host
        .start_program(CliKind::Scripted, Some(model), None, "p1", &chat);

    assert_eq!(start.await.err(), Some(AgentError::Cancelled));
    assert!(app.key_files().is_empty());
}

#[tokio::test]
async fn nothing_starts_after_quitting_gave_up_waiting_for_a_program() {
    let app = App::new(json!([])).await;
    let model = app.script.save("agent.json", &json!([]));
    let model = Some(model.to_string_lossy().into_owned());
    let chat = ProgramChat::default();
    let start = || {
        app.host
            .start_program(CliKind::Scripted, model.clone(), None, "p1", &chat)
    };
    let stuck = start().await.unwrap_or_else(|e| panic!("start: {e}"));

    // Cut short, which leaves the same state as reaching the limit.
    let quit = timeout(Duration::from_millis(50), app.host.shut_down()).await;
    assert!(quit.is_err(), "still waiting for the program");

    assert_eq!(start().await.err(), Some(AgentError::Cancelled));
    drop(stuck);
}

#[tokio::test]
async fn a_failed_limit_or_an_exit_ends_the_program_and_the_next_message_starts_over() {
    let lifeline = Lifeline::new().await;
    let unlimited = AgentError::NotLimited(CliKind::Scripted);
    let stopped = AgentError::Stopped("The agent stopped before it finished".into());
    for (last_step, error) in [
        (
            json!({ "print": ["unlimited", { "text": "never shown" }] }),
            unlimited,
        ),
        (json!({ "exit": 0 }), stopped),
    ] {
        let mut app = App::new(json!([
            { "connect": lifeline.address }, { "expect": "first" }, last_step, { "sleep_ms": LONG_MS },
        ]))
        .await;
        let first = app.send("first");
        let program = lifeline.connected().await;

        assert_eq!(answer(first).await, Err(error.clone()));
        assert_ends(program).await;
        assert!(app.key_files().is_empty());
        let shown = app.seen_so_far();
        let kinds: Vec<_> = shown.iter().map(|e| e.kind.clone()).collect();
        assert_eq!(
            kinds,
            [StudioEventKind::AgentPrompt, StudioEventKind::AgentError]
        );
        assert_eq!(shown[1].payload["code"], error.code());
        assert_eq!(shown[1].payload["chat_ended"], true);
        app.choose(json!([{ "expect": "second" }, text("New"), { "print": ["done"] }]));
        assert_eq!(answer(app.send("second")).await.as_deref(), Ok("New"));
    }
}

#[tokio::test]
async fn a_reply_waits_for_its_open_tool_calls() {
    let gate = Lifeline::new().await;
    let mut app = App::new(json!([
        { "expect": "first" }, text("One"),
        { "connect": gate.address }, "hung_up", { "print": ["done"] },
    ]))
    .await;
    let first = app.send("first");
    let reply = gate.connected().await;
    let tool = app.call_tool();
    let started = app.next(StudioEventKind::AgentToolCall).await;
    assert_eq!(started["status"], "started");
    drop(reply);
    // Long enough for a reply that doesn't wait to end and cancel the tool.
    sleep(Duration::from_millis(300)).await;
    assert!(!first.is_finished());

    app.let_tool_end.add_permits(1);

    let result = within(tool).await.expect("join");
    assert_eq!(result["result"]["isError"], false, "{result}");
    let reply = within(first).await.expect("join").expect("reply");
    assert_eq!((reply.content.as_str(), reply.tool_calls), ("One", 1));
    let ended = app.next(StudioEventKind::AgentToolCall).await;
    assert_eq!(ended["status"], "completed");
    assert_eq!(app.next(StudioEventKind::AgentMessage).await["done"], true);
}

#[tokio::test]
async fn a_limit_that_fails_while_starting_ends_the_program_before_any_message() {
    let (program, heard) = (Lifeline::new().await, Lifeline::new().await);
    let mut app = App::new(json!([])).await;
    let steps = json!([
        { "connect": program.address }, { "print": ["unlimited"] },
        { "expect": "say" }, { "connect": heard.address }, { "sleep_ms": LONG_MS },
    ]);
    app.choose_file(REFUSES, steps);

    let first = app.send("first");
    let running = program.connected().await;

    let refused = AgentError::NotLimited(CliKind::Scripted);
    assert_eq!(answer(first).await, Err(refused));
    // No conversation had begun, so none ended.
    assert_eq!(
        app.next(StudioEventKind::AgentError).await["chat_ended"],
        false
    );
    assert!(app.key_files().is_empty());
    assert_ends(running).await;
    let heard = timeout(Duration::from_millis(200), heard.connected()).await;
    assert!(heard.is_err(), "it received a message");
}

/// More text at once than the app's event bus holds.
const BURST: usize = 5_000;

/// A reply with a burst of text that ends while a tool runs. Returns the tool's answer, how many
/// calls the reply counted, and what the chat showed, or `None` if the bus lost some of it.
async fn reply_with_a_burst(
    tool_starts_during_it: bool,
    bus: EventBus,
) -> (Value, usize, Option<Vec<Value>>) {
    let gate = Lifeline::new().await;
    let burst = vec![json!({ "text": "x" }); BURST];
    let steps = json!([
        { "expect": "first" }, { "connect": gate.address }, "hung_up", { "print": burst },
        { "connect": gate.address }, "hung_up", { "print": ["done"] },
    ]);
    let app = App::with_bus(steps, bus).await;
    let mut bus = app.events.subscribe();
    let shown = tokio::task::spawn_blocking(move || {
        let mut tools = Vec::new();
        while let Ok(event) = bus.blocking_recv() {
            if event.kind == StudioEventKind::AgentToolCall {
                tools.push(event.payload);
            } else if event.payload["done"] == true {
                return Some(tools);
            }
        }
        None
    });
    let first = app.send("first");
    drop(gate.connected().await);
    let (tool, end) = if tool_starts_during_it {
        sleep(Duration::from_millis(5)).await;
        (app.call_tool(), gate.connected().await)
    } else {
        let end = gate.connected().await;
        (app.call_tool(), end)
    };
    within(async {
        while app.tools_begun.load(Ordering::SeqCst) == 0 {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    drop(end);
    sleep(Duration::from_millis(300)).await;
    app.let_tool_end.add_permits(1);

    let result = within(tool).await.expect("join");
    let reply = within(first).await.expect("join").expect("reply");
    assert_eq!(reply.content.len(), BURST);
    let shown = within(shown).await.expect("join");
    (result, reply.tool_calls, shown)
}

async fn a_burst_leaves_the_tool_alone(tool_starts_during_it: bool) {
    let waited = json!({ "waited": true });
    for _ in 0..3 {
        // The app's own bus, which overflows, so nothing may depend on it.
        let (result, calls, _) =
            reply_with_a_burst(tool_starts_during_it, EventBus::default()).await;
        assert_eq!(result["result"]["isError"], false, "{result}");
        assert_eq!(calls, 1);

        // One that holds everything, to see all that was shown.
        let roomy = EventBus::new(4 * BURST);
        let (_, _, shown) = reply_with_a_burst(tool_starts_during_it, roomy).await;
        let shown = shown.expect("every event");
        let shown: Vec<_> = shown
            .iter()
            .map(|tool| (&tool["status"], &tool["result"]))
            .collect();
        assert_eq!(
            shown,
            [
                (&json!("started"), &Value::Null),
                (&json!("completed"), &waited)
            ]
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_burst_of_text_does_not_cut_off_a_later_tool_call() {
    a_burst_leaves_the_tool_alone(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_call_that_starts_in_a_burst_of_text_is_shown_until_it_ends() {
    a_burst_leaves_the_tool_alone(true).await;
}
