use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::{json, Value};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use super::codex::{check_with, models_with, plan_usage_with, start_with, Chat};
use super::process::Launch;
use super::process_tests::{Script, DEADLINE};
use super::{AgentState, Billing, CliKind, Effort, StartOptions, SERVER_NAME};
use crate::agent::config::AgentError;
use crate::agent::usage::{ChatTokens, PlanLimit, PlanUsage};

const NOT_LIMITED: AgentError = AgentError::NotLimited(CliKind::Codex);
const FEATURES: &str = "code_mode_host   stable             true
shell_tool       stable             true
made_up_feature  under development  true
quiet_feature    under development  false";

/// A stand-in Codex: one script for each of its commands. Keeps the arguments it was given.
struct Codex {
    scripts: Script,
    paths: BTreeMap<&'static str, PathBuf>,
    given: Mutex<Vec<Vec<String>>>,
}

impl Codex {
    fn new(app_server: Vec<Value>) -> Self {
        let codex = Self {
            scripts: Script::new(),
            paths: BTreeMap::new(),
            given: Mutex::default(),
        };
        codex
            .on("app-server", json!(app_server))
            .on("features", prints(FEATURES))
            .on("mcp", prints("[]"))
    }

    fn on(mut self, command: &'static str, steps: Value) -> Self {
        let path = self.scripts.save(&format!("{command}.json"), &steps);
        self.paths.insert(command, path);
        self
    }

    fn launch(&self, args: Vec<String>) -> Launch {
        let script = self.paths[args[0].as_str()].clone();
        self.given.lock().expect("given").push(args);
        Launch {
            program: scripted_agent::PROGRAM.into(),
            args: Vec::new(),
            env: vec![("SCRIPTED_AGENT".into(), script.into())],
        }
    }

    async fn start(&self) -> Result<Chat, AgentError> {
        self.start_with(Some("made-up-model"), None).await
    }

    async fn start_with(
        &self,
        model: Option<&str>,
        effort: Option<Effort>,
    ) -> Result<Chat, AgentError> {
        let options = StartOptions {
            program: PathBuf::new(),
            helper: "made up/helper".into(),
            manifest: "made up/chat.json".into(),
            model: model.map(str::to_owned),
            effort,
        };
        let launch = |args| self.launch(args);
        let started = start_with(&launch, options);
        timeout(DEADLINE, started).await.expect("started in time")
    }

    /// The arguments of `codex app-server`, if it was started.
    fn server_args(&self) -> Option<Vec<String>> {
        self.args_of("app-server")
    }

    fn args_of(&self, command: &str) -> Option<Vec<String>> {
        let given = self.given.lock().expect("given");
        given.iter().find(|args| args[0] == command).cloned()
    }
}

fn prints(text: &str) -> Value {
    json!([{ "print": [text] }, { "exit": 0 }])
}

/// Waits for a request, then answers it. The chat counts its requests from 1.
fn answers(id: u64, method: &str, result: Value) -> Vec<Value> {
    let asked = format!("\"method\":\"{method}\"");
    vec![
        json!({ "expect": asked }),
        json!({ "print": [{ "id": id, "result": result }] }),
    ]
}

fn feature(name: &str, stage: &str) -> Value {
    json!({ "name": name, "stage": stage, "enabled": true })
}

fn ours() -> Value {
    json!({ "name": SERVER_NAME, "tools": { "made_up_tool": {} }, "runtimeStatus": "connected" })
}

/// What Codex answers before the first message. By default every limit holds.
struct Answers {
    /// The model it expects to be asked for.
    model: Value,
    thread: Value,
    features: Value,
    servers: Value,
    settings: Value,
}

impl Default for Answers {
    fn default() -> Self {
        // None of these offers a tool.
        let still_on = [
            feature("code_mode_host", "stable"),
            feature("unified_exec", "stable"),
            feature("daemon_updates", "stable"),
            feature("old_feature", "removed"),
        ];
        Self {
            model: json!("made-up-model"),
            thread: json!({
                "thread": { "id": "t1", "environments": [] },
                "model": "made-up-model",
                "approvalPolicy": "never",
                "sandbox": { "type": "readOnly" },
            }),
            features: json!({ "data": still_on }),
            servers: json!({ "data": [ours()] }),
            settings: json!({
                "web_search": "disabled",
                "agents": { "enabled": false, "max_depth": null },
                "notify": [],
                "skills": { "include_instructions": false, "bundled": null },
            }),
        }
    }
}

impl Answers {
    fn steps(self) -> Vec<Value> {
        let limits = json!({
            "approvalPolicy": "never",
            "approvalsReviewer": "user",
            "ephemeral": true,
            "environments": [],
            "sandbox": "read-only",
            "model": self.model,
        });
        let mut thread = answers(2, "thread/start", self.thread);
        thread[0] = json!({ "expect": limits.to_string() });
        let mut hello = answers(1, "initialize", json!({}));
        // Without this, Codex refuses `environments`.
        hello[0] = json!({ "expect": "\"capabilities\":{\"experimentalApi\":true}" });
        let steps = [
            hello,
            // Asking for `skills/list` here would start a program of the person's.
            thread,
            answers(3, "experimentalFeature/list", self.features),
            answers(4, "mcpServerStatus/list", self.servers),
            answers(5, "config/read", json!({ "config": self.settings })),
        ];
        steps.concat()
    }
}

/// A chat that passes every check and then plays these steps. Its next request is number 6.
async fn chatting(steps: Vec<Value>) -> (Codex, Chat) {
    let codex = Codex::new([Answers::default().steps(), steps].concat());
    let chat = codex.start().await.expect("start");
    (codex, chat)
}

