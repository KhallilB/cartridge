use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::agent::guidance::GUIDANCE;
use crate::runtime::registry::{ErrorPayload, RuntimeError};

pub const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
pub const ERR_PARSE: i32 = -32700;
pub const ERR_INVALID_REQUEST: i32 = -32600;
pub const ERR_METHOD_NOT_FOUND: i32 = -32601;
pub const ERR_INVALID_PARAMS: i32 = -32602;
pub const ERR_INTERNAL: i32 = -32603;
pub const ERR_LOCAL_APPROVAL_REQUIRED: i32 = -32001;
pub const ERR_CAPABILITY_DENIED: i32 = -32002;
pub const ERR_CANCELLED: i32 = -32003;
pub const ERR_DOMAIN: i32 = -32004;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    #[serde(default)]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Option<Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: &'static str,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl JsonRpcResponse {
    pub fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: Some(result),
            error: None,
        }
    }
    pub fn err(id: Value, error: JsonRpcError) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(error),
        }
    }
}

impl JsonRpcError {
    pub fn new(code: i32, message: impl Into<String>, data: Option<Value>) -> Self {
        Self {
            code,
            message: message.into(),
            data,
        }
    }

    pub fn from_runtime(err: &RuntimeError) -> Self {
        let code = match err {
            RuntimeError::UnknownCommand(_) => ERR_METHOD_NOT_FOUND,
            RuntimeError::InvalidParams(_)
            | RuntimeError::AuthoringValidation { .. }
            | RuntimeError::EditRefused(_) => ERR_INVALID_PARAMS,
            RuntimeError::LocalApprovalRequired { .. } => ERR_LOCAL_APPROVAL_REQUIRED,
            RuntimeError::CapabilityDenied { .. }
            | RuntimeError::GameLacks(_)
            | RuntimeError::ReadOnlyRecords(_)
            | RuntimeError::RecordsLost(_) => ERR_CAPABILITY_DENIED,
            RuntimeError::WriterUnavailable | RuntimeError::Internal(_) => ERR_INTERNAL,
            RuntimeError::Persistence(_) | RuntimeError::Emulator(_) => ERR_DOMAIN,
        };
        Self::new(
            code,
            err.to_string(),
            serde_json::to_value(err.to_payload()).ok(),
        )
    }

    pub fn to_payload(&self) -> ErrorPayload {
        let code = self.data.as_ref().and_then(|data| data["code"].as_str());
        ErrorPayload::new(code.unwrap_or("INTERNAL"), self.message.clone())
    }

    pub fn cancelled() -> Self {
        Self::new(
            ERR_CANCELLED,
            "tool call cancelled",
            Some(json!({ "code": "CANCELLED", "message": "tool call cancelled" })),
        )
    }

    pub fn timeout() -> Self {
        Self::new(
            ERR_CANCELLED,
            "tool call timed out",
            Some(json!({ "code": "TIMEOUT", "message": "tool call timed out" })),
        )
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InitializeParams {
    pub protocol_version: String,
    #[serde(default)]
    pub capabilities: Option<Value>,
    #[serde(default)]
    pub client_info: Option<ClientInfo>,
    #[serde(default, rename = "_meta")]
    pub meta: Option<Value>,
}

/// Open-ended by spec: clients may add a title, description or icons.
#[derive(Debug, Clone, Deserialize)]
pub struct ClientInfo {
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolsListParams {
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default, rename = "_meta")]
    pub meta: Option<Value>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolsCallParams {
    pub name: String,
    #[serde(default)]
    pub arguments: Option<Value>,
    #[serde(default, rename = "_meta")]
    pub meta: Option<Value>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolDescriptor {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallToolResult {
    pub content: Vec<TextContent>,
    pub is_error: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TextContent {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub text: String,
}

impl CallToolResult {
    pub fn ok(value: &Value) -> Result<Self, JsonRpcError> {
        let text = serde_json::to_string(value)
            .map_err(|e| JsonRpcError::new(ERR_INTERNAL, e.to_string(), None))?;
        Ok(Self {
            content: vec![TextContent { kind: "text", text }],
            is_error: false,
        })
    }

    pub fn err(payload: &ErrorPayload) -> Result<Self, JsonRpcError> {
        let text = serde_json::to_string(payload)
            .map_err(|e| JsonRpcError::new(ERR_INTERNAL, e.to_string(), None))?;
        Ok(Self {
            content: vec![TextContent { kind: "text", text }],
            is_error: true,
        })
    }
}

pub fn initialize_result() -> Value {
    json!({
        "protocolVersion": MCP_PROTOCOL_VERSION,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "cartridge", "version": env!("CARGO_PKG_VERSION") },
        "instructions": GUIDANCE
    })
}

pub fn is_valid_request_id(id: &Value) -> bool {
    matches!(id, Value::String(_) | Value::Number(_) | Value::Null)
}
