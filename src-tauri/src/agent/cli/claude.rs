//! Claude Code over its JSON stream, kept to Cartridge's tools (ADR-0022).

use std::ffi::OsString;
use std::iter;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{json, Value};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use super::process::{self, AgentProcess, Launch};
use super::{AgentModel, AgentState, Billing, CliKind, Effort, StartOptions, SERVER_NAME};
use crate::agent::config::AgentError;
use crate::agent::usage::{AnthropicTokens, Meter, PlanLimit, PlanUsage};

/// How long a command, or the program's introduction, may take.
const LIMIT: Duration = Duration::from_secs(30);
const NOT_LIMITED: AgentError = AgentError::NotLimited(CliKind::ClaudeCode);
const INTRODUCE: &str = "initialize";
const STOP: &str = "stop";
const USAGE: &str = "usage";
/// Claude Code names its two main limits by how long they run.
const SESSION: (&str, u64) = ("five_hour", 5 * 60);
const WEEK: (&str, u64) = ("seven_day", 7 * 24 * 60);

/// Chats and the checks before them all start with these, so they see one setup.
const OPTIONS: [&str; 13] = [
    // A conversation over stdin and stdout, with the reply as it is written.
    "--print",
    "--input-format=stream-json",
    "--output-format=stream-json",
    "--verbose",
    "--include-partial-messages",
    "--no-session-persistence",
    // No built-in tools, settings files, other MCP servers, skills or browser.
    "--tools=",
    "--setting-sources=",
    "--strict-mcp-config",
    "--disable-slash-commands",
    "--no-chrome",
    // Plugin hooks need no settings file, and other sessions on this computer can write to it.
    r#"--settings={"disableAllHooks":true,"crossSessionInbound":"hold"}"#,
    // What is not allowed by name is refused without asking.
    "--permission-mode=dontAsk",
];

pub(super) type Env = [(OsString, OsString)];

pub struct Chat {
    /// `None` once the chat has failed.
    program: Option<AgentProcess>,
    /// Set by an opening report that lists nothing but Cartridge.
    limited: bool,
    /// The tools that report named.
    tools: Vec<Value>,
    pub(super) meter: Meter,
}

pub async fn check(program: &Path) -> AgentState {
    check_with(program, &[]).await
}

pub async fn models(program: &Path) -> Result<Vec<AgentModel>, AgentError> {
    models_with(program, &[]).await
}

pub async fn plan_usage(program: &Path) -> Result<PlanUsage, AgentError> {
    plan_usage_with(program, &[]).await
}

pub(super) async fn plan_usage_with(program: &Path, env: &Env) -> Result<PlanUsage, AgentError> {
    let mut agent = AgentProcess::start(launch(program, env, chat_args([]))).await?;
    let usage = read_limits(&mut agent).await;
    agent.end().await;
    usage
}

#[derive(Deserialize)]
struct PlanLimits {
    five_hour: Option<Window>,
    seven_day: Option<Window>,
    model_scoped: Option<Vec<ModelWindow>>,
}

#[derive(Deserialize)]
struct Window {
    utilization: Option<f64>,
    resets_at: Option<String>,
}

#[derive(Deserialize)]
struct ModelWindow {
    display_name: String,
    #[serde(flatten)]
    window: Window,
}

impl Window {
    fn limit(self, minutes: u64) -> Option<PlanLimit> {
        let resets_at = self.resets_at.as_deref().and_then(reset_seconds);
        PlanLimit::new(Some(minutes), self.utilization?, resets_at)
    }
}