/// A chat whose first message, turn `one`, gets these events.
async fn answering(events: Value) -> (Codex, Chat) {
    let mut steps = begins(6, "one");
    steps.push(json!({ "print": events }));
    chatting(steps).await
}

fn begins(id: u64, turn: &str) -> Vec<Value> {
    answers(id, "turn/start", json!({ "turn": { "id": turn } }))
}

fn delta(turn: &str, item: &str, text: &str) -> Value {
    let params = json!({ "threadId": "t1", "turnId": turn, "itemId": item, "delta": text });
    json!({ "method": "item/agentMessage/delta", "params": params })
}

fn item(event: &str, turn: &str, item: Value) -> Value {
    let params = json!({ "threadId": "t1", "turnId": turn, "item": item });
    json!({ "method": event, "params": params })
}

fn ends(turn: &str, status: &str, error: Value) -> Value {
    let turn = json!({ "id": turn, "status": status, "error": error });
    json!({ "method": "turn/completed", "params": { "threadId": "t1", "turn": turn } })
}

fn whole(id: &str, text: &str) -> Value {
    let message = json!({ "type": "agentMessage", "id": id, "text": text });
    item("item/completed", "one", message)
}

fn tool(turn: &str, server: &str, tool: &str) -> Value {
    let call = json!({ "type": "mcpToolCall", "server": server, "tool": tool });
    item("item/started", turn, call)
}

fn completed(turn: &str) -> Value {
    ends(turn, "completed", Value::Null)
}

async fn send(chat: &mut Chat, on_text: impl FnMut(&str) + Send) -> Result<String, AgentError> {
    let cancel = CancellationToken::new();
    let reply = chat.send("made-up question", &cancel, on_text);
    timeout(DEADLINE, reply).await.expect("a reply in time")
}

/// Sends a message and presses Stop at the first text.
async fn send_and_stop(chat: &mut Chat) -> Result<String, AgentError> {
    let cancel = CancellationToken::new();
    let reply = chat.send("made-up question", &cancel, |_| cancel.cancel());
    timeout(DEADLINE, reply).await.expect("stopped in time")
}

/// How a message fails after one event.
async fn failure(event: &Value) -> AgentError {
    let (_codex, mut chat) = answering(json!([event])).await;
    send(&mut chat, |_| {}).await.expect_err("the chat ends")
}

/// How a chat fails to start after one change to what Codex answers.
async fn refusal(change: impl FnOnce(&mut Answers)) -> Option<AgentError> {
    let mut answers = Answers::default();
    change(&mut answers);
    Codex::new(answers.steps()).start().await.err()
}

#[tokio::test]
async fn lists_models_without_a_message() {
    let model = |id: &str, hidden: bool, is_default: bool| json!({ "id": id, "displayName": id.to_uppercase(), "hidden": hidden, "isDefault": is_default });
    let listed = [
        model("elsewhere", false, true),
        model("small", false, false),
        model("large", false, false),
        model("secret", true, false),
    ];
    let bundled = r#"{"models":[{"slug":"small"},{"slug":"large"}]}"#;
    let list = async |settings: Value| {
        let steps = [
            answers(1, "initialize", json!({})),
            answers(
                2,
                "model/list",
                json!({ "data": listed, "nextCursor": null }),
            ),
            answers(3, "config/read", json!({ "config": settings })),
            answers(
                4,
                "account/read",
                json!({ "account": { "type": "chatgpt" } }),
            ),
        ];
        let codex = Codex::new(steps.concat()).on("debug", prints(bundled));
        let models = models_with(&|args| codex.launch(args)).await;
        models
            .expect("models")
            .into_iter()
            .map(|m| (m.id, m.is_default))
            .collect::<Vec<_>>()
    };
    let named = |models: &[(&str, bool)]| -> Vec<(String, bool)> {
        models
            .iter()
            .map(|&(id, is_default)| (id.into(), is_default))
            .collect()
    };

    let models = list(json!({})).await;
    assert_eq!(
        models,
        named(&[("elsewhere", true), ("small", false), ("large", false)])
    );
    // Models that a settings file adds belong to another service.
    let models = list(json!({ "model": "large", "model_catalog_json": "/made/up.json" })).await;
    assert_eq!(models, named(&[("small", false), ("large", true)]));
}

#[tokio::test]
async fn lists_the_efforts_cartridge_knows() {
    let level = |level: &str| json!({ "reasoningEffort": level, "description": "Made up" });
    let model = |id: &str, default: &str, levels: &[&str]| {
        json!({
            "id": id, "displayName": id, "hidden": false, "isDefault": false,
            "defaultReasoningEffort": default,
            "supportedReasoningEfforts": levels.iter().map(|&l| level(l)).collect::<Vec<_>>(),
        })
    };
    let listed = json!([
        model("some", "low", &["none", "low", "ultra", "persistent"]),
        model("handing-on", "ultra", &["ultra"]),
        { "id": "silent", "displayName": "silent", "hidden": false },
    ]);
    let list = async |settings: Value| {
        let account = json!({ "account": { "type": "chatgpt" } });
        let steps = [
            answers(1, "initialize", json!({})),
            answers(2, "model/list", json!({ "data": listed })),
            answers(3, "config/read", json!({ "config": settings })),
            answers(4, "account/read", account),
        ];
        let codex = Codex::new(steps.concat());
        let models = models_with(&|args| codex.launch(args)).await;
        let models = models.expect("models").into_iter();
        models
            .map(|m| (m.efforts, m.default_effort))
            .collect::<Vec<_>>()
    };

    let known = vec![Effort::Off, Effort::Low];
    assert_eq!(
        list(json!({})).await,
        [
            (known.clone(), Some(Effort::Low)),
            (vec![], None),
            (vec![], None)
        ]
    );
    // With nothing passed, Codex uses the person's own setting before the model's.
    for (own, default) in [("none", Some(Effort::Off)), ("ultra", None)] {
        let models = list(json!({ "model_reasoning_effort": own })).await;
        assert_eq!(models[0], (known.clone(), default));
    }
}

