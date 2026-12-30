use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use crate::agent::cli::chat::{ProgramChat, Question, Running};
use crate::agent::cli::{self, CliAgent, CliKind, Effort, StartOptions};
use crate::agent::config::{
    AgentConfig, AgentConfigStore, AgentConfigureInput, AgentError, AgentStatus, SavedAgent,
    SecretString,
};
use crate::agent::conversation::{ActiveTurn, Conversation};
use crate::agent::providers::{self, ChatMessage, ModelList};
use crate::agent::usage::{ChatTokens, ChatUsage, PlanUsage};
use crate::mcp::chat_key::ChatKey;
use crate::mcp::outside_agents::AgentPlaces;
use crate::mcp::McpError;
use crate::runtime::events::{EventBus, StudioEventKind};
use crate::runtime::registry::{
    CallerKind, CommandContext, CommandMeta, CommandRegistry, ErrorPayload, RiskLevel, RuntimeError,
};
use crate::runtime::writer::ProjectWriter;

/// Leaves room above the 19 tool calls that Claude Code and Codex needed at most on a test task.
pub(crate) const MAX_TOOL_ROUNDS: usize = 24;
pub const TOO_MANY_ROUNDS: &str = "exceeded maximum tool call rounds";
pub(crate) const OUT_OF_ROUNDS: &str = "You have no tool calls left for this request. Tell the person what you did, whether a change waits for their approval, and what is left to do. Don't say anything was done if a tool didn't confirm it.";
/// Quitting must not hang on a program that can't be ended.
const QUIT_LIMIT: Duration = Duration::from_secs(8);
/// How long one agent may take to say whether it is ready, or to list its models.
const LOOK_LIMIT: Duration = Duration::from_secs(45);
static TURN_SEQ: AtomicU64 = AtomicU64::new(1);

/// A chat in the app may only read or suggest.
pub(crate) fn open_to_chat(tool: &CommandMeta) -> bool {
    matches!(tool.risk, RiskLevel::ReadOnly | RiskLevel::StageProposal)
}

/// The tool a chat asked for, or why it can't have it.
pub(crate) fn chat_tool<'a>(
    tools: &'a [CommandMeta],
    name: &str,
) -> Result<&'a CommandMeta, RuntimeError> {
    match tools.iter().find(|m| m.name == name) {
        Some(tool) if open_to_chat(tool) => Ok(tool),
        Some(tool) if tool.risk == RiskLevel::CommitMutation => {
            Err(RuntimeError::LocalApprovalRequired {
                command: name.into(),
            })
        }
        _ => Err(RuntimeError::CapabilityDenied {
            command: name.into(),
            missing: "embedded_agent_allowlist".into(),
        }),
    }
}

/// What the chat pane reads from `agent.tool_call` when a call begins.
pub(crate) fn tool_started(turn_id: &str, call_id: &str, tool: &str) -> Value {
    json!({ "turn_id": turn_id, "call_id": call_id, "tool": tool, "status": "started" })
}

