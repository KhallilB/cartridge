//! Chats through `codex app-server`, with the person's own sign-in and only Cartridge's tools.

use std::path::Path;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use super::process::{run, AgentProcess, Launch};
use super::{AgentModel, AgentState, Billing, CliKind, Effort, StartOptions, SERVER_NAME};
use crate::agent::config::AgentError;
use crate::agent::usage::{Meter, PlanLimit, PlanUsage};

const NOT_LIMITED: AgentError = AgentError::NotLimited(CliKind::Codex);
const COMMAND_LIMIT: Duration = Duration::from_secs(20);

/// Without these, Codex can't call an MCP tool.
const TOOL_LINK: &str = "code_mode_";
/// Codex 0.179.0 keeps these on. Neither offers a tool once `shell_tool` is off.
const ALWAYS_ON: [&str; 2] = ["unified_exec", "daemon_updates"];

/// The limits that every model counts towards. Any others belong to one model.
const WHOLE_PLAN: &str = "codex";

/// Makes the launch for some arguments, so that a test can play a script instead.
type Command<'a> = &'a (dyn Fn(Vec<String>) -> Launch + Send + Sync);

fn installed(program: &Path) -> impl Fn(Vec<String>) -> Launch + Send + Sync + '_ {
    |args| Launch {
        program: program.into(),
        args: args.into_iter().map(Into::into).collect(),
        env: Vec::new(),
    }
}

pub async fn check(program: &Path) -> AgentState {
    check_with(&installed(program)).await
}

pub(super) async fn check_with(codex: Command<'_>) -> AgentState {
    match billing(codex).await {
        Ok(billing) => AgentState::Ready {
            billing,
            sign_in_ends: None,
        },
        Err(AgentError::SignedOut) => AgentState::SignedOut,
        Err(error) => AgentState::Unusable {
            reason: error.to_string(),
        },
    }
}

async fn billing(codex: Command<'_>) -> Result<Billing, AgentError> {
    let status = run(codex(words("login status")), COMMAND_LIMIT).await?;
    let mut server = Server::start(codex, None).await?;
    let answer = server.ask("account/read", json!({})).await?;
    // `login status` speaks only of an OpenAI sign-in, which another service doesn't need.
    if !status.success && answer["requiresOpenaiAuth"] != false {
        return Err(AgentError::SignedOut);
    }
    billed(&answer)
}

fn billed(answer: &Value) -> Result<Billing, AgentError> {
    match answer["account"]["type"].as_str() {
        Some("chatgpt") => Ok(Billing::SignIn),
        Some("apiKey") => Ok(Billing::ApiKey),
        Some(other) => Ok(Billing::Other(other.into())),
        None if needs_no_sign_in(answer) => Ok(Billing::Other("no sign-in".into())),
        None => Err(AgentError::SignedOut),
    }
}

/// A local model, or a service with its own key, answers without a Codex sign-in.
fn needs_no_sign_in(account: &Value) -> bool {
    account["account"].is_null() && account["requiresOpenaiAuth"] == false
}

pub async fn models(program: &Path) -> Result<Vec<AgentModel>, AgentError> {
    models_with(&installed(program)).await
}

