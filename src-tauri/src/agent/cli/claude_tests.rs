use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use super::claude::{
    check_with, epoch_seconds, models_with, plan_usage_with, reset_seconds, start_with, window_of,
    Chat,
};
use super::process_tests::{assert_ends, Lifeline, Script, DEADLINE, LONG_MS};
use super::{AgentModel, AgentState, Billing, CliKind, Effort, StartOptions};
use crate::agent::config::AgentError;
use crate::agent::usage::{ChatTokens, PlanLimit, PlanUsage};

const NOT_LIMITED: AgentError = AgentError::NotLimited(CliKind::ClaudeCode);

async fn within<T>(wait: impl Future<Output = T>) -> T {
    timeout(DEADLINE, wait).await.expect("in time")
}

async fn chat(script: &Script, steps: Value) -> Chat {
    let program = script.launch(&steps);
    let options = StartOptions {
        program: program.program,
        helper: PathBuf::from("made-up-helper"),
        manifest: PathBuf::from("made-up-manifest"),
        model: None,
        effort: None,
    };
    let started = start_with(options, &program.env).await;
    started.unwrap_or_else(|e| panic!("did not start: {e}"))
}

async fn send(chat: &mut Chat, prompt: &str) -> (Result<String, AgentError>, Vec<String>) {
    let mut shown = Vec::new();
    let cancel = CancellationToken::new();
    let reply = within(chat.send(prompt, &cancel, |text| shown.push(text.to_owned()))).await;
    (reply, shown)
}

fn heard(prompt: &str) -> Value {
    json!({ "expect": format!("\"content\":{}", json!(prompt)) })
}

fn replies(id: &str, response: Value) -> Value {
    json!({ "type": "control_response", "response": {
        "subtype": "success", "request_id": id, "response": response,
    }})
}

fn init(tools: Value, servers: Value) -> Value {
    json!({ "type": "system", "subtype": "init", "tools": tools, "mcp_servers": servers })
}

fn limited() -> Value {
    init(
        json!(["mcp__cartridge_chat__entity_names"]),
        json!([{ "name": "cartridge_chat", "status": "connected" }]),
    )
}

fn event(event: Value) -> Value {
    json!({ "type": "stream_event", "event": event, "parent_tool_use_id": null })
}

fn block(kind: &str, name: &str) -> Value {
    event(json!({ "type": "content_block_start", "content_block": { "type": kind, "name": name } }))
}

fn delta(text: &str) -> Value {
    event(json!({ "type": "content_block_delta", "delta": { "type": "text_delta", "text": text } }))
}

fn result(subtype: &str, is_error: bool, said: &str) -> Value {
    json!({
        "type": "result", "subtype": subtype, "is_error": is_error, "result": said,
        "stop_reason": "end_turn",
    })
}

/// One finished part of a reply, which follows the pieces that were streamed.
fn part(content: Value) -> Value {
    json!({ "type": "assistant", "message": { "content": [content] } })
}

fn wrote(text: &str) -> Value {
    part(json!({ "type": "text", "text": text }))
}

fn done() -> Value {
    result("success", false, "made-up reply")
}

/// Plays the stand-in through `initialize`, after whatever `auth status` would print.
fn introduces(before: Value, reply: Value) -> Vec<Value> {
    vec![
        json!({ "print": before }),
        json!({ "expect": "\"subtype\":\"initialize\"" }),
        json!({ "print": [replies("initialize", reply)] }),
    ]
}

#[tokio::test]
async fn lists_models_without_a_message() {
    let asked = Lifeline::new().await;
    let script = Script::new();
    let models = json!({ "models": [
        { "value": "default", "displayName": "Default (made up)", "description": "Made up" },
        { "value": "made-up-model", "displayName": "Made-up Model", "supportsEffort": true,
          "supportedEffortLevels": ["low", "ultra", "max"] },
    ]});
    let mut steps = introduces(json!([]), models);
    steps.extend([
        json!({ "expect": "\"type\":\"user\"" }),
        json!({ "connect": asked.address }),
    ]);
    let program = script.launch(&json!(steps));

    let listed = within(models_with(&program.program, &program.env)).await;

    let model = |id: &str, name: &str, is_default, efforts: &[Effort]| AgentModel {
        id: id.into(),
        name: name.into(),
        is_default,
        efforts: efforts.to_vec(),
        default_effort: None,
    };
    assert_eq!(
        listed,
        Ok(vec![
            model("default", "Default (made up)", true, &[]),
            model(
                "made-up-model",
                "Made-up Model",
                false,
                &[Effort::Low, Effort::Max]
            ),
        ])
    );
    let message = timeout(Duration::from_millis(200), asked.connected()).await;
    assert!(message.is_err(), "it was sent a message");
}

async fn checked(before: Value, account: Value) -> AgentState {
    let script = Script::new();
    let steps = introduces(before, json!({ "account": account }));
    let program = script.launch(&json!(steps));
    within(check_with(&program.program, &program.env)).await
}

fn signed_in(ends: Value) -> Value {
    json!([{ "loggedIn": true, "authMethod": "claude.ai", "loginExpiresAt": ends }])
}