/// How a message is sent at this effort, once Codex has answered `model/list` with this.
async fn sent_at(
    model: Option<&str>,
    effort: Effort,
    listed: Value,
    sent: Value,
) -> Result<String, AgentError> {
    let mut message = begins(7, "one");
    let mut params = json!({
        "threadId": "t1", "input": [{ "type": "text", "text": "made-up question" }],
    });
    if !sent.is_null() {
        params["effort"] = sent;
    }
    // Whole, so that a level nobody expects fails it too.
    let request = json!({ "id": 7, "method": "turn/start", "params": params });
    message[0] = json!({ "expect": request.to_string() });
    message.push(json!({ "print": [whole("a", "Done"), completed("one")] }));
    let asked = Answers {
        model: json!(model),
        ..Answers::default()
    };
    let steps = [asked.steps(), answers(6, "model/list", listed), message];
    let codex = Codex::new(steps.concat());
    let mut chat = codex.start_with(model, Some(effort)).await.expect("start");
    send(&mut chat, |_| {}).await
}

#[tokio::test]
async fn passes_an_effort_only_while_the_model_lists_it() {
    let lists = |id: &str| {
        let levels = json!([{ "reasoningEffort": "high" }, { "reasoningEffort": "low" }]);
        json!({ "data": [{ "id": id, "supportedReasoningEfforts": levels }] })
    };
    let named = Some("made-up-model");
    for (model, effort, listed, sent) in [
        (named, Effort::High, lists("made-up-model"), json!("high")),
        // Codex says which model its default is.
        (None, Effort::High, lists("made-up-model"), json!("high")),
        (named, Effort::Max, lists("made-up-model"), Value::Null),
        (named, Effort::High, lists("another-model"), Value::Null),
        // What an error looks like: the chat goes on at Codex's own default.
        (named, Effort::High, Value::Null, Value::Null),
    ] {
        let reply = sent_at(model, effort, listed.clone(), sent).await;
        assert_eq!(
            reply.as_deref(),
            Ok("Done"),
            "{model:?} {effort:?} {listed}"
        );
    }
}

#[tokio::test]
async fn every_message_carries_the_effort() {
    let levels = json!([{ "reasoningEffort": "high" }]);
    let listed =
        json!({ "data": [{ "id": "made-up-model", "supportedReasoningEfforts": levels }] });
    let mut steps = [Answers::default().steps(), answers(6, "model/list", listed)].concat();
    for (id, turn) in [(7, "one"), (8, "two")] {
        let mut message = begins(id, turn);
        message[0] = json!({ "expect": "\"effort\":\"high\"" });
        steps.extend(message);
        let reply = json!({ "type": "agentMessage", "id": turn, "text": turn });
        steps.push(json!({ "print": [item("item/completed", turn, reply), completed(turn)] }));
    }
    let codex = Codex::new(steps);
    let chat = codex.start_with(Some("made-up-model"), Some(Effort::High));
    let mut chat = chat.await.expect("start");

    assert_eq!(send(&mut chat, |_| {}).await.as_deref(), Ok("one"));
    assert_eq!(send(&mut chat, |_| {}).await.as_deref(), Ok("two"));
}

#[tokio::test]
async fn a_chat_that_is_not_limited_asks_for_no_models() {
    let folder = tempfile::tempdir().expect("folder");
    let asked = folder.path().join("asked");
    let mut open = Answers::default();
    open.settings["web_search"] = json!("live");
    let mut list = answers(6, "model/list", json!({ "data": [] }));
    list.insert(1, json!({ "record": { "to": asked, "env": [] } }));
    let codex = Codex::new([open.steps(), list].concat());

    let started = codex.start_with(Some("made-up-model"), Some(Effort::High));
    assert_eq!(started.await.err(), Some(NOT_LIMITED));
    assert!(!asked.exists(), "asked for the models first");
}

#[tokio::test]
async fn reads_sign_in() {
    let ready = |billing| AgentState::Ready {
        billing,
        sign_in_ends: None,
    };
    for (kind, exit, expected) in [
        ("chatgpt", 0, ready(Billing::SignIn)),
        ("apiKey", 0, ready(Billing::ApiKey)),
        ("gcp", 0, ready(Billing::Other("gcp".into()))),
        ("chatgpt", 1, AgentState::SignedOut),
    ] {
        let account = json!({ "account": { "type": kind } });
        let steps = [
            answers(1, "initialize", json!({})),
            answers(2, "account/read", account),
        ];
        let codex = Codex::new(steps.concat()).on("login", json!([{ "exit": exit }]));
        assert_eq!(check_with(&|args| codex.launch(args)).await, expected);
    }
}