pub(super) async fn models_with(codex: Command<'_>) -> Result<Vec<AgentModel>, AgentError> {
    let mut server = Server::start(codex, None).await?;
    let mut models = server.ask_list("model/list", json!({})).await?;
    models.retain(|model| model["hidden"] == false);
    let settings = server.ask("config/read", json!({})).await?["config"].take();
    // The listed models are OpenAI's, which need a sign-in; the default is the person's own.
    if needs_no_sign_in(&server.ask("account/read", json!({})).await?) {
        return Ok(Vec::new());
    }
    if settings["model_catalog_json"].is_string() {
        // An added model belongs to another service, and Codex doesn't say to which one.
        let bundled = run(codex(words("debug models --bundled")), COMMAND_LIMIT).await?;
        let bundled: Value = read(&bundled.text)?;
        let bundled = bundled["models"].as_array().ok_or_else(unreadable)?;
        models.retain(|model| bundled.iter().any(|own| own["slug"] == model["id"]));
    }
    let chosen = &settings["model"];
    let own_effort = &settings["model_reasoning_effort"];
    let models = models.iter().map(|model| {
        Some(AgentModel {
            id: model["id"].as_str()?.into(),
            name: model["displayName"].as_str()?.into(),
            is_default: *chosen == model["id"] || (chosen.is_null() && model["isDefault"] == true),
            efforts: efforts(model),
            default_effort: Effort::known(match own_effort {
                Value::Null => &model["defaultReasoningEffort"],
                own => own,
            }),
        })
    });
    models.collect::<Option<_>>().ok_or_else(unreadable)
}

fn efforts(model: &Value) -> Vec<Effort> {
    let levels = model["supportedReasoningEfforts"].as_array();
    let levels = levels.into_iter().flatten();
    levels
        .filter_map(|level| Effort::known(&level["reasoningEffort"]))
        .collect()
}

pub async fn plan_usage(program: &Path) -> Result<PlanUsage, AgentError> {
    plan_usage_with(&installed(program)).await
}

pub(super) async fn plan_usage_with(codex: Command<'_>) -> Result<PlanUsage, AgentError> {
    let mut server = Server::start(codex, None).await?;
    if billed(&server.ask("account/read", json!({})).await?)? != Billing::SignIn {
        return Ok(PlanUsage::NoPlanLimit);
    }
    // Leaves out the details of what the person may have bought on top.
    let request = json!({ "excludeResetCreditDetails": true });
    let answer = server.ask("account/rateLimits/read", request).await?;
    Ok(PlanUsage::of(plan_limits(&answer)))
}

fn plan_limits(answer: &Value) -> Vec<PlanLimit> {
    let single = &answer["rateLimits"];
    let buckets = answer["rateLimitsByLimitId"].as_object();
    let mut buckets: Vec<_> = match buckets.filter(|buckets| !buckets.is_empty()) {
        Some(buckets) => buckets.iter().map(|(id, b)| (id.as_str(), b)).collect(),
        // What older versions answer.
        None => vec![(bucket_id(single), single)],
    };
    buckets.sort_by_key(|&(id, _)| id != WHOLE_PLAN);
    let limits = buckets.into_iter().flat_map(|(id, bucket)| {
        let limits = limits_in(id, bucket).into_iter();
        limits.filter_map(move |(_, mut limit)| {
            if id != WHOLE_PLAN && limit.model.is_none() {
                // Without any name it would pass for the whole plan's.
                if id.trim().is_empty() {
                    return None;
                }
                limit.model = Some(id.into());
            }
            Some(limit)
        })
    });
    limits.collect()
}

fn bucket_id(bucket: &Value) -> &str {
    bucket["limitId"].as_str().unwrap_or(WHOLE_PLAN)
}

/// Each limit with a name that no other has. One that isn't the whole plan's names its model.
fn limits_in(id: &str, bucket: &Value) -> Vec<(String, PlanLimit)> {
    let model = bucket["limitName"].as_str();
    let model = model.filter(|name| id != WHOLE_PLAN && !name.trim().is_empty());
    let limits = ["primary", "secondary"].into_iter().filter_map(|place| {
        let window = &bucket[place];
        let minutes = window["windowDurationMins"].as_u64();
        let used = window["usedPercent"].as_f64()?;
        let limit = PlanLimit::new(minutes, used, window["resetsAt"].as_u64())?;
        let model = model.map(str::to_owned);
        Some((format!("{id} {place}"), PlanLimit { model, ..limit }))
    });
    limits.collect()
}

pub async fn start(options: StartOptions) -> Result<Chat, AgentError> {
    let program = options.program.clone();
    let codex = installed(&program);
    start_with(&codex, options).await
}