fn ready(billing: Billing, ends: Option<&str>) -> AgentState {
    AgentState::Ready {
        billing,
        sign_in_ends: ends.map(str::to_owned),
    }
}

#[tokio::test]
async fn reads_sign_in_and_its_end_date() {
    let account = json!({ "apiProvider": "firstParty" });
    let ends = "2999-02-03T04:05:06.000Z";

    let state = checked(signed_in(json!(ends)), account.clone()).await;
    assert_eq!(state, ready(Billing::SignIn, Some(ends)));

    // The real program exits with 1 when signed out, and still says so.
    let script = Script::new();
    let program = script.launch(&json!([{ "print": [{ "loggedIn": false }] }, { "exit": 1 }]));
    let state = within(check_with(&program.program, &program.env)).await;
    assert_eq!(state, AgentState::SignedOut);

    // The program still says it is signed in after its sign-in has ended.
    let ended = signed_in(json!("2001-02-03T04:05:06.000Z"));
    let state = checked(ended, account.clone()).await;
    assert_eq!(state, AgentState::SignedOut);

    let state = checked(json!(["not a status"]), account).await;
    assert!(matches!(state, AgentState::Unusable { .. }), "{state:?}");
}

#[tokio::test]
async fn names_the_billing_the_chat_will_use() {
    let other = |name: &str| ready(Billing::Other(name.into()), None);
    for (account, expected) in [
        (
            json!({ "apiProvider": "firstParty" }),
            ready(Billing::SignIn, None),
        ),
        (
            json!({ "apiProvider": "firstParty", "tokenSource": "CLAUDE_CODE_OAUTH_TOKEN" }),
            ready(Billing::SignIn, None),
        ),
        (
            json!({ "apiProvider": "firstParty", "tokenSource": "none", "apiKeySource": "ANTHROPIC_API_KEY" }),
            ready(Billing::ApiKey, None),
        ),
        (
            json!({ "apiProvider": "firstParty", "tokenSource": "ANTHROPIC_AUTH_TOKEN" }),
            other("ANTHROPIC_AUTH_TOKEN"),
        ),
        (json!({ "apiProvider": "bedrock" }), other("bedrock")),
        // Signed in only through the person's settings, which a chat does not load.
        (
            json!({ "apiProvider": "firstParty", "tokenSource": "none" }),
            AgentState::SignedOut,
        ),
    ] {
        let state = checked(signed_in(Value::Null), account.clone()).await;
        assert_eq!(state, expected, "{account}");
    }

    let state = checked(signed_in(Value::Null), Value::Null).await;
    assert!(matches!(state, AgentState::Unusable { .. }), "{state:?}");
}

#[tokio::test]
async fn streams_a_reply() {
    let script = Script::new();
    let thinking = event(json!({ "type": "content_block_delta", "delta": {
        "type": "thinking_delta", "thinking": "hidden",
    }}));
    let mut chat = chat(
        &script,
        json!([
            heard("made-up question"),
            { "print": [
                limited(),
                { "type": "system", "subtype": "status" },
                block("text", ""), thinking, delta("One "), delta("lamp."), wrote("One lamp."),
                block("tool_use", "mcp__cartridge_chat__entity_names"),
                { "type": "assistant", "message": { "content": [
                    { "type": "tool_use", "name": "mcp__cartridge_chat__entity_names" },
                ]}},
                block("text", ""), delta("Two."), wrote("Two."),
                done(),
            ]},
        ]),
    )
    .await;

    let (reply, shown) = send(&mut chat, "made-up question").await;

    // The screen already shows what came before the tool, so the reply is what followed it.
    assert_eq!(reply.as_deref(), Ok("Two."));
    assert_eq!(shown, ["One ", "lamp.", "\n\n", "Two."]);
}

#[tokio::test]
async fn stop_keeps_the_conversation() {
    let gate = Lifeline::new().await;
    let script = Script::new();
    let mut chat = chat(
        &script,
        json!([
            heard("first"),
            { "print": [limited(), delta("One")] },
            { "expect": "\"subtype\":\"interrupt\"" },
            { "print": [replies("stop", json!({}))] },
            { "connect": gate.address }, "hung_up",
            { "print": [delta("late"), wrote("late"), result("error_during_execution", true, "")] },
            heard("second"),
            { "print": [limited(), delta("Two"), wrote("Two"), done()] },
        ]),
    )
    .await;
    let cancel = CancellationToken::new();
    {
        let mut first = pin!(chat.send("first", &cancel, |_| cancel.cancel()));
        let held = within(async {
            tokio::select! {
                held = gate.connected() => held,
                answer = &mut first => panic!("returned before the reply ended: {answer:?}"),
            }
        })
        .await;
        drop(held);
        assert_eq!(within(first).await, Err(AgentError::Cancelled));
    }

    let (second, _) = send(&mut chat, "second").await;

    assert_eq!(second.as_deref(), Ok("Two"));
}

