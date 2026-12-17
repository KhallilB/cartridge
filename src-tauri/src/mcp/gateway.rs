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
use crate::runtime::registry::{CallerKind, CommandContext, CommandRegistry, RiskLevel};
use crate::runtime::writer::ProjectWriter;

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

    /// Cancels all currently in-flight MCP tool calls without wedging future calls.
    pub fn cancel_in_flight(&self) {
        let next = self.cancel_tx.borrow().wrapping_add(1);
        let _ = self.cancel_tx.send(next);
    }

    pub async fn handle_request(
        &self,
        req: JsonRpcRequest,
        client_id: String,
    ) -> Option<JsonRpcResponse> {
        if req.jsonrpc != "2.0" {
            let id = req.id.filter(is_valid_request_id).unwrap_or(Value::Null);
            return Some(JsonRpcResponse::err(
                id,
                JsonRpcError::new(ERR_INVALID_REQUEST, "jsonrpc must be '2.0'", None),
            ));
        }

        // JSON-RPC notifications omit `id` and receive no response body.
        let id = req.id?;
        if !is_valid_request_id(&id) {
            return Some(JsonRpcResponse::err(
                Value::Null,
                JsonRpcError::new(ERR_INVALID_REQUEST, "invalid request id", None),
            ));
        }

        match req.method.as_str() {
            "initialize" => match parse_optional::<InitializeParams>(req.params) {
                Ok(_) => Some(JsonRpcResponse::ok(id, initialize_result())),
                Err(err) => Some(JsonRpcResponse::err(id, err)),
            },
            "ping" => Some(JsonRpcResponse::ok(id, json!({}))),
            "tools/list" => match parse_optional::<ToolsListParams>(req.params) {
                Ok(_) => match self.list_tools() {
                    Ok(tools) => Some(JsonRpcResponse::ok(id, json!({ "tools": tools }))),
                    Err(err) => Some(JsonRpcResponse::err(id, err)),
                },
                Err(err) => Some(JsonRpcResponse::err(id, err)),
            },
            "tools/call" => {
                let raw = req.params.unwrap_or(Value::Null);
                let params: ToolsCallParams = match serde_json::from_value(raw) {
                    Ok(p) => p,
                    Err(e) => {
                        return Some(JsonRpcResponse::err(
                            id,
                            JsonRpcError::new(ERR_INVALID_PARAMS, e.to_string(), None),
                        ));
                    }
                };
                match self.call_tool(client_id, params).await {
                    Ok(result) => match serde_json::to_value(result) {
                        Ok(val) => Some(JsonRpcResponse::ok(id, val)),
                        Err(e) => Some(JsonRpcResponse::err(
                            id,
                            JsonRpcError::new(ERR_INTERNAL, e.to_string(), None),
                        )),
                    },
                    Err(err) => Some(JsonRpcResponse::err(id, err)),
                }
            }
            method => Some(JsonRpcResponse::err(
                id,
                JsonRpcError::new(
                    ERR_METHOD_NOT_FOUND,
                    format!("unknown method: {method}"),
                    None,
                ),
            )),
        }
    }

    pub fn list_tools(&self) -> Result<Vec<McpToolDescriptor>, JsonRpcError> {
        let caps = self
            .capabilities
            .read()
            .map_err(|_| JsonRpcError::new(ERR_INTERNAL, "capability lock poisoned", None))?;
        let tools = self
            .registry
            .list_commands(&caps)
            .into_iter()
            // Defense in depth: never advertise CommitMutation tools to external MCP agents.
            .filter(|meta| meta.risk != RiskLevel::CommitMutation)
            .map(|meta| McpToolDescriptor {
                name: meta.name,
                description: meta.description,
                input_schema: meta.input_schema,
            })
            .collect();
        Ok(tools)
    }

    async fn call_tool(
        &self,
        client_id: String,
        params: ToolsCallParams,
    ) -> Result<CallToolResult, JsonRpcError> {
        if params.name.trim().is_empty() {
            return Err(JsonRpcError::new(
                ERR_INVALID_PARAMS,
                "tool name must be non-empty",
                None,
            ));
        }
        let active_capabilities = self
            .capabilities
            .read()
            .map(|g| g.clone())
            .map_err(|_| JsonRpcError::new(ERR_INTERNAL, "capability lock poisoned", None))?;
        let ctx = CommandContext {
            caller: CallerKind::McpAgent { client_id },
            active_capabilities,
            writer: self.writer.clone(),
            events: self.events.clone(),
        };
        let args = params.arguments.unwrap_or_else(|| json!({}));
        if !args.is_object() {
            return Err(JsonRpcError::new(
                ERR_INVALID_PARAMS,
                "tool arguments must be a JSON object",
                None,
            ));
        }

        let mut cancel_rx = self.cancel_tx.subscribe();
        cancel_rx.borrow_and_update();

        let dispatch = self.registry.dispatch(&params.name, args, &ctx);
        let result = tokio::select! {
            res = dispatch => res.map_err(|e| JsonRpcError::from_runtime(&e))?,
            changed = cancel_rx.changed() => {
                let _ = changed;
                return Err(JsonRpcError::cancelled());
            }
            _ = tokio::time::sleep(self.call_timeout) => {
                return Err(JsonRpcError::timeout());
            }
        };
        CallToolResult::ok(&result)
    }
}

fn parse_optional<T>(params: Option<Value>) -> Result<Option<T>, JsonRpcError>
where
    T: serde::de::DeserializeOwned,
{
    match params {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v)
            .map(Some)
            .map_err(|e| JsonRpcError::new(ERR_INVALID_PARAMS, e.to_string(), None)),
    }
}