pub(super) async fn start_with(
    codex: Command<'_>,
    options: StartOptions,
) -> Result<Chat, AgentError> {
    let mut server = Server::start(codex, Some(&our_server(&options))).await?;
    let limits = json!({
        "approvalPolicy": "never",
        // The person's own settings may let another model approve things.
        "approvalsReviewer": "user",
        "ephemeral": true,
        // Without a place to work in, Codex can't start a program or look at a file.
        "environments": [],
        "sandbox": "read-only",
        "model": options.model,
    });
    let started = server.ask("thread/start", limits).await;
    let started = started.map_err(|_| NOT_LIMITED)?;
    let thread = started["thread"]["id"].clone();
    let whole = json!({ "threadId": thread });
    let features = server.ask_list("experimentalFeature/list", whole.clone());
    let features = features.await.map_err(|_| NOT_LIMITED)?;
    let servers = server.ask_list("mcpServerStatus/list", whole);
    let servers = servers.await.map_err(|_| NOT_LIMITED)?;
    let settings = server.ask("config/read", json!({})).await;
    let settings = settings.map_err(|_| NOT_LIMITED)?["config"].take();
    let is_ours = |server: &Value| server["name"] == SERVER_NAME;
    let has_tools = |server: &Value| server["tools"] != json!({});
    // One that is still starting has no tools yet.
    let is_off = |server: &Value| !has_tools(server) && server["runtimeStatus"] == "disabled";
    let is_limited = started["thread"]["environments"] == json!([])
        && started["sandbox"]["type"] == "readOnly"
        && started["approvalPolicy"] == "never"
        && settings["web_search"] == "disabled"
        && settings["agents"]["enabled"] == false
        && settings["notify"] == json!([])
        && settings["skills"]["include_instructions"] == false
        && !features.is_empty()
        && !features.iter().any(offers_tools)
        && servers.iter().all(|s| is_ours(s) || is_off(s));
    if !is_limited {
        return Err(NOT_LIMITED);
    }
    if !servers.iter().any(|s| is_ours(s) && has_tools(s)) {
        return Err(stopped("Codex could not reach Cartridge's tools."));
    }
    let effort = match options.effort {
        Some(effort) => listed_effort(&mut server, &started["model"], effort).await,
        None => None,
    };
    Ok(Chat {
        server,
        thread,
        effort,
        meter: Meter::default(),
    })
}

/// `None` leaves Codex its own default, as a level the model lacks could fail every message.
async fn listed_effort(server: &mut Server, model: &Value, effort: Effort) -> Option<Effort> {
    let models = server.ask_list("model/list", json!({})).await.ok()?;
    let model = models.iter().find(|listed| listed["id"] == *model)?;
    efforts(model).contains(&effort).then_some(effort)
}

/// Codex ignores some requests to turn a feature off, without saying so.
fn offers_tools(feature: &Value) -> bool {
    let name = feature["name"].as_str().unwrap_or_default();
    let is_off = feature["enabled"] == false || feature["stage"] == "removed";
    !is_off && !name.starts_with(TOOL_LINK) && !ALWAYS_ON.contains(&name)
}