#[tokio::test]
async fn a_foreign_tool_or_server_ends_the_chat() {
    let ours = json!({ "name": "cartridge_chat" });
    let theirs = json!({ "name": "cartridge" });
    let tool = json!("mcp__cartridge_chat__entity_names");
    let unsaid = json!({ "type": "system", "subtype": "init" });
    for (what, lines) in [
        (
            "a built-in tool",
            vec![init(json!([tool, "Bash"]), json!([ours]))],
        ),
        (
            "another server's tool",
            vec![init(json!(["mcp__cartridge__entity_names"]), json!([ours]))],
        ),
        (
            "another server",
            vec![init(json!([tool]), json!([ours, theirs]))],
        ),
        ("no tool list", vec![init(Value::Null, json!([ours]))]),
        (
            "an unreadable tool list",
            vec![init(json!([1]), json!([ours]))],
        ),
        ("no server list", vec![init(json!([tool]), Value::Null)]),
        (
            "an unreadable server list",
            vec![init(json!([tool]), json!(["cartridge_chat"]))],
        ),
        ("no lists", vec![unsaid]),
        ("text before a report", vec![delta("early")]),
        ("a finished reply with no report", vec![done()]),
        (
            "a later report",
            vec![limited(), init(json!(["Read"]), json!([ours]))],
        ),
        (
            "a tool in use",
            vec![limited(), block("server_tool_use", "web_search")],
        ),
        (
            "a tool already used",
            vec![
                limited(),
                json!({ "type": "assistant", "message": { "content": [
                    { "type": "tool_use", "name": "Bash" },
                ]}}),
            ],
        ),
    ] {
        let lifeline = Lifeline::new().await;
        let script = Script::new();
        let mut lines = lines;
        lines.extend([delta("after"), done()]);
        let mut chat = chat(
            &script,
            json!([
                { "connect": lifeline.address },
                heard("first"),
                { "print": lines },
                { "sleep_ms": LONG_MS },
            ]),
        )
        .await;
        let program = lifeline.connected().await;

        let (reply, shown) = send(&mut chat, "first").await;

        assert_eq!(reply, Err(NOT_LIMITED), "{what}");
        assert_eq!(shown, Vec::<String>::new(), "{what}");
        // The chat is still held here, so it ended the program itself.
        assert_ends(program).await;
    }
}

#[tokio::test]
async fn an_expired_sign_in_is_signed_out() {
    for (said, signed_out) in [
        (
            "Failed to authenticate. API Error: 401 made-up detail",
            true,
        ),
        ("Not logged in · Please run /login", true),
        ("made-up detail", false),
    ] {
        let script = Script::new();
        // The real program calls this a success, and marks it as an error.
        let mut chat = chat(
            &script,
            json!([heard("first"), { "print": [limited(), result("success", true, said)] }]),
        )
        .await;

        let (reply, _) = send(&mut chat, "first").await;

        let error = reply.expect_err("an error");
        if signed_out {
            assert_eq!(error, AgentError::SignedOut, "{said}");
        } else {
            assert_eq!(error.code(), "AGENT_STOPPED");
            assert!(!error.to_string().contains(said), "it repeats the reply");
        }
    }
}

/// Every start must carry all of these, so this list is written out apart from the adapter's.
const LIMITS: [&str; 14] = [
    "--print",
    "--input-format=stream-json",
    "--output-format=stream-json",
    "--verbose",
    "--include-partial-messages",
    "--no-session-persistence",
    "--tools=",
    "--setting-sources=",
    "--strict-mcp-config",
    "--disable-slash-commands",
    "--no-chrome",
    r#"--settings={"disableAllHooks":true,"crossSessionInbound":"hold"}"#,
    "--permission-mode=dontAsk",
    "--allowedTools=mcp__cartridge_chat",
];

/// Claude Code puts this variable before `--effort`.
#[tokio::test]
async fn a_chosen_effort_wins_over_the_persons_environment() {
    for (effort, kept) in [(Some(Effort::Max), ""), (None, "low")] {
        let folder = tempfile::tempdir().expect("folder");
        let record = folder.path().join("record");
        let name = "CLAUDE_CODE_EFFORT_LEVEL";
        let script = Script::new();
        let mut program = script.launch(&json!([
            { "record": { "to": record, "env": [name] } },
            heard("first"),
            { "print": [limited(), done()] },
        ]));
        program.env.push((name.into(), "low".into()));
        let options = StartOptions {
            program: program.program,
            helper: PathBuf::from("made-up-helper"),
            manifest: PathBuf::from("made-up-manifest"),
            model: None,
            effort,
        };
        let started = start_with(options, &program.env).await;
        let mut chat = started.unwrap_or_else(|e| panic!("did not start: {e}"));
        let _ = send(&mut chat, "first").await;

        let started = std::fs::read_to_string(record).expect("record");
        let started: Value = serde_json::from_str(&started).expect("JSON");
        assert_eq!(started["env"][name], kept, "{effort:?}");
    }
}