/// A local model, or a service with its own key, works without a Codex sign-in.
#[tokio::test]
async fn needs_no_sign_in_when_the_model_service_asks_for_none() {
    let nobody = |requires: bool| json!({ "account": null, "requiresOpenaiAuth": requires });
    let check_after = async |exit: i32, account: Value| {
        let steps = [
            answers(1, "initialize", json!({})),
            answers(2, "account/read", account),
        ];
        let codex = Codex::new(steps.concat()).on("login", json!([{ "exit": exit }]));
        check_with(&|args| codex.launch(args)).await
    };
    let check = |account| check_after(1, account);
    let ready = |billing: &str| AgentState::Ready {
        billing: Billing::Other(billing.into()),
        sign_in_ends: None,
    };
    assert_eq!(check(nobody(false)).await, ready("no sign-in"));
    // A service with its own sign-in, such as Amazon Bedrock, still has an account.
    let elsewhere = json!({ "account": { "type": "amazonBedrock" }, "requiresOpenaiAuth": false });
    assert_eq!(check(elsewhere).await, ready("amazonBedrock"));
    // `login status` can pass on a stored sign-in that no longer works.
    for exit in [0, 1] {
        for account in [nobody(true), json!({ "account": null })] {
            assert_eq!(check_after(exit, account).await, AgentState::SignedOut);
        }
    }

    // The listed models are OpenAI's, so only the person's own default is offered.
    let listed = [json!({ "id": "made-up", "displayName": "Made Up", "hidden": false })];
    let steps = [
        answers(1, "initialize", json!({})),
        answers(
            2,
            "model/list",
            json!({ "data": listed, "nextCursor": null }),
        ),
        answers(3, "config/read", json!({ "config": {} })),
        answers(4, "account/read", nobody(false)),
    ];
    let codex = Codex::new(steps.concat());
    let models = models_with(&|args| codex.launch(args)).await;
    assert_eq!(models.expect("models"), []);
}

#[tokio::test]
async fn turns_off_every_feature_but_the_tool_link() {
    let codex = Codex::new(Answers::default().steps());
    codex.start().await.expect("start");

    let args = codex.server_args().expect("started");
    // Listing the servers already starts Codex.
    for args in [&args, &codex.args_of("mcp").expect("listed")] {
        let off = args.iter().filter(|arg| arg.starts_with("--disable"));
        let off: Vec<_> = off.collect();
        assert_eq!(off, ["--disable=shell_tool", "--disable=made_up_feature"]);
    }
    for setting in [
        "web_search=\"disabled\"",
        "agents.enabled=false",
        "notify=[]",
        "skills.include_instructions=false",
    ] {
        assert!(args.iter().any(|arg| arg == setting), "{setting}");
    }

    let nothing = json!([{ "exit": 0 }]);
    let failed = json!([{ "print": [FEATURES] }, { "exit": 1 }]);
    let unclear = |line: &str| prints(&format!("{FEATURES}\n{line}"));
    let no_value = unclear("another_feature");
    for unreadable in [unclear("another stable maybe"), no_value, nothing, failed] {
        let codex = Codex::new(Vec::new()).on("features", unreadable);
        assert_eq!(codex.start().await.err(), Some(NOT_LIMITED));
        assert_eq!(codex.server_args(), None);
    }
}

#[tokio::test]
async fn a_limit_that_did_not_take_hold_stops_the_chat() {
    assert_eq!(refusal(|_| {}).await, None);
    let mut no_value = feature("shell_tool", "stable");
    no_value["enabled"].take();
    let still_on = [feature("shell_tool", "stable")];
    for features in [
        json!({ "data": still_on }),
        json!({ "data": [no_value] }),
        json!({ "data": [] }),
        json!({ "data": [feature("code_mode_host", "stable")], "nextCursor": "more" }),
    ] {
        let refused = refusal(|codex| codex.features = features.clone()).await;
        assert_eq!(refused, Some(NOT_LIMITED), "{features}");
    }
    for (setting, value) in [
        ("approvalPolicy", json!("on-request")),
        ("sandbox", json!({ "type": "workspaceWrite" })),
    ] {
        let refused = refusal(|codex| codex.thread[setting] = value).await;
        assert_eq!(refused, Some(NOT_LIMITED), "{setting}");
    }
    for (setting, value) in [
        ("web_search", json!("live")),
        ("web_search", Value::Null),
        ("agents", json!({ "enabled": true })),
        ("agents", Value::Null),
        ("notify", json!(["made-up-program"])),
        ("notify", Value::Null),
        ("skills", json!({ "include_instructions": true })),
        ("skills", json!({ "include_instructions": null })),
        ("skills", Value::Null),
    ] {
        let refused = refusal(|codex| codex.settings[setting] = value.clone()).await;
        assert_eq!(refused, Some(NOT_LIMITED), "{setting} {value}");
    }
}

#[tokio::test]
async fn a_chat_with_an_environment_does_not_start() {
    // One is enough for a tool that edits files, or for a program from the person's settings.
    for environments in [json!([{ "id": "local" }]), Value::Null] {
        let refused = refusal(|codex| {
            codex.thread["thread"]["environments"] = environments.clone();
        });
        assert_eq!(refused.await, Some(NOT_LIMITED), "{environments}");
    }
    let not_named = refusal(|codex| codex.thread["thread"] = json!({ "id": "t1" }));
    assert_eq!(not_named.await, Some(NOT_LIMITED));
    // What a version without the option may answer.
    let not_started = refusal(|codex| codex.thread = Value::Null);
    assert_eq!(not_started.await, Some(NOT_LIMITED));
}

#[tokio::test]
async fn turns_off_every_server_in_the_persons_settings() {
    let names = ["cartridge", "odd.\"name\" here"];
    let listed = names.map(|name| json!({ "name": name }));
    let codex = Codex::new(Answers::default().steps());
    let codex = codex.on("mcp", prints(&json!(listed).to_string()));
    codex.start().await.expect("start");

    let args = codex.server_args().expect("started");
    let servers = args.iter().find(|arg| arg.starts_with("mcp_servers="));
    let servers: toml::Table = servers.expect("servers").parse().expect("TOML");
    let expected = json!({ "mcp_servers": {
        names[0]: { "enabled": false },
        names[1]: { "enabled": false },
        SERVER_NAME: {
            "enabled": true,
            "command": "made up/helper",
            "args": ["--manifest", "made up/chat.json"],
            "default_tools_approval_mode": "approve",
        },
    } });
    assert_eq!(json!(servers), expected);

    let codex = Codex::new(Vec::new()).on("mcp", prints("not a list"));
    assert_eq!(codex.start().await.err(), Some(NOT_LIMITED));
    assert_eq!(codex.server_args(), None);
}