async fn read_limits(agent: &mut AgentProcess) -> Result<PlanUsage, AgentError> {
    let introduction = ask(agent, INTRODUCE, &control(INTRODUCE, "initialize")).await?;
    match billing(&introduction["account"]) {
        Ok(Billing::SignIn) => {}
        Ok(_) => return Ok(PlanUsage::NoPlanLimit),
        Err(_) => return Ok(PlanUsage::NotAvailable),
    }
    let mut request = control(USAGE, "get_usage");
    // Without this, Claude Code reads the person's chats of the last seven days.
    request["request"]["skip_behaviors"] = json!(true);
    let limits = ask(agent, USAGE, &request).await?["rate_limits"].take();
    let limits: PlanLimits = serde_json::from_value(limits).map_err(|_| unreadable())?;
    let main = [(limits.five_hour, SESSION.1), (limits.seven_day, WEEK.1)];
    let main = main
        .into_iter()
        .filter_map(|(window, minutes)| window?.limit(minutes));
    let scoped = limits.model_scoped.into_iter().flatten();
    let scoped = scoped.filter(|scoped| !scoped.display_name.trim().is_empty());
    let scoped = scoped.filter_map(|scoped| {
        let model = Some(scoped.display_name);
        let limit = scoped.window.limit(WEEK.1)?;
        Some(PlanLimit { model, ..limit })
    });
    Ok(PlanUsage::of(main.chain(scoped).collect()))
}

pub async fn start(options: StartOptions) -> Result<Chat, AgentError> {
    start_with(options, &[]).await
}