#[tokio::test]
async fn every_start_carries_every_limit() {
    let folder = tempfile::tempdir().expect("folder");
    let records = folder.path().join("records");
    let variables = json!({
        "CLAUDE_CODE_PLUGIN_DIRS": "",
        "CLAUDE_CODE_DISABLE_FILE_MENTIONS": "1",
    });
    let names: Vec<_> = variables.as_object().expect("object").keys().collect();
    let record = json!({ "record": { "to": records, "env": names } });

    let script = Script::new();
    let account = json!({ "apiProvider": "firstParty" });
    let mut steps = vec![record.clone()];
    steps.extend(introduces(
        signed_in(Value::Null),
        json!({ "account": account, "models": [] }),
    ));
    steps.extend([
        json!({ "expect": "get_usage" }),
        json!({ "print": [replies("usage", json!({ "rate_limits": {} }))] }),
    ]);
    let program = script.launch(&json!(steps));
    within(check_with(&program.program, &program.env)).await;
    within(models_with(&program.program, &program.env))
        .await
        .expect("models");
    within(plan_usage_with(&program.program, &program.env))
        .await
        .expect("the plan");
    let script = Script::new();
    let program = script.launch(&json!([
        record,
        heard("first"),
        { "print": [limited(), done()] },
    ]));
    let options = StartOptions {
        program: program.program,
        helper: PathBuf::from("made-up-helper"),
        manifest: PathBuf::from("made-up-manifest"),
        model: Some("made-up-model".into()),
        effort: None,
    };
    let started = start_with(options, &program.env).await;
    let mut chat = started.unwrap_or_else(|e| panic!("did not start: {e}"));
    let _ = send(&mut chat, "first").await;

    let recorded = std::fs::read_to_string(records).expect("records");
    let recorded: Vec<Value> = recorded
        .lines()
        .map(|line| serde_json::from_str(line).expect("JSON"))
        .collect();
    let [status, checked, listed, metered, chatted] = &recorded[..] else {
        panic!("five starts: {recorded:?}");
    };
    assert_eq!(
        status["args"],
        json!(["--setting-sources=", "auth", "status"])
    );
    assert_eq!(checked["args"], json!(LIMITS));
    assert_eq!(listed["args"], json!(LIMITS));
    assert_eq!(metered["args"], json!(LIMITS));
    let mut args: Vec<String> = serde_json::from_value(chatted["args"].clone()).expect("args");
    assert_eq!(args.pop().as_deref(), Some("--model=made-up-model"));
    let server = args.pop().expect("the server");
    let server = server.strip_prefix("--mcp-config=").expect("the server");
    assert_eq!(
        serde_json::from_str::<Value>(server).expect("JSON"),
        json!({ "mcpServers": { "cartridge_chat": {
            "type": "stdio",
            "command": "made-up-helper",
            "args": ["--manifest", "made-up-manifest"],
        }}})
    );
    assert_eq!(args, LIMITS);
    for start in &recorded {
        assert_eq!(start["env"], variables);
    }
}