/// A chat would refuse to start, so the row must not say Ready first.
#[tokio::test]
async fn is_not_ready_while_the_person_has_a_server_with_our_name() {
    let theirs = json!([{ "name": SERVER_NAME }]).to_string();
    let codex = Codex::new(Vec::new())
        .on("login", json!([{ "exit": 0 }]))
        .on("mcp", prints(&theirs));

    let state = check_with(&|args| codex.launch(args)).await;

    let reason = format!("Rename the server {SERVER_NAME} in your Codex settings first.");
    assert_eq!(state, AgentState::Unusable { reason });
}

#[tokio::test]
async fn says_when_the_person_has_a_server_with_our_name() {
    // Codex would give ours the settings of theirs, such as its folder.
    let theirs = json!([{ "name": SERVER_NAME, "transport": { "type": "stdio" } }]);
    let codex = Codex::new(Vec::new()).on("mcp", prints(&theirs.to_string()));

    let refused = codex.start().await.err().expect("an error").to_string();

    assert!(refused.contains(SERVER_NAME), "{refused}");
    assert_eq!(codex.server_args(), None);
}

#[tokio::test]
async fn another_servers_tools_stop_the_chat_before_the_first_message() {
    let other = |tools: Value, status: Value| {
        let other = json!({ "name": "made-up", "tools": tools, "runtimeStatus": status });
        json!({ "data": [ours(), other] })
    };

    let off = other(json!({}), json!("disabled"));
    assert_eq!(refusal(|codex| codex.servers = off).await, None);
    for servers in [
        other(json!({ "reads_files": {} }), json!("disabled")),
        // Its tools may still arrive.
        other(json!({}), json!("starting")),
        other(json!({}), Value::Null),
        json!({ "data": [ours()], "nextCursor": "more" }),
        json!({ "unknown": [] }),
    ] {
        let refused = refusal(|codex| codex.servers = servers.clone()).await;
        assert_eq!(refused, Some(NOT_LIMITED), "{servers}");
    }
    let mut no_tools = ours();
    no_tools["tools"] = json!({});
    for servers in [json!([]), json!([no_tools])] {
        let refused = refusal(|codex| codex.servers = json!({ "data": servers })).await;
        assert_eq!(refused.expect("an error").code(), "AGENT_STOPPED");
    }
}

#[tokio::test]
async fn declines_every_request_it_does_not_know() {
    let request = json!({ "id": "r1", "method": "made/up", "params": {} });
    let error = json!({ "code": -32601, "message": "Not allowed in this chat" });
    let declined = json!({ "id": "r1", "error": error }).to_string();
    let asks = [json!({ "print": [request] }), json!({ "expect": declined })];
    let mut steps = Answers::default().steps();
    steps.splice(1..1, asks);

    assert_eq!(Codex::new(steps).start().await.err(), None);
}

#[tokio::test]
async fn streams_a_reply() {
    let (_codex, mut chat) = answering(json!([
        delta("one", "a", "I will "),
        delta("one", "a", "look."),
        whole("a", "I will look."),
        tool("one", SERVER_NAME, "made_up_tool"),
        delta("another", "x", "not this reply"),
        completed("another"),
        // Not every model streams its text.
        whole("b", "It has two maps."),
        // Codex's own ways to list and read what a server has. The screen shows neither.
        tool("one", "codex", "list_mcp_resources"),
        whole("c", "One is a cave."),
        tool("one", SERVER_NAME, "read_mcp_resource"),
        whole("d", "It is dark."),
        completed("one"),
    ]))
    .await;
    let mut shown = Vec::new();

    let reply = send(&mut chat, |text| shown.push(text.to_owned())).await;

    // The screen already keeps the words before a tool call as a message of their own.
    let after = ["It has two maps.", "\n\nOne is a cave.", "\n\nIt is dark."];
    assert_eq!(reply.as_deref(), Ok(after.concat().as_str()));
    assert_eq!(shown, [&["I will ", "look."], &after[..]].concat());
}

#[tokio::test]
async fn a_reply_is_what_codex_finished_not_what_it_streamed() {
    let cut = delta("one", "a", "It has ");
    for (case, events, expected) in [
        (
            "sent again under a new name",
            json!([cut, whole("b", "Two maps.")]),
            "Two maps.",
        ),
        (
            "sent again",
            json!([cut, delta("one", "a", "Two"), whole("a", "Two maps.")]),
            "Two maps.",
        ),
        (
            "finished twice",
            json!([whole("a", "Two"), whole("a", "Two maps.")]),
            "Two maps.",
        ),
        (
            "changed at the end",
            json!([cut, whole("a", "Two maps.")]),
            "Two maps.",
        ),
        (
            "two at once",
            json!([
                delta("one", "a", "One"),
                delta("one", "b", "Two"),
                delta("one", "a", " map."),
                whole("a", "One map."),
                whole("b", "Two maps."),
            ]),
            "One map.\n\nTwo maps.",
        ),
        (
            "one is blank",
            json!([
                whole("a", "One map."),
                whole("b", ""),
                whole("c", "Two maps.")
            ]),
            "One map.\n\nTwo maps.",
        ),
    ] {
        let mut events = events;
        events
            .as_array_mut()
            .expect("events")
            .push(completed("one"));
        let (_codex, mut chat) = answering(events).await;
        assert_eq!(
            send(&mut chat, |_| {}).await.as_deref(),
            Ok(expected),
            "{case}"
        );
    }
}