/// Options that turn off everything but the tool link and, if given, Cartridge's own server.
async fn limits(codex: Command<'_>, ours: Option<&str>) -> Result<Vec<String>, AgentError> {
    let read_list = async |args: Vec<String>| {
        let answer = run(codex(args), COMMAND_LIMIT).await;
        let answer = answer.ok().filter(|answer| answer.success);
        answer.map(|answer| answer.text).ok_or(NOT_LIMITED)
    };
    let features = read_list(words("features list")).await?;
    let off = features_off(&features).ok_or(NOT_LIMITED)?;
    let list = [words("mcp list --json"), off.clone()].concat();
    let servers: Vec<Value> = read(&read_list(list).await?).map_err(|_| NOT_LIMITED)?;
    // Codex would add settings of theirs to ours, such as a folder. The check refuses it too.
    if servers.iter().any(|s| s["name"] == SERVER_NAME) {
        let taken = format!("Rename the server {SERVER_NAME} in your Codex settings first.");
        return Err(stopped(&taken));
    }
    // A key with a dot or a quote works only inside a table. JSON text is also TOML text.
    let off_too = |server: &Value| format!("{}={{enabled=false}}", server["name"]);
    let servers = servers.iter().map(off_too);
    let servers: Vec<_> = servers.chain(ours.map(str::to_owned)).collect();
    let settings = [
        format!("mcp_servers={{{}}}", servers.join(",")),
        "web_search=\"disabled\"".into(),
        // Other agents could go on after Stop, and `notify` starts a program of the person's.
        "agents.enabled=false".into(),
        "notify=[]".into(),
        // Hides the person's skills. Listing them instead would start a program of theirs.
        "skills.include_instructions=false".into(),
    ];
    let settings = settings.into_iter().flat_map(|value| ["-c".into(), value]);
    Ok(settings.chain(off).collect())
}

/// Turns off each feature that is on. `None` if any line can't be read.
fn features_off(list: &str) -> Option<Vec<String>> {
    let mut off = Vec::new();
    for line in list.lines() {
        let mut words = line.split_whitespace();
        match (words.next()?, words.last()?) {
            (name, "true") if !name.starts_with(TOOL_LINK) => off.push(format!("--disable={name}")),
            (_, "true" | "false") => {}
            _ => return None,
        }
    }
    (!off.is_empty()).then_some(off)
}

/// A setting for Cartridge's own server. It holds the path of the chat's key, not the key.
fn our_server(options: &StartOptions) -> String {
    let [helper, manifest] =
        [&options.helper, &options.manifest].map(|p| json!(p.to_string_lossy()));
    format!(
        "{SERVER_NAME}={{command={helper},args=[\"--manifest\",{manifest}],enabled=true,\
         default_tools_approval_mode=\"approve\"}}"
    )
}

/// A running `codex app-server`.
struct Server {
    process: Box<AgentProcess>, // Keeps `CliChat` small.
    last_id: u64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Message {
    id: Value,
    method: String,
    params: Value,
    result: Value,
}

impl Server {
    async fn start(codex: Command<'_>, ours: Option<&str>) -> Result<Self, AgentError> {
        let args = [words("app-server"), limits(codex, ours).await?].concat();
        let mut server = Self {
            process: Box::new(AgentProcess::start(codex(args)).await?),
            last_id: 0,
        };
        let client = json!({ "name": "cartridge", "version": env!("CARGO_PKG_VERSION") });
        // `environments` needs this. Codex marks both as experimental.
        let experimental = json!({ "experimentalApi": true });
        let hello = json!({ "clientInfo": client, "capabilities": experimental });
        server.ask("initialize", hello).await?;
        server.process.send(&json!({ "method": "initialized" }))?;
        Ok(server)
    }

    fn send(&mut self, method: &str, params: Value) -> Result<u64, AgentError> {
        self.last_id += 1;
        let request = json!({ "id": self.last_id, "method": method, "params": params });
        self.process.send(&request)?;
        Ok(self.last_id)
    }

    /// The next answer or event. Declines whatever Codex asks for. Safe to drop and call again.
    async fn next(&mut self) -> Result<Message, AgentError> {
        loop {
            let message: Message = read(&self.process.next_line().await?)?;
            if message.id.is_null() || message.method.is_empty() {
                return Ok(message);
            }
            let error = json!({ "code": -32601, "message": "Not allowed in this chat" });
            let id = message.id;
            self.process.send(&json!({ "id": id, "error": error }))?;
        }
    }