/// What the chat pane reads from `agent.tool_call` when a call ends.
pub(crate) fn tool_ended(
    turn_id: &str,
    call_id: &str,
    tool: &str,
    result: Result<&Value, ErrorPayload>,
) -> Value {
    match result {
        Ok(v) => {
            json!({ "turn_id": turn_id, "call_id": call_id, "tool": tool, "status": "completed", "result": v })
        }
        Err(p) => {
            json!({ "turn_id": turn_id, "call_id": call_id, "tool": tool, "status": "error", "code": p.code, "message": p.message })
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentSendInput {
    pub project_id: String,
    pub prompt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTurnReply {
    pub turn_id: String,
    pub content: String,
    pub tool_calls: usize,
    /// Goes back to the window only, never into an event.
    pub usage: ChatUsage,
}

/// Opens a key for a chat in this project with this agent, and gives the path of
/// `mcp-stdio-shim`.
type OpenKey = dyn Fn(&str, &str) -> Result<(ChatKey, PathBuf), McpError> + Send + Sync;

/// The newest look at one agent, and the turn to run it.
#[derive(Default)]
struct Look {
    stop: CancellationToken,
    turn: Arc<tokio::sync::Mutex<()>>,
}

pub struct AgentHost {
    config: AgentConfigStore,
    registry: Arc<CommandRegistry>,
    writer: ProjectWriter,
    events: EventBus,
    capabilities: Arc<RwLock<BTreeSet<String>>>,
    client: Client,
    conversation: Conversation,
    open_key: Option<Box<OpenKey>>,
    /// Where to search for agent programs, if not on this computer.
    places: Option<AgentPlaces>,
    /// Each running program holds this open until it has ended.
    programs: Arc<tokio::sync::RwLock<()>>,
    looks: Mutex<BTreeMap<CliKind, Look>>,
    /// Apart from `looks`, so that reading a plan never ends a check.
    plan_reads: Mutex<BTreeMap<CliKind, Look>>,
    /// Held while a choice is saved, so first use can't overwrite one made meanwhile.
    saving: Mutex<()>,
    quitting: CancellationToken,
}

impl AgentHost {
    pub fn new(
        config: AgentConfigStore,
        registry: Arc<CommandRegistry>,
        writer: ProjectWriter,
        events: EventBus,
        capabilities: Arc<RwLock<BTreeSet<String>>>,
    ) -> Result<Self, AgentError> {
        let client = providers::http_client()?;
        Ok(Self {
            config,
            registry,
            writer,
            events,
            capabilities,
            client,
            conversation: Conversation::default(),
            open_key: None,
            places: None,
            programs: Arc::default(),
            looks: Mutex::default(),
            plan_reads: Mutex::default(),
            saving: Mutex::default(),
            quitting: CancellationToken::new(),
        })
    }

    /// Without this, no agent program can be limited to Cartridge's tools, so none starts.
    pub fn with_programs(
        mut self,
        open_key: impl Fn(&str, &str) -> Result<(ChatKey, PathBuf), McpError> + Send + Sync + 'static,
    ) -> Self {
        self.open_key = Some(Box::new(open_key));
        self
    }

    /// Tests give their own places, so that none starts a real agent.
    #[cfg(test)]
    pub(super) fn searching(mut self, places: AgentPlaces) -> Self {
        self.places = Some(places);
        self
    }

    fn places(&self) -> AgentPlaces {
        let here = || AgentPlaces::on_this_computer().ok();
        let places = self.places.clone().or_else(here);
        // Without a home folder there is nowhere to search.
        places.unwrap_or_else(|| AgentPlaces {
            bin_dirs: Vec::new(),
            claude_config: PathBuf::new(),
            codex_config: PathBuf::new(),
            agy_config: PathBuf::new(),
        })
    }

    fn saving(&self) -> MutexGuard<'_, ()> {
        self.saving.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn configure(&self, input: AgentConfigureInput) -> Result<AgentStatus, AgentError> {
        let _saving = self.saving();
        let status = self.config.configure(input)?;
        self.drop_other_chat()?;
        Ok(status)
    }

    /// Saves an agent program as the chat's agent. `None` keeps the program's own default.
    pub fn choose_cli(
        &self,
        cli: CliKind,
        model: Option<String>,
        effort: Option<Effort>,
    ) -> Result<AgentStatus, AgentError> {
        let cli = cli::choosable(cli)?;
        let _saving = self.saving();
        self.config.save(&SavedAgent::Cli { cli, model, effort })?;
        self.drop_other_chat()?;
        self.status()
    }

    /// First use's pick, saved only if nothing is. Gives what is saved either way.
    pub fn choose_first_cli(&self, cli: CliKind) -> Result<AgentStatus, AgentError> {
        let cli = cli::choosable(cli)?;
        let _saving = self.saving();
        if self.config.saved()?.is_none() {
            self.config.save(&SavedAgent::Cli {
                cli,
                model: None,
                effort: None,
            })?;
        }
        self.status()
    }

    /// What one agent a chat may use would show. Sends nothing to a model.
    /// One look at an agent runs at a time. A newer one ends the older, and so does quitting.
    pub async fn check_cli(&self, kind: CliKind, helper: &Path) -> Result<CliAgent, AgentError> {
        let kind = cli::choosable(kind)?;
        let (stop, turn) = self.newest_look(&self.looks, kind)?;
        let looked = async {
            let _turn = turn.lock().await;
            let places = &self.places();
            let chosen = &self.config.program(kind);
            let state = cli::check(places, kind, helper, chosen.as_deref());
            let models = async {
                let program = cli::program(places, kind, helper, chosen.as_deref())?;
                cli::models(kind, &program).await
            };
            cli::look(kind, LOOK_LIMIT, state, models).await
        };
        self.running(&stop, looked).await
    }

    /// How much of this agent's plan is used. Whatever goes wrong only means it isn't available.
    pub async fn plan_usage(&self, kind: CliKind, helper: &Path) -> PlanUsage {
        let Ok((stop, turn)) = self.newest_look(&self.plan_reads, kind) else {
            return PlanUsage::NotAvailable;
        };
        let read = async {
            let _turn = turn.lock().await;
            let program = async {
                let kind = cli::choosable(kind)?;
                let chosen = self.config.program(kind);
                let program = cli::program(&self.places(), kind, helper, chosen.as_deref())?;
                cli::plan_usage(kind, &program).await
            };
            cli::read_plan(LOOK_LIMIT, program).await
        };
        let read = self.running(&stop, read).await;
        read.unwrap_or(PlanUsage::NotAvailable)
    }

    fn newest_look(
        &self,
        looks: &Mutex<BTreeMap<CliKind, Look>>,
        kind: CliKind,
    ) -> Result<(CancellationToken, Arc<tokio::sync::Mutex<()>>), AgentError> {
        let lock = looks.lock();
        let mut looks = lock.map_err(|_| AgentError::Internal("looks lock poisoned".into()))?;
        let look = looks.entry(kind).or_default();
        look.stop.cancel();
        look.stop = self.quitting.child_token();
        Ok((look.stop.clone(), Arc::clone(&look.turn)))
    }

    /// Runs work that starts programs. `stop` ends it, and quitting waits until it has.
    async fn running<T>(
        &self,
        stop: &CancellationToken,
        work: impl Future<Output = T>,
    ) -> Result<T, AgentError> {
        let hold = Arc::clone(&self.programs).try_read_owned();
        let _hold = hold.map_err(|_| AgentError::Cancelled)?;
        tokio::select! {
            biased;
            () = stop.cancelled() => Err(AgentError::Cancelled),
            done = work => Ok(done),
        }
    }

    /// What the desktop's file picker gave, and that agent looked at again. `None` if cancelled.
    pub async fn program_picked(
        &self,
        cli: CliKind,
        picked: Option<&Path>,
        helper: &Path,
    ) -> Result<Option<CliAgent>, AgentError> {
        let Some(picked) = picked else {
            return Ok(None);
        };
        let cli = cli::choosable(cli)?;
        let picked = cli::as_linked(cli, picked);
        // Asked first, so a wrong pick never replaces a good one.
        if cli::startable(&picked) {
            let asked = cli::answers_as(cli, &picked);
            if !self.running(&self.quitting, asked).await? {
                let why = format!("That isn't {}.", cli.name());
                return Err(AgentError::InvalidParams(why));
            }
        }
        self.set_program(cli, &picked)?;
        self.check_cli(cli, helper).await.map(Some)
    }

    /// Not for the window to call: what is kept here gets run.
    pub(super) fn set_program(&self, cli: CliKind, path: &Path) -> Result<(), AgentError> {
        let cli = cli::choosable(cli)?;
        if !cli::startable(path) {
            let why = "Choose the agent's program file.";
            return Err(AgentError::InvalidParams(why.into()));
        }
        self.config.save_program(cli, path)?;
        // A running chat would keep talking to the program it started.
        if let Some(project_id) = self.conversation.clear_program(cli, path) {
            self.emit(&project_id, StudioEventKind::AgentChatCleared, json!({}));
        }
        Ok(())
    }

    fn drop_other_chat(&self) -> Result<(), AgentError> {
        let saved = self.config.saved()?.ok_or(AgentError::NotConfigured)?;
        if let Some(project_id) = self.conversation.clear_unless_using(&saved) {
            self.emit(&project_id, StudioEventKind::AgentChatCleared, json!({}));
        }
        Ok(())
    }

    pub fn status(&self) -> Result<AgentStatus, AgentError> {
        self.config.status()
    }

    /// Checks the given settings without saving them.
    pub async fn test_connection(&self, input: AgentConfigureInput) -> Result<Value, AgentError> {
        let (cfg, secret) = self.config.load_draft(&input)?;
        providers::test_connection(&self.client, &cfg, secret.as_ref()).await?;
        Ok(json!({ "ok": true, "provider": cfg.provider, "model": cfg.model }))
    }

    /// The models at these settings' address. Saves nothing and tells nobody.
    pub async fn list_models(&self, input: AgentConfigureInput) -> Result<ModelList, AgentError> {
        let (cfg, secret) = self.config.load_endpoint(&input).map_err(|e| match e {
            AgentError::Keychain(_) => AgentError::NoModelList(
                "Couldn't read the saved key from the keychain. Unlock it, or type the key again."
                    .into(),
            ),
            other => other,
        })?;
        let limit = providers::LIST_TIMEOUT;
        providers::list_models(limit, &self.client, &cfg, secret.as_ref()).await
    }

    pub fn cancel_turn(&self) -> bool {
        self.conversation.cancel()
    }

    /// Forgets the project's chat and stops its turn. Proposals it staged stay for review.
    pub fn new_chat(&self, project_id: &str) {
        if self.conversation.clear(project_id) {
            self.emit(project_id, StudioEventKind::AgentChatCleared, json!({}));
        }
    }

    /// For quitting. Ends the chat's program and waits until every program has ended.
    pub async fn shut_down(&self) {
        self.conversation.close();
        self.quitting.cancel();
        let _ = timeout(QUIT_LIMIT, self.programs.write()).await;
    }

    pub async fn send_message(&self, input: AgentSendInput) -> Result<AgentTurnReply, AgentError> {
        let (project_id, prompt) = (
            input.project_id.trim().to_owned(),
            input.prompt.trim().to_owned(),
        );
        if project_id.is_empty() || prompt.is_empty() {
            return Err(AgentError::InvalidParams(
                "project_id and prompt can't be empty".into(),
            ));
        }
        let ticket = self.conversation.ticket();
        let (agent, secret) = self.config.load_active()?;
        let turn_num = TURN_SEQ.fetch_add(1, Ordering::Relaxed);
        let turn_id = format!("turn-{turn_num}");
        let (mut turn, mut messages) =
            self.conversation
                .begin(ticket, turn_num, &project_id, &agent)?;
        self.emit(
            &project_id,
            StudioEventKind::AgentPrompt,
            json!({ "turn_id": turn_id, "text": prompt }),
        );
        let prompt = format!("Active Cartridge project_id: {project_id}\n\n{prompt}");
        messages.push(ChatMessage::User(prompt.clone()));
        let mut chat_ended = false;
        let res = match &agent {
            SavedAgent::Api(cfg) => {
                self.run_loop(
                    &project_id,
                    &turn_id,
                    &mut messages,
                    cfg,
                    secret.as_ref(),
                    &mut turn,
                )
                .await
            }
            SavedAgent::Cli { cli, model, effort } => {
                let question = Question {
                    turn_id: &turn_id,
                    prompt: &prompt,
                    cancel: &turn.cancel,
                };
                let start =
                    self.start_program(*cli, model.clone(), *effort, &project_id, &turn.program);
                let on_text = |text: &str| self.emit_text(&project_id, &turn_id, text);
                let (answer, ended) = turn.program.ask(start, question, on_text).await;
                chat_ended = ended;
                answer.map(|(content, tool_calls, usage)| AgentTurnReply {
                    turn_id: turn_id.clone(),
                    content,
                    tool_calls,
                    usage,
                })
            }
        };
        let res = res.and_then(|reply| {
            let new = messages.split_off(turn.replayed_len());
            turn.finish(new).map(|()| reply)
        });
        match &res {
            Ok(reply) => self.emit(
                &project_id,
                StudioEventKind::AgentMessage,
                json!({ "turn_id": turn_id, "content": reply.content, "done": true }),
            ),
            Err(e) => self.emit(
                &project_id,
                StudioEventKind::AgentError,
                json!({
                    "turn_id": turn_id,
                    "code": e.code(),
                    "message": e.to_string(),
                    "chat_ended": chat_ended,
                }),
            ),
        }
        res
    }

    fn emit(&self, project_id: &str, kind: StudioEventKind, payload: Value) {
        self.events.publish(project_id, kind, payload);
    }

    fn emit_text(&self, project_id: &str, turn_id: &str, text: &str) {
        self.emit(
            project_id,
            StudioEventKind::AgentMessage,
            json!({ "turn_id": turn_id, "delta": text, "done": false }),
        );
    }

    pub(super) async fn start_program(
        &self,
        cli: CliKind,
        model: Option<String>,
        effort: Option<Effort>,
        project_id: &str,
        chat: &ProgramChat,
    ) -> Result<Running, AgentError> {
        let open_key = self.open_key.as_ref().ok_or(AgentError::NotLimited(cli))?;
        let hold = Arc::clone(&self.programs).try_read_owned();
        let hold = hold.map_err(|_| AgentError::Cancelled)?;
        // Checked after taking the hold: quitting closes the chat before it waits for holds.
        if self.conversation.is_closed() {
            return Err(AgentError::Cancelled);
        }
        let (key, helper) =
            open_key(project_id, cli.program()).map_err(|e| AgentError::Internal(e.to_string()))?;
        let chosen = self.config.program(cli);
        let program = cli::program(&self.places(), cli, &helper, chosen.as_deref())?;
        chat.starting(&program);
        let options = StartOptions {
            program,
            helper,
            manifest: key.manifest_path().to_owned(),
            model,
            effort,
        };
        let chat = cli::start(cli, options).await?;
        Ok(Running { chat, key, hold })
    }

    async fn run_loop(
        &self,
        project_id: &str,
        turn_id: &str,
        messages: &mut Vec<ChatMessage>,
        cfg: &AgentConfig,
        secret: Option<&SecretString>,
        turn: &mut ActiveTurn<'_>,
    ) -> Result<AgentTurnReply, AgentError> {
        let caps = self
            .capabilities
            .read()
            .map(|g| g.clone())
            .map_err(|_| AgentError::Internal("capabilities lock poisoned".into()))?;
        let all_cmds = self.registry.list_commands(&caps);
        let tools: Vec<_> = all_cmds
            .iter()
            .filter(|m| open_to_chat(m))
            .cloned()
            .collect();
        let ctx = CommandContext {
            caller: CallerKind::EmbeddedAgent {
                provider: cfg.provider.as_str().into(),
            },
            active_capabilities: caps,
            writer: self.writer.clone(),
            events: self.events.clone(),
        };
        let cancel = turn.cancel.clone();
        let mut tool_calls = 0usize;

        for round in 0..=MAX_TOOL_ROUNDS {
            let words_only = round == MAX_TOOL_ROUNDS;
            if words_only {
                messages.push(ChatMessage::User(OUT_OF_ROUNDS.into()));
            }
            let (text, calls, tokens) = loop {
                let on_delta = |text: &str| self.emit_text(project_id, turn_id, text);
                let (client, tools) = (&self.client, &tools);
                let res = if words_only {
                    providers::stream_words_only(
                        client, cfg, secret, messages, tools, &cancel, on_delta,
                    )
                    .await
                } else {
                    providers::stream_turn(client, cfg, secret, messages, tools, &cancel, on_delta)
                        .await
                };
                // Retry without the oldest history: a long chat can outgrow the context window.
                match res {
                    Err(AgentError::Rejected(_)) if turn.drop_oldest_history(messages) => {}
                    res => break res?,
                }
            };

            if words_only {
                // Later requests may use tools again, so the history must not say otherwise.
                messages.pop();
                if text.trim().is_empty() {
                    break;
                }
            }
            if calls.is_empty() || words_only {
                // Anthropic rejects a replayed assistant message that has no text.
                if !text.trim().is_empty() {
                    messages.push(ChatMessage::Assistant {
                        text: text.clone(),
                        tool_calls: vec![],
                    });
                }
                return Ok(AgentTurnReply {
                    turn_id: turn_id.into(),
                    content: text,
                    tool_calls,
                    usage: ChatUsage {
                        limits: Vec::new(),
                        tokens: tokens.map(|used| ChatTokens { used, window: None }),
                    },
                });
            }

            messages.push(ChatMessage::Assistant {
                text,
                tool_calls: calls.clone(),
            });
            for call in calls {
                if cancel.is_cancelled() {
                    return Err(AgentError::Cancelled);
                }
                tool_calls += 1;
                self.emit(
                    project_id,
                    StudioEventKind::AgentToolCall,
                    tool_started(turn_id, &call.id, &call.name),
                );
                let res = match chat_tool(&all_cmds, &call.name) {
                    Err(refused) => Err(refused),
                    Ok(_) => tokio::select! {
                        _ = cancel.cancelled() => return Err(AgentError::Cancelled),
                        r = self.registry.dispatch(&call.name, call.arguments, &ctx) => r,
                    },
                };
                let ended = res.as_ref().map_err(RuntimeError::to_payload);
                let ev = tool_ended(turn_id, &call.id, &call.name, ended);
                let is_error = res.is_err();
                let content = match res {
                    Ok(v) => v.to_string(),
                    Err(e) => json!({ "error": e.to_agent_payload() }).to_string(),
                };
                self.emit(project_id, StudioEventKind::AgentToolCall, ev);
                messages.push(ChatMessage::ToolResult {
                    call_id: call.id,
                    name: call.name,
                    content,
                    is_error,
                });
            }
        }
        Err(AgentError::Provider(TOO_MANY_ROUNDS.into()))
    }
}