#[tokio::test]
async fn a_reply_without_words_keeps_the_chat() {
    let mut steps = begins(6, "one");
    let quiet = [
        whole("a", "I will look."),
        tool("one", SERVER_NAME, "made_up_tool"),
        completed("one"),
    ];
    steps.push(json!({ "print": quiet }));
    steps.extend(begins(7, "two"));
    let answer = json!({ "type": "agentMessage", "id": "b", "text": "next" });
    steps.push(json!({ "print": [item("item/completed", "two", answer), completed("two")] }));
    let (_codex, mut chat) = chatting(steps).await;

    assert_eq!(send(&mut chat, |_| {}).await.as_deref(), Ok(""));
    assert_eq!(send(&mut chat, |_| {}).await.as_deref(), Ok("next"));
}

#[tokio::test]
async fn a_message_codex_refuses_ends_the_chat() {
    let error = json!({ "code": -32600, "message": "made up" });
    let refuses = json!({ "print": [{ "id": 6, "error": error }] });
    let steps = vec![json!({ "expect": "turn/start" }), refuses];
    let (_codex, mut chat) = chatting(steps).await;

    let refused = send(&mut chat, |_| {}).await.expect_err("refused");

    assert_eq!(refused.code(), "AGENT_STOPPED");
}

#[tokio::test]
async fn a_tool_that_is_not_cartridges_ends_the_chat() {
    let command = |event| item(event, "one", json!({ "type": "commandExecution" }));
    for event in [
        command("item/started"),
        command("item/completed"),
        tool("one", "made-up", "made_up_tool"),
        tool("one", "codex", "reads_files"),
    ] {
        assert_eq!(failure(&event).await, NOT_LIMITED, "{event}");
    }
    // A script that an earlier message left running.
    let earlier = failure(&tool("before", SERVER_NAME, "made_up_tool")).await;
    assert_eq!(earlier.code(), "AGENT_STOPPED");
}

/// Codex answers a request to stop this turn. The turn must be named.
fn interrupted(id: u64, turn: &str) -> Vec<Value> {
    let stop = json!({ "threadId": "t1", "turnId": turn }).to_string();
    let answer = json!({ "id": id, "result": {} });
    let end = ends(turn, "interrupted", Value::Null);
    vec![json!({ "expect": stop }), json!({ "print": [answer, end] })]
}

#[tokio::test]
async fn stop_keeps_the_conversation() {
    let mut steps = begins(6, "one");
    steps.push(json!({ "print": [delta("one", "a", "stopped")] }));
    steps.extend(interrupted(7, "one"));
    steps.extend(begins(8, "two"));
    let next = json!({ "type": "agentMessage", "id": "b", "text": "next" });
    steps.push(json!({ "print": [
        whole("a", "stopped too late"),
        item("item/completed", "two", next),
        completed("two"),
    ] }));
    let (_codex, mut chat) = chatting(steps).await;

    assert_eq!(send_and_stop(&mut chat).await, Err(AgentError::Cancelled));
    assert_eq!(send(&mut chat, |_| {}).await.as_deref(), Ok("next"));
}

#[tokio::test]
async fn stop_waits_until_codex_has_named_the_turn() {
    let mut steps = begins(6, "one");
    steps.insert(1, json!({ "sleep_ms": 100 }));
    steps.extend(interrupted(7, "one"));
    let (_codex, mut chat) = chatting(steps).await;

    let cancel = CancellationToken::new();
    cancel.cancel();
    let reply = chat.send("made-up question", &cancel, |_| {});
    let reply = timeout(DEADLINE, reply).await.expect("stopped in time");

    assert_eq!(reply, Err(AgentError::Cancelled));
}

#[tokio::test]
async fn only_codex_confirming_a_stop_counts_as_one() {
    // It finished first, so a script it started may still be running.
    let mut steps = begins(6, "one");
    steps.push(json!({ "print": [delta("one", "a", "done")] }));
    steps.push(json!({ "expect": "turn/interrupt" }));
    steps.push(json!({ "print": [completed("one")] }));
    let (_codex, mut chat) = chatting(steps).await;
    let finished = send_and_stop(&mut chat).await.expect_err("not confirmed");
    assert_eq!(finished.code(), "AGENT_STOPPED");

    let by_itself = failure(&ends("one", "interrupted", Value::Null)).await;
    assert_eq!(by_itself.code(), "AGENT_STOPPED");
}

/// Nothing else keeps the person's skill files out of a chat.
#[tokio::test]
async fn a_name_after_a_dollar_sign_stays_text() {
    let texts = [
        ("$made-up", "$\u{200b}made-up"),
        ("Use US$made-up now", "Use US$\u{200b}made-up now"),
        ("$$made-up", "$\u{200b}$\u{200b}made-up"),
        ("[$made-up](/a/file)", "[$\u{200b}made-up](/a/file)"),
        // Text from the game comes after what the person wrote.
        (
            "Who?\n\nAttached records and bytes:\n- $made-up",
            "Who?\n\nAttached records and bytes:\n- $\u{200b}made-up",
        ),
    ];
    // Each text is the first message of a chat, then a later one.
    for (first, sent_first) in texts {
        let mut steps = Vec::new();
        let all = [(first, sent_first)].into_iter().chain(texts);
        for (id, (_, sent)) in (6..).zip(all.clone()) {
            let mut turn = begins(id, "one");
            let input = json!([{ "type": "text", "text": sent }]);
            turn[0] = json!({ "expect": format!("\"input\":{input}") });
            turn.push(json!({ "print": [completed("one")] }));
            steps.extend(turn);
        }
        let (_codex, mut chat) = chatting(steps).await;
        for (asked, _) in all {
            let cancel = CancellationToken::new();
            let reply = chat.send(asked, &cancel, |_| {});
            let reply = timeout(DEADLINE, reply).await;
            assert_eq!(reply.expect("sent as text").as_deref(), Ok(""), "{asked}");
        }
    }
}