pub(super) async fn check_with(program: &Path, env: &Env) -> AgentState {
    state(program, env).await.unwrap_or_else(|unready| unready)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SignIn {
    logged_in: bool,
    login_expires_at: Option<String>,
}

async fn state(program: &Path, env: &Env) -> Result<AgentState, AgentState> {
    // Without settings files, as in a chat.
    let args = ["--setting-sources=", "auth", "status"].map(OsString::from);
    let status = process::run(launch(program, env, args.into()), LIMIT).await;
    let status = status.map_err(|_| unusable())?.text;
    let status: SignIn = serde_json::from_str(&status).map_err(|_| unusable())?;
    // An API key has no end date. The program says it is signed in even after one has passed.
    let ends = status.login_expires_at.as_deref().map(epoch_seconds);
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = since.map_or(0, |since| since.as_secs());
    if !status.logged_in || ends.flatten().is_some_and(|ends| ends <= now) {
        return Err(AgentState::SignedOut);
    }
    if ends == Some(None) {
        let reason = "Cartridge can't read when this Claude Code sign-in ends.".into();
        return Err(AgentState::Unusable { reason });
    }
    let answer = introduce(program, env).await.map_err(|_| unusable())?;
    Ok(AgentState::Ready {
        billing: billing(&answer["account"])?,
        sign_in_ends: status.login_expires_at,
    })
}

fn unusable() -> AgentState {
    AgentState::Unusable {
        reason: "Cartridge can't use this version of Claude Code.".into(),
    }
}

/// Seconds since 1970 of the one form the program writes, `2001-02-03T04:05:06.000Z`.
pub(super) fn epoch_seconds(utc: &str) -> Option<u64> {
    let shape = utc.replace(|char: char| char.is_ascii_digit(), "9");
    if !matches!(&*shape, "9999-99-99T99:99:99Z" | "9999-99-99T99:99:99.999Z") {
        return None;
    }
    let mut parts = utc.split(['-', 'T', ':', '.', 'Z']);
    let mut next = || parts.next()?.parse::<u32>().ok().map(u64::from);
    let (year, month, day) = (next()?, next()?, next()?);
    let time = next()? * 3600 + next()? * 60 + next()?;
    // Years are counted from March here, so that a leap day comes last.
    let year = year.checked_sub(u64::from(month < 3))?;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day;
    let days = year * 365 + year / 4 - year / 100 + year / 400 + day_of_year;
    Some(days.checked_sub(719_469)? * 86_400 + time)
}

/// The service writes `+00:00` for `Z`, and any number of digits after the seconds.
pub(super) fn reset_seconds(utc: &str) -> Option<u64> {
    let (time, rest) = utc.split_at_checked("9999-99-99T99:99:99".len())?;
    let zone = rest.trim_start_matches(|char: char| char == '.' || char.is_ascii_digit());
    let is_utc = matches!(zone, "Z" | "+00:00");
    is_utc.then(|| epoch_seconds(&format!("{time}Z")))?
}

/// How a chat would be billed, from the `account` in the program's introduction.
fn billing(account: &Value) -> Result<Billing, AgentState> {
    let field = |name: &str| account[name].as_str();
    let provider = field("apiProvider").ok_or_else(unusable)?;
    let key = field("apiKeySource").filter(|&source| source != "none");
    Ok(match (provider, key, field("tokenSource")) {
        ("firstParty", Some(_), _) => Billing::ApiKey,
        ("firstParty", None, None | Some("claude.ai" | "CLAUDE_CODE_OAUTH_TOKEN")) => {
            Billing::SignIn
        }
        ("firstParty", None, Some("none")) => return Err(AgentState::SignedOut),
        // Another cloud, or a token for someone's gateway.
        ("firstParty", None, Some(other)) | (other, ..) => Billing::Other(other.into()),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    value: String,
    display_name: String,
    #[serde(default)]
    supported_effort_levels: Value,
}

pub(super) async fn models_with(program: &Path, env: &Env) -> Result<Vec<AgentModel>, AgentError> {
    let mut answer = introduce(program, env).await?;
    let listed: Vec<Listed> =
        serde_json::from_value(answer["models"].take()).map_err(|_| unreadable())?;
    let model = |listed: Listed| {
        let levels = listed.supported_effort_levels.as_array();
        AgentModel {
            is_default: listed.value == "default",
            id: listed.value,
            name: listed.display_name,
            efforts: levels
                .into_iter()
                .flatten()
                .filter_map(Effort::known)
                .collect(),
            default_effort: None,
        }
    };
    Ok(listed.into_iter().map(model).collect())
}

/// What the program says about itself when started for a chat, before any message.
async fn introduce(program: &Path, env: &Env) -> Result<Value, AgentError> {
    let mut agent = AgentProcess::start(launch(program, env, chat_args([]))).await?;
    let answer = ask(&mut agent, INTRODUCE, &control(INTRODUCE, "initialize")).await;
    agent.end().await;
    answer
}

/// The answer to one request. `Null` if the program refuses it.
async fn ask(agent: &mut AgentProcess, id: &str, request: &Value) -> Result<Value, AgentError> {
    agent.send(request)?;
    let answered = async {
        loop {
            let mut message = read(agent).await?;
            if answers(&message, id) {
                return Ok(message["response"]["response"].take());
            }
        }
    };
    let answer = timeout(LIMIT, answered).await;
    answer.unwrap_or_else(|_| Err(unreadable()))
}

pub(super) async fn start_with(options: StartOptions, env: &Env) -> Result<Chat, AgentError> {
    let helper = options.helper.to_string_lossy();
    let manifest = options.manifest.to_string_lossy();
    let server = json!({ "type": "stdio", "command": helper, "args": ["--manifest", manifest] });
    let servers = json!({ "mcpServers": { SERVER_NAME: server } });
    let model = options.model.map(|model| format!("--model={model}"));
    // Claude Code runs an unsupported `max` or `xhigh` as `high`, and ignores `none` and `minimal`.
    let effort = json!(options.effort);
    let effort = effort.as_str().map(|effort| format!("--effort={effort}"));
    let server = iter::once(format!("--mcp-config={servers}"));
    let args = chat_args(server.chain(model).chain(effort));
    let mut env = env.to_vec();
    if options.effort.is_some() {
        // Claude Code would put the person's own value before `--effort`. Empty counts as unset.
        env.push(("CLAUDE_CODE_EFFORT_LEVEL".into(), "".into()));
    }
    let program = AgentProcess::start(launch(&options.program, &env, args)).await?;
    Ok(Chat {
        program: Some(program),
        limited: false,
        tools: Vec::new(),
        meter: Meter::default(),
    })
}

fn chat_args(more: impl IntoIterator<Item = String>) -> Vec<OsString> {
    let allowed = format!("--allowedTools=mcp__{SERVER_NAME}");
    let options = OPTIONS.into_iter().map(String::from).chain([allowed]);
    options.chain(more).map(OsString::from).collect()
}

fn launch(program: &Path, env: &Env, args: Vec<OsString>) -> Launch {
    // Plugins named in the first would load despite the options. The second stops `@path` reads.
    let guards = [
        ("CLAUDE_CODE_PLUGIN_DIRS", ""),
        ("CLAUDE_CODE_DISABLE_FILE_MENTIONS", "1"),
    ];
    let guards = guards.map(|(name, value)| (name.into(), value.into()));
    Launch {
        program: program.into(),
        args,
        env: guards.into_iter().chain(env.iter().cloned()).collect(),
    }
}

/// Claude Code sends the file an `@` names. A zero-width space stops that even if the switch fails.
fn defused(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(char) = chars.next() {
        safe.push(char);
        if char == '@' && chars.peek().is_some_and(|next| !next.is_whitespace()) {
            safe.push('\u{200B}');
        }
    }
    safe
}

impl Chat {
    pub async fn send(
        &mut self,
        prompt: &str,
        cancel: &CancellationToken,
        on_text: impl FnMut(&str) + Send,
    ) -> Result<String, AgentError> {
        let reply = self.converse(prompt, cancel, on_text).await;
        if !matches!(reply, Ok(_) | Err(AgentError::Cancelled)) {
            // Ends the program at once.
            self.program = None;
        }
        reply
    }

    async fn converse(
        &mut self,
        prompt: &str,
        cancel: &CancellationToken,
        mut on_text: impl FnMut(&str) + Send,
    ) -> Result<String, AgentError> {
        let program = self.program.as_mut().ok_or_else(unreadable)?;
        self.meter.begin();
        let message = json!({ "role": "user", "content": defused(prompt) });
        program.send(&json!({ "type": "user", "message": message }))?;
        // Streamed pieces can be cut off or repeated, so the reply is what was finished.
        let (mut reply, mut shown, mut used_tool) = (Vec::new(), false, false);
        // What has reached the screen of the part now being written.
        let mut streamed = String::new();
        let (mut tokens, mut model) = (AnthropicTokens::default(), String::new());
        // A stopped reply has ended once both of these have arrived.
        let (mut stopping, mut stop_answered, mut ended) = (false, false, false);
        loop {
            let message = tokio::select! {
                biased;
                () = cancel.cancelled(), if !stopping => {
                    stopping = true;
                    program.send(&control(STOP, "interrupt"))?;
                    continue;
                }
                message = read(program) => message?,
            };
            match message["type"].as_str() {
                Some("system") if message["subtype"] == "init" => {
                    if !only_cartridge(&message) {
                        return Err(NOT_LIMITED);
                    }
                    // A server that failed, or was too slow, leaves the chat without its tools.
                    if message["mcp_servers"][0]["status"] != "connected" {
                        return Err(stopped("Claude Code could not reach Cartridge."));
                    }
                    self.limited = true;
                    self.meter.begin();
                    self.tools = message["tools"].as_array().cloned().unwrap_or_default();
                }
                // Nothing counts until a report has confirmed the limits.
                Some("stream_event" | "assistant") if !self.limited => return Err(NOT_LIMITED),
                Some("stream_event") => {
                    let event = &message["event"];
                    let block = &event["content_block"];
                    if foreign(block) {
                        return Err(NOT_LIMITED);
                    }
                    if event["type"] == "content_block_start" {
                        streamed.clear();
                    }
                    // Text on each side of a tool call would otherwise run together.
                    let new_part = block["type"] == "text" && shown;
                    let text = new_part.then_some("\n\n");
                    if let Some(text) = text.or_else(|| event["delta"]["text"].as_str()) {
                        on_text(text);
                        shown = true;
                    }
                    streamed.push_str(event["delta"]["text"].as_str().unwrap_or_default());
                    if let Some(name) = event["message"]["model"].as_str() {
                        name.clone_into(&mut model);
                        self.meter.answered_by(name);
                    }
                    if let Some(used) = tokens.count(event) {
                        self.meter.fill(used, None);
                    }
                }
                Some("rate_limit_event") => note_limits(&mut self.meter, &message),
                Some("assistant") => {
                    let content = message["message"]["content"].as_array();
                    for block in content.into_iter().flatten() {
                        if foreign(block) {
                            return Err(NOT_LIMITED);
                        }
                        if block["type"] == "tool_use" {
                            used_tool = true;
                            streamed.clear();
                            // Only a call that reaches Cartridge shows as a step on screen.
                            if self.tools.contains(&block["name"]) {
                                reply.clear();
                            }
                        }
                        // The program marks its own notices with `error`.
                        let own = message["error"].is_null();
                        if let Some(text) = block["text"].as_str().filter(|_| own) {
                            // Words before a tool are in no final reply, so this is their only way.
                            let began = std::mem::take(&mut streamed);
                            let gap = if shown { "\n\n" } else { "" };
                            let missing = match text.strip_prefix(&began) {
                                // The stream can stop early, leaving a part half shown.
                                Some(rest) if !began.is_empty() => rest.to_owned(),
                                _ if text.trim().is_empty() => String::new(),
                                // Already shown: kept shorter than it streamed, or streamed over again.
                                _ if began.starts_with(text) || began.ends_with(text) => {
                                    String::new()
                                }
                                _ => format!("{gap}{text}"),
                            };
                            if !missing.is_empty() {
                                on_text(&missing);
                                shown = true;
                            }
                            reply.push(text.to_owned());
                        }
                    }
                }
                // The hold setting above is the real guard; this rule is only the second one.
                Some("result") if message["origin"]["kind"] == "peer" => {
                    let why = "Another program sent Claude Code a message, so this chat ended.";
                    return Err(stopped(why));
                }
                Some("result") if stopping => ended = true,
                Some("result") => {
                    let finished = message["subtype"] == "success"
                        && message["is_error"] == false
                        && message["stop_reason"] == "end_turn";
                    if !finished {
                        return Err(failure(&message));
                    }
                    if !self.limited {
                        return Err(NOT_LIMITED);
                    }
                    self.meter.set_window(window_of(&model, &message));
                    let reply = reply.join("\n\n");
                    // As in an API chat, a turn that used a tool may end without words.
                    if reply.trim().is_empty() && !used_tool {
                        return Err(stopped("Claude Code sent an empty reply."));
                    }
                    return Ok(reply);
                }
                _ if answers(&message, STOP) => stop_answered = true,
                _ => {}
            }
            if ended && stop_answered {
                return Err(AgentError::Cancelled);
            }
        }
    }
}

/// Here a share is part of 1, not of 100 as in `get_usage`.
fn note_limits(meter: &mut Meter, message: &Value) {
    let info = &message["rate_limit_info"];
    for (name, minutes) in [SESSION, WEEK] {
        let window = &info["unifiedWindows"][name];
        // Without the full list, the event still tells of the limit it is about.
        let is_about = window.is_null() && info["rateLimitType"] == name;
        let window = if is_about { info } else { window };
        let used = window["utilization"].as_f64().map(|used| used * 100.0);
        let limit = |used| PlanLimit::new(Some(minutes), used, window["resetsAt"].as_u64());
        if let Some(limit) = used.and_then(limit) {
            meter.note(name, limit);
        }
    }
}

/// How much the model that answered can hold. `None` if it isn't clear which one that was.
pub(super) fn window_of(model: &str, result: &Value) -> Option<u64> {
    let models = result["modelUsage"].as_object()?;
    let is_it = |(name, listed): &(&String, &Value)| {
        let canonical = listed["canonicalModel"].as_str();
        is_same_model(name, model) || canonical.is_some_and(|name| is_same_model(name, model))
    };
    let mut named = models.iter().filter(is_it);
    let one = match (named.next(), named.next()) {
        (Some((_, one)), None) => one,
        (None, _) if models.len() == 1 => models.values().next()?,
        _ => return None,
    };
    one["contextWindow"].as_u64()
}

/// The service may add a date to the name, and Claude Code a size such as `[1m]`.
fn is_same_model(listed: &str, answering: &str) -> bool {
    let listed = listed.split('[').next().unwrap_or_default();
    let rest = answering.strip_prefix(listed);
    rest.is_some_and(|rest| {
        let date = rest.strip_prefix('-').unwrap_or_default();
        let is_date = date.len() == 8 && date.bytes().all(|byte| byte.is_ascii_digit());
        rest.is_empty() || is_date
    })
}

fn control(id: &str, subtype: &str) -> Value {
    json!({ "type": "control_request", "request_id": id, "request": { "subtype": subtype } })
}

fn answers(message: &Value, id: &str) -> bool {
    message["type"] == "control_response" && message["response"]["request_id"] == id
}

/// The next message. An error never repeats what the program sent.
async fn read(program: &mut AgentProcess) -> Result<Value, AgentError> {
    let line = program.next_line().await?;
    serde_json::from_str(&line).map_err(|_| unreadable())
}

fn stopped(why: &str) -> AgentError {
    AgentError::Stopped(why.into())
}

fn unreadable() -> AgentError {
    stopped("Claude Code did not answer as Cartridge expects.")
}

/// Why a reply failed, without the program's own words.
fn failure(result: &Value) -> AgentError {
    let said = result["result"].as_str().unwrap_or_default();
    let says = |words: &str| result["is_error"] == true && said.contains(words);
    let full = "This chat or message is too long for Claude Code. Your next message starts over.";
    let why = match result["api_error_status"].as_u64() {
        // A limit's own message may offer `/login`, so it is looked at first.
        Some(429) => "Claude Code has reached a usage limit. Try again later.",
        _ if says("/login") || says("log in again") => return AgentError::SignedOut,
        _ if says("Invalid API key") => "Claude Code's API key is not valid.",
        // A 403 also says it failed to authenticate, and signing in again won't change it.
        Some(403) => "Your Claude account isn't allowed to do this.",
        _ if says("Failed to authenticate") => return AgentError::SignedOut,
        Some(413) => full,
        _ if says("Prompt is too long") || says("context window limit") => full,
        _ if says("output token maximum") || result["stop_reason"] == "max_tokens" => {
            "The reply hit Claude Code's length limit. Ask for something shorter."
        }
        _ => "Claude Code could not answer this message.",
    };
    stopped(why)
}

/// Whether an opening report lists nothing but Cartridge's tools and server.
fn only_cartridge(report: &Value) -> bool {
    let all = |list: &str, ours: fn(&Value) -> bool| {
        let list = report[list].as_array();
        list.is_some_and(|list| list.iter().all(ours))
    };
    all("tools", |tool| tool.as_str().is_some_and(is_ours))
        && all("mcp_servers", |server| server["name"] == SERVER_NAME)
}

/// Whether a part of a reply uses a tool that isn't Cartridge's.
fn foreign(block: &Value) -> bool {
    let kind = block["type"].as_str();
    kind.is_some_and(|kind| kind.ends_with("tool_use"))
        && !block["name"].as_str().is_some_and(is_ours)
}

fn is_ours(tool: &str) -> bool {
    let name = tool.strip_prefix("mcp__");
    let name = name.and_then(|name| name.strip_prefix(SERVER_NAME));
    name.is_some_and(|name| name.starts_with("__"))
}