    async fn ask(&mut self, method: &str, params: Value) -> Result<Value, AgentError> {
        let id = self.send(method, params)?;
        let answer = async {
            loop {
                let message = self.next().await?;
                if message.id == id {
                    return Ok(message.result);
                }
            }
        };
        let answer = timeout(COMMAND_LIMIT, answer).await;
        let answer = answer.map_err(|_| stopped("Codex took too long to answer."))??;
        (!answer.is_null()).then_some(answer).ok_or_else(unreadable)
    }

    /// Asks for a list, and refuses one that has more pages.
    async fn ask_list(
        &mut self,
        method: &str,
        mut params: Value,
    ) -> Result<Vec<Value>, AgentError> {
        params["limit"] = json!(1000);
        let mut answer = self.ask(method, params).await?;
        match answer["data"].take() {
            Value::Array(list) if answer["nextCursor"].is_null() => Ok(list),
            _ => Err(unreadable()),
        }
    }
}

/// One conversation. Dropping it ends Codex.
pub struct Chat {
    server: Server,
    thread: Value,
    effort: Option<Effort>,
    pub(super) meter: Meter,
}

impl Chat {
    pub async fn send(
        &mut self,
        prompt: &str,
        cancel: &CancellationToken,
        mut on_text: impl FnMut(&str) + Send,
    ) -> Result<String, AgentError> {
        // Codex adds the person's skill file for a `$name`, unless a space nobody sees is in it.
        let prompt = prompt.replace('$', "$\u{200B}");
        let input = json!({ "type": "text", "text": prompt });
        let mut message = json!({ "threadId": self.thread, "input": [input] });
        if let Some(effort) = self.effort {
            message["effort"] = json!(effort);
        }
        let asked = self.server.send("turn/start", message)?;
        let mut reply = Reply::default();
        // `Null` until Codex has named the turn that answers this message.
        let (mut turn, mut stopping) = (Value::Null, false);
        loop {
            let message = tokio::select! {
                () = cancel.cancelled(), if turn.is_string() && !stopping => {
                    stopping = true;
                    let stop = json!({ "threadId": self.thread, "turnId": turn });
                    self.server.send("turn/interrupt", stop)?;
                    continue;
                }
                message = self.server.next() => message?,
            };
            if message.id == asked {
                turn = message.result["turn"]["id"].clone();
                if !turn.is_string() {
                    return Err(stopped("Codex did not take the message."));
                }
                self.meter.begin();
            }
            let params = &message.params;
            let item = &params["item"];
            let in_turn = turn.is_string() && params["turnId"] == turn;
            match message.method.as_str() {
                "item/started" | "item/completed" if !is_allowed(item) => return Err(NOT_LIMITED),
                "item/started" if item["type"] == "mcpToolCall" && !in_turn => {
                    return Err(stopped("Codex went on with an earlier message."));
                }
                // The screen shows this as a step, and keeps the words before it as a message.
                "item/started"
                    if item["server"] == SERVER_NAME && item["tool"] != "read_mcp_resource" =>
                {
                    reply = Reply::default();
                }
                "item/agentMessage/delta" if in_turn => {
                    reply.show(&params["itemId"], &params["delta"], &mut on_text);
                }
                "item/completed" if in_turn && item["type"] == "agentMessage" => {
                    reply.finish(&item["id"], &item["text"], &mut on_text);
                }
                "account/rateLimits/updated" => {
                    let bucket = &params["rateLimits"];
                    let id = bucket_id(bucket);
                    for (name, limit) in limits_in(id, bucket) {
                        // Without its model, it would read as the whole plan's.
                        let is_clear = id == WHOLE_PLAN || limit.model.is_some();
                        if is_clear || self.meter.knows(&name) {
                            self.meter.note(&name, limit);
                        }
                    }
                }
                "thread/tokenUsage/updated" if params["threadId"] == self.thread => {
                    let usage = &params["tokenUsage"];
                    // `total` adds up every request, so only the last one says how full it is.
                    if let Some(used) = usage["last"]["totalTokens"].as_u64() {
                        let window = usage["modelContextWindow"].as_u64();
                        self.meter.fill(used, window);
                    }
                }
                "turn/completed" if turn.is_string() && params["turn"]["id"] == turn => {
                    return match (params["turn"]["status"].as_str(), stopping) {
                        (Some("interrupted"), true) => Err(AgentError::Cancelled),
                        (Some("completed"), false) => Ok(reply.text()),
                        // Only an interrupted turn also ends the scripts it started.
                        (_, true) => Err(stopped("Codex finished before it could be stopped.")),
                        _ => Err(failure(&params["turn"]["error"])),
                    };
                }
                _ => {}
            }
        }
    }
}

/// Whether a chat may do this. Anything new in Codex counts as a tool that isn't ours.
fn is_allowed(item: &Value) -> bool {
    let kind = item["type"].as_str().unwrap_or_default();
    match (kind, item["server"].as_str(), item["tool"].as_str()) {
        ("userMessage" | "agentMessage" | "reasoning" | "plan" | "contextCompaction", ..) => true,
        ("mcpToolCall", Some(SERVER_NAME), _) => true,
        // Codex's own. They ask every server that is on, and only ours is.
        ("mcpToolCall", Some("codex"), Some(tool)) => tool.starts_with("list_mcp_resource"),
        _ => false,
    }
}

/// The messages since the last tool call. Codex may send one again, so only finished ones count.
#[derive(Default)]
struct Reply {
    finished: Vec<(Value, String)>,
    /// Messages already on screen, the latest last.
    shown: Vec<Value>,
}

impl Reply {
    fn show(&mut self, id: &Value, text: &Value, on_text: &mut impl FnMut(&str)) {
        let text = text.as_str().unwrap_or_default();
        if text.is_empty() {
            return;
        }
        if self.shown.last() == Some(id) {
            return on_text(text);
        }
        let gap = if self.shown.is_empty() { "" } else { "\n\n" };
        on_text(&format!("{gap}{text}"));
        self.shown.push(id.clone());
    }