#[tokio::test]
async fn says_why_codex_could_not_answer() {
    let failed = |info: Value, message: &str| {
        let error = json!({ "codexErrorInfo": info, "message": message });
        ends("one", "failed", error)
    };
    let http = |status: u16| json!({ "httpConnectionFailed": { "httpStatusCode": status } });
    let unsupported =
        r#"{"detail":"The 'made-up' model is not supported for made-up@example.com"}"#;
    let model = "Codex can't use this model with your sign-in. Choose another one.";
    let signed_out = AgentError::SignedOut.to_string();
    for (event, expected) in [
        (failed(json!("unauthorized"), ""), signed_out.as_str()),
        (failed(http(401), ""), signed_out.as_str()),
        (failed(json!("modelNotFound"), ""), model),
        (failed(json!("other"), unsupported), model),
        (
            failed(json!("usageLimitExceeded"), ""),
            "You have reached your Codex usage limit.",
        ),
        (
            failed(json!("contextWindowExceeded"), ""),
            "This chat is too long for the model. Start a new chat.",
        ),
        (
            failed(http(500), "names made-up@example.com"),
            "Codex could not answer.",
        ),
    ] {
        assert_eq!(failure(&event).await.to_string(), expected, "{event}");
    }
    let unreadable = failure(&json!("not JSON")).await;
    assert_eq!(unreadable.code(), "AGENT_STOPPED");
}

fn window(used: i64, minutes: Value, resets: Value) -> Value {
    json!({ "usedPercent": used, "windowDurationMins": minutes, "resetsAt": resets })
}

fn limit(minutes: Option<u64>, used_percent: u32, resets_at: Option<u64>) -> PlanLimit {
    PlanLimit {
        minutes,
        model: None,
        used_percent,
        resets_at,
    }
}

async fn plan(account: Value, answer: Value) -> Result<PlanUsage, AgentError> {
    let mut steps = [
        answers(1, "initialize", json!({})),
        answers(2, "account/read", account),
        answers(3, "account/rateLimits/read", answer),
    ];
    // Without this, the answer also holds what the person bought.
    let params = json!({ "excludeResetCreditDetails": true });
    let asked = format!("\"method\":\"account/rateLimits/read\",\"params\":{params}");
    steps[2][0] = json!({ "expect": asked });
    let codex = Codex::new(steps.concat());
    let launch = |args| codex.launch(args);
    timeout(DEADLINE, plan_usage_with(&launch))
        .await
        .expect("read in time")
}

#[tokio::test]
async fn reads_the_plans_limits_and_nothing_else() {
    let account = json!({ "account": { "type": "chatgpt", "email": "made-up" } });
    let answer = |primary: Value, secondary: Value| {
        json!({ "accountId": "made-up", "rateLimits": {
            "primary": primary, "secondary": secondary,
            "planType": "made-up", "credits": { "balance": "1" },
        }})
    };
    let hours = window(12, json!(300), json!(1_000));
    let unnamed = window(99, Value::Null, Value::Null);
    for (answered, limits) in [
        (
            answer(hours.clone(), unnamed),
            vec![limit(Some(300), 12, Some(1_000)), limit(None, 99, None)],
        ),
        (
            answer(Value::Null, hours),
            vec![limit(Some(300), 12, Some(1_000))],
        ),
    ] {
        let read = plan(account.clone(), answered).await;
        assert_eq!(read, Ok(PlanUsage::Limits { limits }));
    }

    let negative = window(-1, json!(300), Value::Null);
    for answered in [
        answer(Value::Null, Value::Null),
        answer(json!("strange"), negative),
        // What an error looks like, as from a version without this request.
        Value::Null,
    ] {
        let read = plan(account.clone(), answered.clone()).await;
        assert!(
            matches!(read, Err(_) | Ok(PlanUsage::NotAvailable)),
            "{answered}"
        );
    }
}

#[tokio::test]
async fn only_a_sign_in_has_a_plan() {
    for (account, requires, expected) in [
        (
            json!({ "type": "apiKey" }),
            true,
            Some(PlanUsage::NoPlanLimit),
        ),
        (
            json!({ "type": "amazonBedrock" }),
            false,
            Some(PlanUsage::NoPlanLimit),
        ),
        (Value::Null, false, Some(PlanUsage::NoPlanLimit)),
        (Value::Null, true, None),
    ] {
        let account = json!({ "account": account, "requiresOpenaiAuth": requires });
        let read = plan(account.clone(), Value::Null).await;
        assert_eq!(read.ok(), expected, "{account}");
    }
}

#[tokio::test]
async fn one_models_limit_is_never_the_whole_plans() {
    let account = json!({ "account": { "type": "chatgpt" } });
    let hours = window(12, json!(300), json!(1_000));
    let bucket = |name: Value| json!({ "limitName": name, "primary": hours });
    let plans = limit(Some(300), 12, Some(1_000));
    let models = |name: &str| PlanLimit {
        model: Some(name.into()),
        ..plans.clone()
    };
    let single = |id: Value| {
        let mut single = bucket(json!("Made-up Model"));
        single["limitId"] = id;
        single
    };
    for (answered, limits) in [
        (
            json!({ "rateLimits": single(json!("made_up")), "rateLimitsByLimitId": {
                "a_model": bucket(json!("Made-up Model")),
                "codex": bucket(Value::Null),
                "unnamed": bucket(Value::Null),
                // The window refuses a blank name, and the whole answer with it.
                " ": bucket(Value::Null),
            }}),
            vec![plans.clone(), models("Made-up Model"), models("unnamed")],
        ),
        // Older versions have no map.
        (
            json!({ "rateLimits": single(json!("made_up")) }),
            vec![models("Made-up Model")],
        ),
        (
            json!({ "rateLimits": single(json!("codex")), "rateLimitsByLimitId": null }),
            vec![plans.clone()],
        ),
        (
            json!({ "rateLimits": single(Value::Null), "rateLimitsByLimitId": {} }),
            vec![plans.clone()],
        ),
    ] {
        let read = plan(account.clone(), answered.clone()).await;
        assert_eq!(read, Ok(PlanUsage::Limits { limits }), "{answered}");
    }
}

