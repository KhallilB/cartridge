use std::collections::BTreeSet;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::watch;

use crate::mcp::protocol::{
    initialize_result, is_valid_request_id, CallToolResult, InitializeParams, JsonRpcError,
    JsonRpcRequest, JsonRpcResponse, McpToolDescriptor, ToolsCallParams, ToolsListParams,
    ERR_INTERNAL, ERR_INVALID_PARAMS, ERR_INVALID_REQUEST, ERR_METHOD_NOT_FOUND,
};
use crate::runtime::events::EventBus;
use crate::runtime::registry::{
    CallerKind, CommandContext, CommandRegistry, RiskLevel, RuntimeError,
};
use crate::runtime::writer::ProjectWriter;

/// Who sent a request, as its key shows.
#[derive(Clone)]
pub enum Caller {
    Outside { client_id: String },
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
                .and_then(|_| self.list_tools())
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
        Ok(self
            .registry
            .list_commands(&self.active_capabilities()?)
            .into_iter()
            // Defense in depth: never advertise CommitMutation tools to external MCP agents.
            .filter(|m| m.risk != RiskLevel::CommitMutation)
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
        let Caller::Outside { client_id } = caller;
        let kind = CallerKind::McpAgent {
            client_id: client_id.clone(),
        };
        tool_answer(self.run_tool(kind, &params.name, args).await?)
    }

    fn active_capabilities(&self) -> Result<BTreeSet<String>, JsonRpcError> {
        self.capabilities
            .read()
            .map(|g| g.clone())
            .map_err(|_| JsonRpcError::new(ERR_INTERNAL, "capability lock poisoned", None))
    }

    /// The outer error means the call was cancelled or ran out of time.
    async fn run_tool(
        &self,
        caller: CallerKind,
        name: &str,
        args: Value,
    ) -> Result<Result<Value, RuntimeError>, JsonRpcError> {
        let ctx = CommandContext {
            caller,
            active_capabilities: self.active_capabilities()?,
            writer: self.writer.clone(),
            events: self.events.clone(),
        };
        let mut cancel_rx = self.cancel_tx.subscribe();
        cancel_rx.borrow_and_update();
        tokio::select! {
            res = self.registry.dispatch(name, args, &ctx) => Ok(res),
            _ = cancel_rx.changed() => Err(JsonRpcError::cancelled()),
            _ = tokio::time::sleep(self.call_timeout) => Err(JsonRpcError::timeout()),
        }
    }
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
    serde_json::to_value(tool_result)
        .map_err(|e| JsonRpcError::new(ERR_INTERNAL, e.to_string(), None))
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
