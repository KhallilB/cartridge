use std::collections::BTreeSet;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::watch;

use crate::agent::host::{open_to_chat, tool_ended, tool_started, OUT_OF_ROUNDS};
use crate::mcp::chat_key::ChatCaller;
use crate::mcp::protocol::{
    initialize_result, is_valid_request_id, CallToolResult, InitializeParams, JsonRpcError,
    JsonRpcRequest, JsonRpcResponse, McpToolDescriptor, ToolsCallParams, ToolsListParams,
    ERR_INTERNAL, ERR_INVALID_PARAMS, ERR_INVALID_REQUEST, ERR_METHOD_NOT_FOUND,
};
use crate::runtime::events::{EventBus, StudioEventKind};
use crate::runtime::registry::{
    CallerKind, CommandContext, CommandMeta, CommandRegistry, ErrorPayload, RiskLevel, RuntimeError,
};
use crate::runtime::writer::ProjectWriter;

/// Who sent a request, as its key shows.
#[derive(Clone)]
pub enum Caller {
    Outside { client_id: String },
    Chat(ChatCaller),
}

impl From<&str> for Caller {
    fn from(client_id: &str) -> Self {
        Self::Outside {
            client_id: client_id.into(),
        }
    }
}

/// Thin adapter exposing `CommandRegistry` over transport-agnostic MCP JSON-RPC.
#[derive(Clone)]
pub struct McpGateway {
    registry: Arc<CommandRegistry>,
    writer: ProjectWriter,
    events: EventBus,
    capabilities: Arc<RwLock<BTreeSet<String>>>,
    cancel_tx: watch::Sender<u64>,
    call_timeout: Duration,
}

impl McpGateway {
    pub fn new(
        registry: Arc<CommandRegistry>,
        writer: ProjectWriter,
        events: EventBus,
        capabilities: Arc<RwLock<BTreeSet<String>>>,
        call_timeout: Duration,
    ) -> Self {
        let (cancel_tx, _) = watch::channel(0u64);
        Self {
            registry,
            writer,
            events,
            capabilities,
            cancel_tx,
            call_timeout,
        }
    }

    pub fn cancel_in_flight(&self) {
        self.cancel_tx.send_modify(|g| *g = g.wrapping_add(1));
    }

    pub async fn handle_request(
        &self,
        req: JsonRpcRequest,
        caller: Caller,
    ) -> Option<JsonRpcResponse> {
        if req.jsonrpc != "2.0" {
            let id = req.id.filter(is_valid_request_id).unwrap_or(Value::Null);
            return Some(JsonRpcResponse::err(
                id,
                JsonRpcError::new(ERR_INVALID_REQUEST, "jsonrpc must be '2.0'", None),
            ));
        }
        let id = req.id?;
        if !is_valid_request_id(&id) {
            return Some(JsonRpcResponse::err(
                Value::Null,
                JsonRpcError::new(ERR_INVALID_REQUEST, "invalid request id", None),
            ));
        }
        let out = match req.method.as_str() {
            "initialize" => {
                parse_optional::<InitializeParams>(req.params).map(|_| initialize_result())
            }
            "ping" => Ok(json!({})),
            "tools/list" => parse_optional::<ToolsListParams>(req.params)
                .and_then(|_| match &caller {
                    Caller::Outside { .. } => self.list_tools(),
                    Caller::Chat(_) => self.list_tools_if(open_to_chat),
                })
                .map(|tools| json!({ "tools": tools })),
            "tools/call" => {
                self.dispatch_tool_call(&caller, req.params.unwrap_or(Value::Null))
                    .await
            }
            method => Err(JsonRpcError::new(
                ERR_METHOD_NOT_FOUND,
                format!("unknown method: {method}"),
                None,
            )),
        };
        Some(match out {
            Ok(val) => JsonRpcResponse::ok(id, val),
            Err(err) => JsonRpcResponse::err(id, err),
        })
    }

    pub fn list_tools(&self) -> Result<Vec<McpToolDescriptor>, JsonRpcError> {
        // Defense in depth: never advertise CommitMutation tools to external MCP agents.
        self.list_tools_if(|m| m.risk != RiskLevel::CommitMutation)
    }

    fn list_tools_if(
        &self,
        shown: fn(&CommandMeta) -> bool,
    ) -> Result<Vec<McpToolDescriptor>, JsonRpcError> {
        Ok(self
            .registry
            .list_commands(&self.active_capabilities()?)
            .into_iter()
            .filter(shown)
            .map(|m| McpToolDescriptor {
                name: m.name,
                description: m.description,
                input_schema: m.input_schema,
            })
            .collect())
    }

    async fn dispatch_tool_call(&self, caller: &Caller, raw: Value) -> Result<Value, JsonRpcError> {
        let params: ToolsCallParams = serde_json::from_value(raw)
            .map_err(|e| JsonRpcError::new(ERR_INVALID_PARAMS, e.to_string(), None))?;
        if params.name.trim().is_empty() {
            return Err(JsonRpcError::new(
                ERR_INVALID_PARAMS,
                "tool name must be non-empty",
                None,
            ));
        }
        let args = params.arguments.unwrap_or_else(|| json!({}));
        if !args.is_object() {
            return Err(JsonRpcError::new(
                ERR_INVALID_PARAMS,
                "tool arguments must be a JSON object",
                None,
            ));
        }
        match caller {
            Caller::Outside { client_id } => {
                let kind = CallerKind::McpAgent {
                    client_id: client_id.clone(),
                };
                let ctx = self.context(kind, self.writer.clone())?;
                tool_answer(self.run_tool(&ctx, &params.name, args).await?)
            }
            Caller::Chat(caller) => {
                let args = without_added_spaces(args);
                self.chat_call(caller, &params.name, args).await
            }
        }
    }