/// Reading the plan starts Codex too, so it is held to a chat's limits.
#[tokio::test]
async fn a_plan_is_read_with_everything_turned_off() {
    let account = json!({ "account": { "type": "apiKey" } });
    let steps = [
        answers(1, "initialize", json!({})),
        answers(2, "account/read", account),
    ];
    let theirs = json!([{ "name": "made-up" }]).to_string();
    let codex = Codex::new(steps.concat()).on("mcp", prints(&theirs));

    let read = plan_usage_with(&|args| codex.launch(args)).await;

    assert_eq!(read, Ok(PlanUsage::NoPlanLimit));
    let expected = [
        "app-server",
        "-c",
        "mcp_servers={\"made-up\"={enabled=false}}",
        "-c",
        "web_search=\"disabled\"",
        "-c",
        "agents.enabled=false",
        "-c",
        "notify=[]",
        "-c",
        "skills.include_instructions=false",
        "--disable=shell_tool",
        "--disable=made_up_feature",
    ];
    assert_eq!(codex.server_args().expect("started"), expected);
}

fn told(limits: Value) -> Value {
    json!({ "method": "account/rateLimits/updated", "params": { "rateLimits": limits } })
}

#[tokio::test]
async fn a_chat_keeps_the_newest_limits_and_how_full_it_is() {
    let filled = |thread: &str, last: u64, window: Value| {
        let usage = json!({
            "last": { "totalTokens": last }, "total": { "totalTokens": 900_000 },
            "modelContextWindow": window,
        });
        let params = json!({ "threadId": thread, "turnId": "one", "tokenUsage": usage });
        json!({ "method": "thread/tokenUsage/updated", "params": params })
    };
    let hours = |used| window(used, json!(300), json!(1_000));
    let week = window(40, json!(10_080), json!(2_000));
    let own = |name: Value, used| json!({ "limitId": "made-up", "limitName": name, "primary": hours(used) });
    let (_codex, mut chat) = answering(json!([
        told(json!({ "limitId": "codex", "primary": hours(10), "secondary": week })),
        filled("t1", 5_000, json!(200_000)),
        filled("another", 1, Value::Null),
        // A later update names only what changed, and may leave out what was said before.
        told(json!({ "limitId": null, "primary": window(11, Value::Null, Value::Null) })),
        told(own(json!("Made-up Model"), 90)),
        told(own(Value::Null, 91)),
        // Nothing said whose limit this is, and it isn't the plan's.
        told(json!({ "limitId": "unnamed", "primary": hours(99) })),
        told(json!("strange")),
        whole("a", "Done"),
        completed("one"),
    ]))
    .await;

    assert_eq!(send(&mut chat, |_| {}).await.as_deref(), Ok("Done"));

    let models = PlanLimit {
        model: Some("Made-up Model".into()),
        ..limit(Some(300), 91, Some(1_000))
    };
    let expected = [
        limit(Some(300), 11, Some(1_000)),
        limit(Some(10_080), 40, Some(2_000)),
        models,
    ];
    let usage = chat.meter.usage();
    assert_eq!(usage.limits, expected);
    let tokens = ChatTokens {
        used: 5_000,
        window: Some(200_000),
    };
    assert_eq!(usage.tokens, Some(tokens));
}

/// Codex tells them apart by place, so neither may take the place of the other.
#[tokio::test]
async fn two_limits_without_a_length_stay_two() {
    let unnamed = |used| window(used, Value::Null, Value::Null);
    let (_codex, mut chat) = answering(json!([
        told(json!({ "primary": unnamed(10), "secondary": unnamed(20) })),
        told(json!({ "secondary": unnamed(21) })),
        whole("a", "Done"),
        completed("one"),
    ]))
    .await;

    send(&mut chat, |_| {}).await.expect("reply");

    let expected = [limit(None, 10, None), limit(None, 21, None)];
    assert_eq!(chat.meter.usage().limits, expected);
}

/// The person's plan may have been read since, and an old number must not replace that.
#[tokio::test]
async fn a_reply_brings_only_the_limits_named_while_it_was_written() {
    let hours = |used| json!({ "primary": window(used, json!(300), json!(1_000)) });
    let mut steps = begins(6, "one");
    steps.push(json!({ "print": [
        told(hours(85)), whole("a", "One"), completed("one"),
        // Sent after the first reply, but read only with the second message.
        told(hours(86)),
    ]}));
    let mut second = begins(7, "two");
    let reply = json!({ "type": "agentMessage", "id": "b", "text": "Two" });
    let week = json!({ "secondary": window(3, json!(10_080), Value::Null) });
    second.push(json!({ "print": [
        told(week), item("item/completed", "two", reply), completed("two"),
    ]}));
    steps.extend(second);
    let (_codex, mut chat) = chatting(steps).await;

    assert_eq!(send(&mut chat, |_| {}).await.as_deref(), Ok("One"));
    assert_eq!(
        chat.meter.usage().limits,
        [limit(Some(300), 85, Some(1_000))]
    );
    assert_eq!(send(&mut chat, |_| {}).await.as_deref(), Ok("Two"));
    assert_eq!(chat.meter.usage().limits, [limit(Some(10_080), 3, None)]);
}