#[tokio::test]
async fn an_at_sign_never_touches_a_path() {
    let sent = [
        ("see @/made-up/file", "see @\u{200B}/made-up/file"),
        ("@~/made-up", "@\u{200B}~/made-up"),
        (r#"see @"made up" file"#, "see @\u{200B}\"made up\" file"),
        ("@./made-up", "@\u{200B}./made-up"),
        ("hello.@/made-up", "hello.@\u{200B}/made-up"),
        ("@@made-up", "@\u{200B}@\u{200B}made-up"),
        ("a @ b,\n@\tand @", "a @ b,\n@\tand @"),
        // What the chat adds for records attached from the game.
        (
            "fix\n\nAttached records and bytes:\n- Sign: @/made-up [schema_id=a entity_id=b]",
            "fix\n\nAttached records and bytes:\n- Sign: @\u{200B}/made-up [schema_id=a entity_id=b]",
        ),
    ];
    let steps: Vec<Value> = sent
        .iter()
        .flat_map(|(_, expected)| {
            let reply = json!({ "print": [limited(), wrote("made up"), done()] });
            [heard(expected), reply]
        })
        .collect();
    let script = Script::new();
    let mut chat = chat(&script, json!(steps)).await;

    for (prompt, _) in sent {
        let (reply, _) = send(&mut chat, prompt).await;
        assert!(
            reply.is_ok(),
            "{prompt:?} was not sent as expected: {reply:?}"
        );
    }
}

#[tokio::test]
async fn a_message_from_another_program_ends_the_chat() {
    let lifeline = Lifeline::new().await;
    let script = Script::new();
    let mut answered = done();
    answered["origin"] = json!({ "kind": "peer" });
    let mut chat = chat(
        &script,
        json!([
            { "connect": lifeline.address },
            heard("first"),
            // A whole reply, so that nothing but its origin is wrong with it.
            { "print": [limited(), delta("made up"), wrote("made up"), answered] },
            { "sleep_ms": LONG_MS },
        ]),
    )
    .await;
    let program = lifeline.connected().await;

    let (reply, _) = send(&mut chat, "first").await;

    let outside = "Another program sent Claude Code a message, so this chat ended.";
    assert_eq!(reply, Err(AgentError::Stopped(outside.into())));
    assert_ends(program).await;
}

#[tokio::test]
async fn the_reply_is_what_the_program_finished_writing() {
    let mut notice = wrote("API Error: made up");
    notice["error"] = json!("server_error");
    for (what, lines) in [
        // A cut part is streamed again, and only the second is finished.
        (
            "streamed twice",
            vec![delta("Lamp"), delta("Lamp lit."), wrote("Lamp lit.")],
        ),
        ("not streamed", vec![wrote("Lamp lit.")]),
        (
            "cut, then finished",
            vec![delta("Lamp"), wrote("Lamp lit."), delta("lost")],
        ),
        ("after a notice", vec![notice, wrote("Lamp lit.")]),
    ] {
        let script = Script::new();
        let mut lines = lines;
        lines.insert(0, limited());
        lines.push(done());
        let mut chat = chat(&script, json!([heard("first"), { "print": lines }])).await;

        let (reply, _) = send(&mut chat, "first").await;

        assert_eq!(reply.as_deref(), Ok("Lamp lit."), "{what}");
    }
}

#[tokio::test]
async fn text_that_was_never_streamed_is_shown_once_and_in_order() {
    let script = Script::new();
    let tool = json!({ "type": "tool_use", "name": "mcp__cartridge_chat__entity_names" });
    let lines = [
        limited(),
        wrote("Looking."),
        part(tool.clone()),
        block("text", ""),
        delta("Still "),
        delta("looking."),
        wrote("Still looking."),
        part(tool),
        wrote("Found."),
        done(),
    ];
    let mut chat = chat(&script, json!([heard("first"), { "print": lines }])).await;

    let (reply, shown) = send(&mut chat, "first").await;

    assert_eq!(reply.as_deref(), Ok("Found."));
    assert_eq!(shown.concat(), "Looking.\n\nStill looking.\n\nFound.");
}

#[tokio::test]
async fn a_part_cut_off_mid_stream_loses_nothing_on_screen() {
    let tool = json!({ "type": "tool_use", "name": "mcp__cartridge_chat__entity_names" });
    let called = [
        block("tool_use", "mcp__cartridge_chat__entity_names"),
        part(tool),
    ];
    // Each begins with a part whose stream stops early, ahead of a tool call.
    for (rest, expected) in [
        (
            [
                vec![wrote("Looking.")],
                called.to_vec(),
                vec![wrote("Found.")],
            ]
            .concat(),
            "Looking.\n\nFound.",
        ),
        // The cut part is never finished, and the next one is never streamed.
        (
            [called.to_vec(), vec![wrote("Look again.")]].concat(),
            "Loo\n\nLook again.",
        ),
        // A part streamed again from its start isn't written a third time.
        (
            [vec![delta("Looking."), wrote("Looking.")], called.to_vec()].concat(),
            "LooLooking.",
        ),
        // The program can also drop the end of a part that it cut.
        ([vec![wrote("Lo")], called.to_vec()].concat(), "Loo"),
        // Each cut part is finished on its own.
        (
            [
                vec![block("text", ""), delta("Nex"), wrote("Next.")],
                called.to_vec(),
            ]
            .concat(),
            "Loo\n\nNext.",
        ),
        // A call that isn't streamed ends the cut part too.
        (
            vec![called[1].clone(), wrote("Look again.")],
            "Loo\n\nLook again.",
        ),
    ] {
        let script = Script::new();
        let began = vec![limited(), block("text", ""), delta("Loo")];
        let lines = [began, rest, vec![done()]].concat();
        let mut chat = chat(&script, json!([heard("first"), { "print": lines }])).await;

        let (_, shown) = send(&mut chat, "first").await;

        assert_eq!(shown.concat(), expected);
    }
}

/// Claude Code turns that call down itself, so no step splits the words on screen.
#[tokio::test]
async fn words_before_a_tool_cartridge_does_not_have_stay_in_the_reply() {
    let script = Script::new();
    let unknown = json!({ "type": "tool_use", "name": "mcp__cartridge_chat__made_up" });
    let lines = [
        limited(),
        wrote("Before."),
        part(unknown),
        wrote("After."),
        done(),
    ];
    let mut chat = chat(&script, json!([heard("first"), { "print": lines }])).await;

    let (reply, _) = send(&mut chat, "first").await;

    assert_eq!(reply.as_deref(), Ok("Before.\n\nAfter."));
}

#[tokio::test]
async fn a_cut_or_blank_reply_is_an_error() {
    let stopped = |reason: Value| {
        let mut result = done();
        result["stop_reason"] = reason;
        result
    };
    let written = [delta("Half a"), wrote("Half a")];
    for (what, lines) in [
        (
            "too long",
            [written.to_vec(), vec![stopped(json!("max_tokens"))]].concat(),
        ),
        (
            "no end",
            [written.to_vec(), vec![stopped(Value::Null)]].concat(),
        ),
        ("nothing", vec![done()]),
        ("only spaces", vec![wrote("  \n "), done()]),
        ("only pieces", vec![delta("Half a"), done()]),
    ] {
        let script = Script::new();
        let mut lines = lines;
        lines.insert(0, limited());
        let mut chat = chat(&script, json!([heard("first"), { "print": lines }])).await;

        let (reply, _) = send(&mut chat, "first").await;

        assert!(
            matches!(reply, Err(AgentError::Stopped(_))),
            "{what}: {reply:?}"
        );
        // The program may stop at the length limit without marking it as an error.
        let named = reply.is_err_and(|error| error.to_string().contains("length limit"));
        assert_eq!(named, what == "too long", "{what}");
    }
}

#[test]
fn a_date_is_read_as_seconds_since_1970() {
    // Worked out by hand: a leap day, the March after one, and a century without one.
    for (date, seconds) in [
        ("1970-01-01T00:00:00.000Z", Some(0)),
        ("2001-02-03T04:05:06.000Z", Some(981_173_106)),
        ("2024-02-29T12:00:00.000Z", Some(1_709_208_000)),
        ("2000-03-01T00:00:00Z", Some(951_868_800)),
        ("2100-03-01T00:00:00.000Z", Some(4_107_542_400)),
        ("made up", None),
    ] {
        assert_eq!(epoch_seconds(date), seconds, "{date}");
    }
}

#[tokio::test]
async fn a_chat_that_cannot_reach_cartridge_ends() {
    let server = |status: &str| json!([{ "name": "cartridge_chat", "status": status }]);
    for servers in [server("failed"), server("pending"), json!([])] {
        let lifeline = Lifeline::new().await;
        let script = Script::new();
        let report = init(json!([]), servers.clone());
        let mut chat = chat(
            &script,
            json!([
                { "connect": lifeline.address },
                heard("first"),
                { "print": [report, delta("made up"), wrote("made up"), done()] },
                { "sleep_ms": LONG_MS },
            ]),
        )
        .await;
        let program = lifeline.connected().await;

        let (reply, shown) = send(&mut chat, "first").await;

        let unreached = AgentError::Stopped("Claude Code could not reach Cartridge.".into());
        assert_eq!(reply, Err(unreached), "{servers}");
        assert_eq!(shown, Vec::<String>::new(), "{servers}");
        assert_ends(program).await;
    }
}

/// The error for a reply the program marked as failed.
async fn refused(status: Value, said: &str) -> AgentError {
    let script = Script::new();
    // The real program calls this a success, and marks it as an error.
    let mut failed = result("success", true, said);
    failed["api_error_status"] = status;
    let mut chat = chat(
        &script,
        json!([heard("first"), { "print": [limited(), failed] }]),
    )
    .await;
    let (reply, _) = send(&mut chat, "first").await;
    reply.expect_err("an error")
}

#[tokio::test]
async fn a_refusal_that_signing_in_cannot_fix_is_not_signed_out() {
    for said in [
        "Failed to authenticate. API Error: 403 This organization has been disabled.",
        "Failed to authenticate. API Error: 403 made-up detail",
    ] {
        let error = refused(json!(403), said).await;
        assert!(matches!(error, AgentError::Stopped(_)), "{said}: {error:?}");
    }
    let revoked = "Failed to authenticate: OAuth token revoked. Please log in again.";
    assert_eq!(refused(json!(403), revoked).await, AgentError::SignedOut);
}

#[tokio::test]
async fn a_usage_limit_and_an_invalid_key_are_named() {
    for (status, said, named) in [
        (
            429,
            "You've hit your made-up limit · resets 7pm",
            "usage limit",
        ),
        (
            429,
            "API Error: Request rejected (429) · made-up",
            "usage limit",
        ),
        (
            401,
            "Invalid API key · Fix external API key",
            "API key is not valid",
        ),
    ] {
        let error = refused(json!(status), said).await;

        assert_eq!(error.code(), "AGENT_STOPPED", "{said}");
        let message = error.to_string();
        assert!(message.contains(named), "{said}: {message}");
        assert!(!message.contains("made-up"), "it repeats the reply");
    }
}

#[tokio::test]
async fn an_end_date_that_cannot_be_read_is_not_ready() {
    let account = json!({ "apiProvider": "firstParty" });
    for date in [
        "2999-02-03",
        "",
        "made up",
        "2001-02-03T04:05:06+00:00",
        "2999-02-03T04:05:06-05:00",
        "2999-02-03T04:05:06.000",
        "2999-02-03T04:05Z",
    ] {
        let state = checked(signed_in(json!(date)), account.clone()).await;
        assert!(
            matches!(state, AgentState::Unusable { .. }),
            "{date:?}: {state:?}"
        );
    }
    // An API key has no end date, and the program may leave the field out.
    let unsaid = json!([{ "loggedIn": true }]);
    assert_eq!(checked(unsaid, account).await, ready(Billing::SignIn, None));
}

#[tokio::test]
async fn a_turn_that_used_a_tool_may_end_without_words() {
    let script = Script::new();
    let used = part(json!({ "type": "tool_use", "name": "mcp__cartridge_chat__entity_names" }));
    let mut chat = chat(
        &script,
        json!([
            heard("first"),
            { "print": [limited(), wrote("Let me look."), used, done()] },
            heard("second"),
            { "print": [limited(), done()] },
        ]),
    )
    .await;

    let (first, _) = send(&mut chat, "first").await;
    // The tool belonged to the first turn, so it doesn't excuse the second.
    let (second, _) = send(&mut chat, "second").await;

    assert_eq!(first.as_deref(), Ok(""));
    assert!(matches!(second, Err(AgentError::Stopped(_))), "{second:?}");
}

#[tokio::test]
async fn a_long_reply_and_a_full_chat_are_named() {
    for (status, said, named) in [
        (
            Value::Null,
            "API Error: Claude's response exceeded the 128000 output token maximum.",
            "length limit",
        ),
        (
            json!(400),
            "Prompt is too long · made-up detail",
            "chat or message is too long",
        ),
        (
            Value::Null,
            "API Error: The model has reached its context window limit.",
            "chat or message is too long",
        ),
        (
            json!(413),
            "Request too large (max 32MB). Made-up detail",
            "chat or message is too long",
        ),
    ] {
        let message = refused(status, said).await.to_string();

        assert!(message.contains(named), "{said}: {message}");
        assert!(!message.contains("made-up"), "it repeats the reply");
    }
}

fn limit(minutes: u64, model: Option<&str>, used_percent: u32, resets_at: u64) -> PlanLimit {
    PlanLimit {
        minutes: Some(minutes),
        model: model.map(str::to_owned),
        used_percent,
        resets_at: Some(resets_at),
    }
}

/// How much of the plan is used, by a program with this account that then answers like this.
async fn plan(account: Value, answer: Value) -> Result<PlanUsage, AgentError> {
    let script = Script::new();
    let mut steps = introduces(json!([]), json!({ "account": account }));
    // Without this field, the program would read the person's chats.
    let request = json!({ "subtype": "get_usage", "skip_behaviors": true });
    steps.extend([
        json!({ "expect": format!("\"request\":{request}") }),
        json!({ "print": [answer] }),
    ]);
    let program = script.launch(&json!(steps));
    within(plan_usage_with(&program.program, &program.env)).await
}

#[tokio::test]
async fn reads_the_plans_limits_without_reading_the_persons_chats() {
    let account = json!({ "apiProvider": "firstParty" });
    let window = |used: Value, resets: Value| json!({ "utilization": used, "resets_at": resets });
    let mut scoped = window(json!(61), json!("2001-02-03T04:05:06Z"));
    scoped["display_name"] = json!("Made-up Model");
    // Without a name it would pass for the whole plan's.
    let mut nameless = scoped.clone();
    nameless["display_name"] = json!(" ");
    let answer = json!({
        "session": { "total_cost_usd": 1 },
        "subscription_type": "made-up plan",
        "rate_limits_available": true,
        "rate_limits": {
            "five_hour": window(json!(12.6), json!("2001-02-03T04:05:06.123456+00:00")),
            "seven_day": window(json!(0), Value::Null),
            "seven_day_opus": null,
            "model_scoped": [nameless, scoped],
            "extra_usage": { "is_enabled": true, "used_credits": 5, "utilization": 6 },
        },
        "behaviors": null,
    });

    let read = plan(account.clone(), replies("usage", answer)).await;

    let mut week = limit(10_080, None, 0, 0);
    week.resets_at = None;
    let limits = vec![
        limit(300, None, 13, 981_173_106),
        week,
        limit(10_080, Some("Made-up Model"), 61, 981_173_106),
    ];
    assert_eq!(read, Ok(PlanUsage::Limits { limits }));

    let unknown = json!({ "rate_limits_available": false, "rate_limits": null });
    let strange = json!({ "rate_limits": { "five_hour": { "utilization": "most" } } });
    let old = json!({ "type": "control_response", "response": {
        "subtype": "error", "request_id": "usage", "error": "made up",
    }});
    for answer in [replies("usage", unknown), replies("usage", strange), old] {
        let read = plan(account.clone(), answer.clone()).await;
        assert!(
            matches!(read, Err(_) | Ok(PlanUsage::NotAvailable)),
            "{answer}"
        );
    }
}

/// An API key or another cloud has no plan, and a token that can't read it may still have one.
#[tokio::test]
async fn only_a_sign_in_has_a_plan() {
    let first = |name: &str, value: &str| json!({ "apiProvider": "firstParty", name: value });
    for (account, expected) in [
        (
            first("apiKeySource", "ANTHROPIC_API_KEY"),
            PlanUsage::NoPlanLimit,
        ),
        (
            first("tokenSource", "ANTHROPIC_AUTH_TOKEN"),
            PlanUsage::NoPlanLimit,
        ),
        (json!({ "apiProvider": "bedrock" }), PlanUsage::NoPlanLimit),
        (first("tokenSource", "none"), PlanUsage::NotAvailable),
    ] {
        let read = plan(account.clone(), Value::Null).await;
        assert_eq!(read, Ok(expected), "{account}");
    }
}

/// The service's own dates have more digits than the program's, and an offset for `Z`.
#[test]
fn a_reset_is_read_however_the_service_writes_it() {
    for (text, seconds) in [
        ("2001-02-03T04:05:06Z", Some(981_173_106)),
        ("2001-02-03T04:05:06.123456+00:00", Some(981_173_106)),
        ("2001-02-03T04:05:06+02:00", None),
        ("2001-02-03", None),
        ("made up, and long enough to cut あ", None),
    ] {
        assert_eq!(reset_seconds(text), seconds, "{text}");
    }
}

#[tokio::test]
async fn a_chat_keeps_the_newest_limits_and_how_full_it_is() {
    let told = |info: Value| json!({ "type": "rate_limit_event", "rate_limit_info": info });
    let window = |used: f64, resets: u64| json!({ "utilization": used, "resetsAt": resets });
    let started = event(
        json!({ "type": "message_start", "message": { "model": "made-up-model", "usage": {
            "input_tokens": 10, "cache_creation_input_tokens": 200,
            "cache_read_input_tokens": 3000, "output_tokens": 1,
        }}}),
    );
    let written = |tokens: u64| {
        event(json!({ "type": "message_delta", "usage": { "output_tokens": tokens } }))
    };
    let mut whole = done();
    // Totals of the whole chat, which must not count as how full it is.
    whole["usage"] = json!({ "input_tokens": 900_000, "output_tokens": 900_000 });
    whole["modelUsage"] = json!({
        "a-helper": { "contextWindow": 1 }, "made-up-model": { "contextWindow": 200_000 },
    });
    let mut two_models = done();
    two_models["modelUsage"] = json!({ "a": { "contextWindow": 1 }, "b": { "contextWindow": 2 } });
    let script = Script::new();
    let mut chat = chat(
        &script,
        json!([
            heard("first"),
            { "print": [
                limited(),
                told(json!({ "unifiedWindows": {
                    "five_hour": window(0.25, 300), "seven_day": window(0.5, 400),
                }})),
                started, delta("One"), wrote("One"), written(7),
                whole,
            ]},
            heard("second"),
            { "print": [
                // Left over from the message before, so a plan read since may know better.
                told(json!({ "rateLimitType": "seven_day", "utilization": 0.9, "resetsAt": 600 })),
                limited(),
                told(json!({ "rateLimitType": "five_hour", "utilization": 0.75, "resetsAt": 500 })),
                told(json!("strange")),
                delta("Two"), wrote("Two"), written(9),
                two_models,
            ]},
        ]),
    )
    .await;

    let (first, _) = send(&mut chat, "first").await;
    assert_eq!(first.as_deref(), Ok("One"));
    let tokens = |used| ChatTokens {
        used,
        window: Some(200_000),
    };
    let usage = chat.meter.usage();
    let expected = [limit(300, None, 25, 300), limit(10_080, None, 50, 400)];
    assert_eq!(usage.limits, expected);
    assert_eq!(usage.tokens, Some(tokens(3_217)));

    let (second, _) = send(&mut chat, "second").await;
    assert_eq!(second.as_deref(), Ok("Two"));
    let usage = chat.meter.usage();
    assert_eq!(usage.limits, [limit(300, None, 75, 500)]);
    // This time nothing said how much was read, so the earlier count stays.
    assert_eq!(usage.tokens, Some(tokens(3_217)));
}

/// The totals go by the name that was asked for, and the reply by the one that answered.
#[test]
fn the_size_is_the_answering_models() {
    let sized = |models: &[(&str, u64)]| {
        let models = models.iter().map(|&(name, size)| {
            let canonical = name.replace("alias", "made-up");
            let model = json!({ "contextWindow": size, "canonicalModel": canonical });
            (name.to_owned(), model)
        });
        json!({ "modelUsage": models.collect::<serde_json::Map<_, _>>() })
    };
    for (models, size) in [
        (&[("made-up-4", 200), ("helper", 1)][..], Some(200)),
        (&[("made-up-4[1m]", 200), ("helper", 1)], Some(200)),
        (&[("alias-4", 200), ("helper", 1)], Some(200)),
        // Without a match, only a single model leaves no doubt.
        (&[("elsewhere", 200)], Some(200)),
        (&[("made-up-4-5", 200), ("helper", 1)], None),
        (&[("made-up", 200), ("helper", 1)], None),
        (&[("made-up-4", 200), ("made-up-4[1m]", 1_000)], None),
        (&[], None),
    ] {
        for named in ["made-up-4", "made-up-4-20010203"] {
            assert_eq!(window_of(named, &sized(models)), size, "{named} {models:?}");
        }
    }
}

/// Against the size of the wrong model, a nearly full chat could look almost empty.
#[tokio::test]
async fn a_size_is_kept_only_for_the_model_it_belongs_to() {
    let named = |model: Value| {
        event(json!({ "type": "message_start", "message": {
            "model": model, "usage": { "input_tokens": 100 },
        }}))
    };
    let written = event(json!({ "type": "message_delta", "usage": { "output_tokens": 1 } }));
    let sized = json!({ "first-4": { "contextWindow": 1_000_000 } });
    let unclear = json!({
        "first-4": { "contextWindow": 1_000_000 },
        "vendor/second-5": { "contextWindow": 200_000 },
    });
    let silent = json!({});
    let known = Some(1_000_000);
    for (second, totals, size) in [
        (json!("second-5"), &unclear, None),
        (json!("first-4"), &silent, known),
        (Value::Null, &unclear, known),
    ] {
        let mut steps = Vec::new();
        for (prompt, model, totals) in [
            ("first", json!("first-4"), &sized),
            ("second", second.clone(), totals),
        ] {
            let mut whole = done();
            whole["modelUsage"] = totals.clone();
            steps.push(heard(prompt));
            steps.push(json!({ "print": [
                limited(), named(model), wrote("Done"), written, whole,
            ]}));
        }
        let script = Script::new();
        let mut chat = chat(&script, json!(steps)).await;
        let mut sizes = Vec::new();
        for prompt in ["first", "second"] {
            send(&mut chat, prompt).await.0.expect("reply");
            sizes.push(chat.meter.usage().tokens.expect("tokens").window);
        }
        assert_eq!(sizes, [known, size], "{second}");
    }
}