    /// Runs a chat's call and shows it in the chat.
    async fn chat_call(
        &self,
        caller: &ChatCaller,
        tool: &str,
        args: Value,
    ) -> Result<Value, JsonRpcError> {
        let message = caller
            .message
            .as_deref()
            .ok_or_else(JsonRpcError::cancelled)?;
        let kind = CallerKind::EmbeddedAgent {
            provider: caller.chat.agent.clone(),
        };
        let ctx = self.context(kind, self.writer.gated(&message.gate))?;
        let project_id = &caller.chat.project_id;
        let tools = self.registry.list_commands(&ctx.active_capabilities);
        let turn_id = &message.turn_id;
        let shown = |payload| {
            let kind = StudioEventKind::AgentToolCall;
            ctx.publish(project_id, kind, payload)
        };
        let Some(call) = message.next_call() else {
            let refused = |message: &str| ErrorPayload {
                code: "OUT_OF_CALLS".into(),
                message: message.into(),
            };
            // Shown as a step, so the screen keeps the words written before it.
            // The window folds a run of these by the `-call-refused` ending.
            let id = format!("{turn_id}-call-refused");
            shown(tool_started(turn_id, &id, tool)).ok_or_else(JsonRpcError::cancelled)?;
            let why = refused("No tool calls left for this message.");
            shown(tool_ended(turn_id, &id, tool, Err(why)));
            return to_value(CallToolResult::err(&refused(OUT_OF_ROUNDS))?);
        };
        let started = tool_started(turn_id, &call.id, tool);
        shown(started).ok_or_else(JsonRpcError::cancelled)?;
        let cut_off = Err(JsonRpcError::cancelled().to_payload());
        let mut end = EndEvent {
            ctx: &ctx,
            project_id,
            payload: tool_ended(turn_id, &call.id, tool, cut_off),
        };
        let outcome = match caller.check(&tools, tool, &args) {
            Ok(()) => self.run_tool(&ctx, tool, args).await,
            Err(refused) => Ok(Err(refused)),
        };
        let ended = match &outcome {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(err)) => Err(err.to_payload()),
            Err(err) => Err(err.to_payload()),
        };
        end.payload = tool_ended(turn_id, &call.id, tool, ended);
        tool_answer(outcome?)
    }

    fn active_capabilities(&self) -> Result<BTreeSet<String>, JsonRpcError> {
        self.capabilities
            .read()
            .map(|g| g.clone())
            .map_err(|_| JsonRpcError::new(ERR_INTERNAL, "capability lock poisoned", None))
    }

    fn context(
        &self,
        caller: CallerKind,
        writer: ProjectWriter,
    ) -> Result<CommandContext, JsonRpcError> {
        Ok(CommandContext {
            caller,
            active_capabilities: self.active_capabilities()?,
            writer,
            events: self.events.clone(),
        })
    }

    /// The outer error means the call was cancelled or ran out of time.
    async fn run_tool(
        &self,
        ctx: &CommandContext,
        name: &str,
        args: Value,
    ) -> Result<Result<Value, RuntimeError>, JsonRpcError> {
        let mut cancel_rx = self.cancel_tx.subscribe();
        cancel_rx.borrow_and_update();
        tokio::select! {
            biased;
            _ = ctx.writer.gate.closed() => Err(JsonRpcError::cancelled()),
            _ = cancel_rx.changed() => Err(JsonRpcError::cancelled()),
            res = self.registry.dispatch(name, args, ctx) => Ok(res),
            _ = tokio::time::sleep(self.call_timeout) => Err(JsonRpcError::timeout()),
        }
    }
}

/// Shows that a call ended when dropped, so one whose connection closed doesn't stay running.
struct EndEvent<'a> {
    ctx: &'a CommandContext,
    project_id: &'a str,
    payload: Value,
}

impl Drop for EndEvent<'_> {
    fn drop(&mut self) {
        let kind = StudioEventKind::AgentToolCall;
        self.ctx.publish(self.project_id, kind, self.payload.take());
    }
}

/// Cartridge writes these into what it sends an agent, which may copy them into what it saves.
fn without_added_spaces(args: Value) -> Value {
    let text = args.to_string();
    let text = text.replace("@\u{200B}", "@").replace("$\u{200B}", "$");
    // Taking characters out of its strings leaves JSON valid.
    serde_json::from_str(&text).unwrap_or(args)
}

fn tool_answer(outcome: Result<Value, RuntimeError>) -> Result<Value, JsonRpcError> {
    let tool_result = match outcome {
        Ok(val) => CallToolResult::ok(&val)?,
        // Agents show the model only tool results, so a refusal it should read has to be one.
        Err(
            err @ (RuntimeError::EditRefused(_)
            | RuntimeError::GameLacks(_)
            | RuntimeError::ReadOnlyRecords(_)
            | RuntimeError::RecordsLost(_)
            | RuntimeError::InvalidParams(_)
            | RuntimeError::Persistence(_)
            | RuntimeError::Emulator(_)),
        ) => CallToolResult::err(&err.to_agent_payload())?,
        Err(err) => return Err(JsonRpcError::from_runtime(&err)),
    };
    to_value(tool_result)
}

fn to_value(result: CallToolResult) -> Result<Value, JsonRpcError> {
    serde_json::to_value(result).map_err(|e| JsonRpcError::new(ERR_INTERNAL, e.to_string(), None))
}

fn parse_optional<T: serde::de::DeserializeOwned>(
    params: Option<Value>,
) -> Result<Option<T>, JsonRpcError> {
    match params {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v)
            .map(Some)
            .map_err(|e| JsonRpcError::new(ERR_INVALID_PARAMS, e.to_string(), None)),
    }
}
