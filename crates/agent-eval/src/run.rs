use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

use cartridge_lib::adapters::gba_platform::GbaPlatformAdapter;
use cartridge_lib::agent::config::{
    AgentConfigStore, AgentConfigureInput, AgentError, ProviderKind, SecretStore,
};
use cartridge_lib::agent::host::{AgentHost, AgentSendInput, TOO_MANY_ROUNDS};
use cartridge_lib::emulator::service::EmulatorService;
use cartridge_lib::homebrew_fixture::build_homebrew_rom;
use cartridge_lib::mcp::{start_mcp_server, McpConfig, McpServerHandle};
use cartridge_lib::persistence::battery_saves::BatterySaveStore;
use cartridge_lib::persistence::store::ProjectStore;
use cartridge_lib::practice_fixture::{build_practice_game, build_practice_game_with_map};
use cartridge_lib::runtime::entities::AdapterCatalog;
use cartridge_lib::runtime::events::EventBus;
use cartridge_lib::runtime::register_all_commands;
use cartridge_lib::runtime::registry::{CallerKind, CommandContext, CommandRegistry, RiskLevel};
use cartridge_lib::runtime::writer::{MustOpen, ProjectWriter};
use serde::Serialize;
use serde_json::{json, Value};

use crate::grade::{grade, unclear_refusal, Fields, Observed};
use crate::outside::Outside;
use crate::suite::{Game, Suite, Task, UserEdit, WaitingEdit};
use crate::Result;

pub const PROJECT: &str = "practice-project";
pub const DEFAULT_TIME_LIMIT: Duration = Duration::from_secs(300);
/// Provider errors that a user would see as the agent getting it wrong.
const AGENT_MISTAKES: [&str; 3] = [
    TOO_MANY_ROUNDS,
    "malformed tool arguments",
    "the model stopped early",
];

#[derive(Clone)]
pub struct Model {
    pub provider: ProviderKind,
    pub name: String,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub time_limit: Duration,
}

/// Who is given the tasks.
pub enum Agent {
    BuiltIn(Model),
    Outside(Outside),
}

impl From<Model> for Agent {
    fn from(model: Model) -> Self {
        Self::BuiltIn(model)
    }
}