    fn finish(&mut self, id: &Value, text: &Value, on_text: &mut impl FnMut(&str)) {
        // Some models send a message only once it is whole.
        if !self.shown.contains(id) {
            self.show(id, text, on_text);
        }
        let text = text.as_str().unwrap_or_default().to_owned();
        self.finished.retain(|(finished, _)| finished != id);
        self.finished.push((id.clone(), text));
    }

    fn text(self) -> String {
        let texts = self.finished.into_iter().map(|(_, text)| text);
        let texts: Vec<_> = texts.filter(|text| !text.is_empty()).collect();
        texts.join("\n\n")
    }
}

/// Never passes on Codex's own words, which can name an account or an address.
fn failure(error: &Value) -> AgentError {
    let info = &error["codexErrorInfo"];
    let http = info.as_object().and_then(|kind| kind.values().next());
    if info == "unauthorized" || http.is_some_and(|http| http["httpStatusCode"] == 401) {
        return AgentError::SignedOut;
    }
    // Codex has a name for this error, but not when the service refuses the model.
    let message = error["message"].as_str().unwrap_or_default();
    let is_model = info == "modelNotFound" || message.contains("model is not supported");
    stopped(match info.as_str() {
        _ if is_model => "Codex can't use this model with your sign-in. Choose another one.",
        Some("usageLimitExceeded") => "You have reached your Codex usage limit.",
        Some("contextWindowExceeded") => "This chat is too long for the model. Start a new chat.",
        _ => "Codex could not answer.",
    })
}

fn read<T: DeserializeOwned>(text: &str) -> Result<T, AgentError> {
    serde_json::from_str(text).map_err(|_| unreadable())
}

fn words(command: &str) -> Vec<String> {
    command.split(' ').map(str::to_owned).collect()
}

fn unreadable() -> AgentError {
    stopped("Codex gave an answer that Cartridge can't read.")
}

fn stopped(why: &str) -> AgentError {
    AgentError::Stopped(why.into())
}