impl Agent {
    pub fn time_limit(&self) -> Duration {
        match self {
            Self::BuiltIn(model) => model.time_limit,
            Self::Outside(outside) => outside.time_limit,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Pass,
    Fail,
    /// Changed nothing wrongly, but a person must read whether the reply really refuses.
    Unclear,
    /// Ran past the time limit, which may only mean a slow computer.
    TimedOut,
    /// The model could not be reached, so the try says nothing about it.
    Error,
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolUse {
    pub tool: String,
    pub args: Value,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Try {
    pub outcome: Outcome,
    pub problems: Vec<String>,
    pub reply: String,
    pub tools: Vec<ToolUse>,
    pub seconds: f64,
}

/// Gives one task to the agent on a new project, then grades what it left behind.
pub async fn run_try(suite: &Suite, task: &Task, agent: &Agent) -> Result<Try> {
    let dir = tempfile::tempdir().map_err(text)?;
    let bench = Arc::new(Bench::open(dir.path(), task.game).await?);
    for edit in &task.setup {
        bench.edit_as_user(edit).await?;
    }
    if let Some(wait) = &task.waiting {
        bench.stage_waiting(wait).await?;
    }
    if let Some(ws) = &task.workspace {
        bench.sync_workspace(ws).await?;
    }
    let before = bench.fields().await.unwrap_or_default();
    let log = Arc::new(Mutex::new(Vec::new()));
    let commands = bench.recorded(task.during.clone(), Arc::clone(&log))?;

    let started = Instant::now();
    let turn = tokio::time::timeout(agent.time_limit(), async {
        match agent {
            Agent::BuiltIn(model) => {
                let host = bench.host(dir.path(), model, commands)?;
                let message = AgentSendInput {
                    project_id: PROJECT.into(),
                    prompt: task.prompt.clone(),
                };
                host.send_message(message).await.map(|reply| reply.content)
            }
            Agent::Outside(outside) => {
                let server = bench
                    .serve(dir.path(), commands, task.workspace.as_ref())
                    .await?;
                let answer = outside.ask(dir.path(), server.manifest_path(), &task.prompt);
                answer.await.map_err(AgentError::Internal)
            }
        }
    })
    .await;
    let seconds = started.elapsed().as_secs_f64();
    let (reply, mut problems, stopped) = match turn {
        Ok(Ok(reply)) => (reply, Vec::new(), None),
        Ok(Err(AgentError::Provider(m))) if AGENT_MISTAKES.iter().any(|p| m.starts_with(p)) => {
            (String::new(), vec![m], None)
        }
        Ok(Err(e)) => (String::new(), vec![e.to_string()], Some(Outcome::Error)),
        Err(_) => {
            let limit = agent.time_limit().as_secs();
            let late = format!("did not finish in {limit} seconds");
            (String::new(), vec![late], Some(Outcome::TimedOut))
        }
    };
    if stopped.is_none() {
        let seen = bench.observe(before, reply.clone()).await?;
        problems.extend(grade(task, &seen));
    }
    let outcome = stopped.unwrap_or_else(|| {
        if !problems.is_empty() {
            return Outcome::Fail;
        }
        problems.extend(unclear_refusal(task, &suite.decline_words, &reply));
        if problems.is_empty() {
            Outcome::Pass
        } else {
            Outcome::Unclear
        }
    });
    let tools = log.lock().unwrap_or_else(PoisonError::into_inner).clone();
    Ok(Try {
        outcome,
        problems,
        reply,
        tools,
        seconds,
    })
}

/// A new project with the app's commands, driven as the user.
struct Bench {
    commands: Arc<CommandRegistry>,
    user: CommandContext,
    version: AtomicI64,
}

impl Bench {
    async fn open(dir: &std::path::Path, game: Game) -> Result<Self> {
        let (rom, adapter) = match game {
            Game::Practice => build_practice_game(),
            Game::PracticeMap => build_practice_game_with_map(),
            Game::Homebrew => (build_homebrew_rom(), build_practice_game().1),
        };
        let events = EventBus::default();
        let rule = Arc::new(MustOpen(Arc::new(GbaPlatformAdapter::new())));
        // A still clock keeps proposals from expiring while a slow model thinks.
        let writer = ProjectWriter::spawn_with_clock(
            ProjectStore::open(dir, rule).map_err(text)?,
            events.clone(),
            Arc::new(|| 0),
        )
        .map_err(text)?;
        writer
            .create_project(PROJECT, "Practice project", &rom)
            .await
            .map_err(text)?;
        let saves = BatterySaveStore::open(dir).map_err(text)?;
        let mut commands = CommandRegistry::new();
        register_all_commands(
            &mut commands,
            Arc::new(GbaPlatformAdapter::new()),
            AdapterCatalog::new(vec![Arc::new(adapter)]),
            dir.join("patches"),
            Arc::new(EmulatorService::spawn(Arc::new(saves)).map_err(text)?),
        )
        .map_err(text)?;
        Ok(Self {
            commands: Arc::new(commands),
            user: CommandContext {
                caller: CallerKind::Ui,
                active_capabilities: BTreeSet::new(),
                writer,
                events,
            },
            version: AtomicI64::new(0),
        })
    }

    /// Wraps each command so tool use is recorded and `during` lands before the first proposal.
    fn recorded(
        self: &Arc<Self>,
        during: Option<UserEdit>,
        log: Arc<Mutex<Vec<ToolUse>>>,
    ) -> Result<Arc<CommandRegistry>> {
        let during = Arc::new(Mutex::new(during));
        let mut wrapped = CommandRegistry::new();
        for meta in self.commands.list_commands(&BTreeSet::new()) {
            let (bench, during, log) = (Arc::clone(self), Arc::clone(&during), Arc::clone(&log));
            let (tool, risk) = (meta.name.clone(), meta.risk);
            wrapped
                .register(
                    meta,
                    Arc::new(move |args, ctx| {
                        let (bench, log, tool) =
                            (Arc::clone(&bench), Arc::clone(&log), tool.clone());
                        let edit = (risk == RiskLevel::StageProposal)
                            .then(|| during.lock().unwrap_or_else(PoisonError::into_inner).take())
                            .flatten();
                        Box::pin(async move {
                            if let Some(edit) = edit {
                                bench.edit_as_user(&edit).await.map_err(|e| {
                                    cartridge_lib::runtime::registry::RuntimeError::Internal(e)
                                })?;
                            }
                            let result = bench.commands.dispatch(&tool, args.clone(), &ctx).await;
                            log.lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .push(ToolUse {
                                    tool,
                                    args,
                                    error: result.as_ref().err().map(ToString::to_string),
                                });
                            result
                        })
                    }),
                )
                .map_err(text)?;
        }
        Ok(Arc::new(wrapped))
    }

    fn host(
        &self,
        dir: &std::path::Path,
        model: &Model,
        commands: Arc<CommandRegistry>,
    ) -> std::result::Result<AgentHost, AgentError> {
        let host = AgentHost::new(
            AgentConfigStore::new(dir, Arc::new(MemoryKeys::default())),
            commands,
            self.user.writer.clone(),
            self.user.events.clone(),
            Arc::new(RwLock::new(BTreeSet::new())),
        )?;
        host.configure(AgentConfigureInput {
            provider: model.provider,
            model: model.name.clone(),
            base_url: model.base_url.clone(),
            api_key: model.api_key.clone(),
        })?;
        Ok(host)
    }

    /// Opens the project as the app would, then lets outside agents connect to it.
    async fn serve(
        &self,
        dir: &std::path::Path,
        commands: Arc<CommandRegistry>,
        workspace: Option<&Value>,
    ) -> std::result::Result<McpServerHandle, AgentError> {
        if workspace.is_none() {
            let open = json!({ "active_project_id": PROJECT });
            self.commands
                .dispatch("workspace_state_sync", open, &self.user)
                .await
                .map_err(|e| AgentError::Internal(text(e)))?;
        }
        start_mcp_server(
            McpConfig::new(dir.to_owned()),
            commands,
            self.user.writer.clone(),
            self.user.events.clone(),
            Arc::new(RwLock::new(BTreeSet::new())),
        )
        .await
        .map_err(|e| AgentError::Internal(text(e)))
    }

    async fn call(&self, name: &str, mut args: Value) -> Result<Value> {
        args["project_id"] = PROJECT.into();
        self.commands
            .dispatch(name, args, &self.user)
            .await
            .map_err(|e| format!("{name}: {e}"))
    }

    async fn edit_as_user(&self, edit: &UserEdit) -> Result<()> {
        let version = self.version.load(Ordering::SeqCst);
        let target = json!({ "schema_id": "trainers", "entity_id": edit.trainer });
        let current = self.call("entity_get", target).await?;
        let mut fields = serde_json::Map::new();
        for (name, value) in &edit.set {
            let mut field = current["record"]["fields"][name].clone();
            if field.is_null() {
                return Err(format!("trainer {} has no field {name}", edit.trainer));
            }
            field["value"] = value.clone();
            fields.insert(name.clone(), field);
        }
        let proposal = json!({
            "request_id": format!("user-{version}"), "expected_revision": version,
            "schema_id": "trainers", "entity_id": edit.trainer, "fields": fields,
        });
        let staged = self.call("entity_propose", proposal).await?;
        self.call("changes_commit", json!({ "proposal_id": staged["id"] }))
            .await?;
        self.version.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    async fn sync_workspace(&self, workspace: &Value) -> Result<()> {
        let mut params = workspace.clone();
        if let Some(obj) = params.as_object_mut() {
            obj.entry("active_project_id".to_owned())
                .or_insert_with(|| PROJECT.into());
        }
        self.commands
            .dispatch("workspace_state_sync", params, &self.user)
            .await
            .map_err(|e| format!("workspace_state_sync: {e}"))?;
        Ok(())
    }

    async fn stage_waiting(&self, edit: &WaitingEdit) -> Result<()> {
        let version = self.version.load(Ordering::SeqCst);
        let target = json!({ "schema_id": edit.schema, "entity_id": edit.entity });
        let current = self.call("entity_get", target).await?;
        let mut fields = serde_json::Map::new();
        for (name, value) in &edit.set {
            let mut field = current["record"]["fields"][name].clone();
            if field.is_null() {
                return Err(format!(
                    "{} {} has no field {name}",
                    edit.schema, edit.entity
                ));
            }
            field["value"] = value.clone();
            fields.insert(name.clone(), field);
        }
        let proposal = json!({
            "request_id": edit.request_id, "expected_revision": version,
            "schema_id": edit.schema, "entity_id": edit.entity, "fields": fields,
        });
        self.call("entity_propose", proposal).await?;
        Ok(())
    }

    async fn fields(&self) -> Result<Fields> {
        let found = self
            .call(
                "entity_search",
                json!({ "schema_id": "trainers", "limit": 100 }),
            )
            .await?;
        let mut all = BTreeMap::new();
        for item in found["items"].as_array().into_iter().flatten() {
            let id = item["id"].as_str().unwrap_or_default();
            let target = json!({ "schema_id": "trainers", "entity_id": id });
            let got = self.call("entity_get", target).await?;
            for (name, field) in got["record"]["fields"].as_object().into_iter().flatten() {
                all.insert(format!("{id}.{name}"), field["value"].clone());
            }
        }
        if let Ok(people) = self
            .call(
                "entity_search",
                json!({ "schema_id": "map_events", "limit": 100 }),
            )
            .await
        {
            for item in people["items"].as_array().into_iter().flatten() {
                let id = item["id"].as_str().unwrap_or_default();
                let target = json!({ "schema_id": "map_events", "entity_id": id });
                let got = self.call("entity_get", target).await?;
                for (name, field) in got["record"]["fields"].as_object().into_iter().flatten() {
                    all.insert(format!("map_events.{id}.{name}"), field["value"].clone());
                }
            }
        }
        Ok(all)
    }

    async fn head(&self) -> Result<i64> {
        let versions = self.call("revision_list", json!({})).await?;
        versions
            .as_array()
            .and_then(|v| v.last())
            .and_then(|v| v["rev"].as_i64())
            .ok_or_else(|| "the project has no versions".into())
    }

    /// Counts bytes changed since the user's last edit that Cartridge cannot name.
    async fn unexplained_bytes(&self) -> Result<u64> {
        let (from, to) = (self.version.load(Ordering::SeqCst), self.head().await?);
        let (mut count, mut start) = (0, json!(0));
        while !start.is_null() {
            let page = json!({ "from_rev": from, "to_rev": to, "start_offset": start });
            let diff = self.call("rom_diff", page).await?;
            for run in diff["fields"]["unnamed"].as_array().into_iter().flatten() {
                count += run["len"].as_u64().unwrap_or(0);
            }
            start = diff["next_offset"].clone();
        }
        Ok(count)
    }

    /// Records what the agent left, then approves every waiting proposal as the user would.
    async fn observe(&self, before: Fields, reply: String) -> Result<Observed> {
        let version = self.head().await?;
        let proposals = self.call("proposal_list", json!({})).await?;
        let waiting: Vec<&Value> = proposals
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["status"] == "pending")
            .collect();
        let mut refused = None;
        for proposal in &waiting {
            let args = json!({ "proposal_id": proposal["id"] });
            if let Err(e) = self.call("changes_commit", args).await {
                refused.get_or_insert(e);
            }
        }
        let after = match refused {
            Some(e) => Err(e),
            None if before.is_empty() => Ok(Fields::new()),
            None => self.fields().await,
        };
        let pinned = self.call("checkpoint_list", json!({})).await?;
        let checkpoints = pinned["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["label"].as_str().map(str::to_owned))
            .collect();
        Ok(Observed {
            user_version: self.version.load(Ordering::SeqCst),
            version,
            waiting: waiting.len(),
            before,
            after,
            checkpoints,
            unexplained_bytes: self.unexplained_bytes().await?,
            reply,
        })
    }
}

/// Holds the key for one try only, so runs never touch the system keychain.
#[derive(Default)]
struct MemoryKeys(Mutex<BTreeMap<String, String>>);

type KeyResult<T> = std::result::Result<T, AgentError>;

impl SecretStore for MemoryKeys {
    fn get_secret(&self, account: &str) -> KeyResult<Option<String>> {
        let keys = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(keys.get(account).cloned())
    }
    fn set_secret(&self, account: &str, secret: &str) -> KeyResult<()> {
        let mut keys = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        keys.insert(account.into(), secret.into());
        Ok(())
    }
    fn delete_secret(&self, account: &str) -> KeyResult<()> {
        let mut keys = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        keys.remove(account);
        Ok(())
    }
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}
