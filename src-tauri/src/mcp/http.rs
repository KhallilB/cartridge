use std::fmt;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::mcp::chat_key::ChatKeys;
use crate::mcp::gateway::{Caller, McpGateway};
use crate::mcp::protocol::{
    JsonRpcError, JsonRpcRequest, JsonRpcResponse, ERR_INVALID_REQUEST, ERR_PARSE,
};
use crate::mcp::McpError;

const MAX_BATCH_SIZE: usize = 64;

struct HttpState {
    port: u16,
    token: String,
    chat_keys: ChatKeys,
    gateway: McpGateway,
}

impl fmt::Debug for HttpState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpState")
            .field("port", &self.port)
            .field("token", &"[REDACTED]")
            .finish()
    }
}

pub(crate) async fn bind_loopback() -> Result<(TcpListener, SocketAddr), McpError> {
    // Hardcoded loopback + ephemeral port; never bind wildcard interfaces.
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await?;
    let addr = listener.local_addr()?;
    Ok((listener, addr))
}

pub(crate) fn spawn_server(
    listener: TcpListener,
    port: u16,
    token: String,
    chat_keys: ChatKeys,
    max_body_bytes: usize,
    gateway: McpGateway,
) -> (oneshot::Sender<()>, JoinHandle<()>) {
    let app = Router::new()
        .route("/mcp", post(handle_mcp_post))
        .layer(DefaultBodyLimit::max(max_body_bytes))
        .with_state(Arc::new(HttpState {
            port,
            token,
            chat_keys,
            gateway,
        }));
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.await;
            })
            .await;
    });
    (shutdown_tx, task)
}

type Refusal = (StatusCode, Json<Value>);

fn refuse(status: StatusCode, error: &str) -> Refusal {
    (status, Json(json!({ "error": error })))
}

/// Runs before the body is read, so a slow request can't join a chat's next message.
impl FromRequestParts<Arc<HttpState>> for Caller {
    type Rejection = Refusal;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<HttpState>,
    ) -> Result<Self, Self::Rejection> {
        identify(&parts.headers, state)
    }
}

fn identify(headers: &HeaderMap, state: &HttpState) -> Result<Caller, Refusal> {
    let forbidden = || refuse(StatusCode::FORBIDDEN, "forbidden");
    if !single_header(headers, header::HOST).is_some_and(|h| is_valid_host(h, state.port)) {
        return Err(forbidden());
    }
    let origin_count = headers.get_all(header::ORIGIN).iter().count();
    if origin_count > 1
        || (origin_count == 1
            && !single_header(headers, header::ORIGIN).is_some_and(is_valid_origin))
    {
        return Err(forbidden());
    }
    let unauthorized = || refuse(StatusCode::UNAUTHORIZED, "unauthorized");
    let key = single_header(headers, header::AUTHORIZATION)
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(unauthorized)?;
    if !constant_time_eq(state.token.as_bytes(), key.as_bytes()) {
        let chat = state.chat_keys.find(key).ok_or_else(unauthorized)?;
        return Ok(Caller::Chat(chat));
    }
    let client_id = headers
        .get("x-cartridge-client")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 64 && s.is_ascii())
        .unwrap_or("mcp-http");
    Ok(client_id.into())
}

async fn handle_mcp_post(
    State(state): State<Arc<HttpState>>,
    caller: Result<Caller, Refusal>,
    body: Bytes,
) -> Response {
    // Refused only now: closing with the body unread can reset the connection before the answer.
    let caller = match caller {
        Ok(caller) => caller,
        Err(refusal) => return refusal.into_response(),
    };
    let Ok(payload) = serde_json::from_slice::<Value>(&body) else {
        let err = JsonRpcResponse::err(
            Value::Null,
            JsonRpcError::new(ERR_PARSE, "invalid JSON-RPC payload", None),
        );
        return (StatusCode::BAD_REQUEST, Json(err)).into_response();
    };

    if let Value::Array(items) = payload {
        if items.is_empty() || items.len() > MAX_BATCH_SIZE {
            let err = JsonRpcResponse::err(
                Value::Null,
                JsonRpcError::new(ERR_INVALID_REQUEST, "invalid JSON-RPC batch", None),
            );
            return (StatusCode::BAD_REQUEST, Json(err)).into_response();
        }
        let mut responses = Vec::with_capacity(items.len());
        for item in items {
            match serde_json::from_value::<JsonRpcRequest>(item) {
                Ok(req) => {
                    if let Some(resp) = state.gateway.handle_request(req, caller.clone()).await {
                        responses.push(resp);
                    }
                }
                Err(_) => responses.push(JsonRpcResponse::err(
                    Value::Null,
                    JsonRpcError::new(ERR_INVALID_REQUEST, "invalid JSON-RPC request", None),
                )),
            }
        }
        return if responses.is_empty() {
            StatusCode::ACCEPTED.into_response()
        } else {
            (StatusCode::OK, Json(responses)).into_response()
        };
    }

    let Ok(req) = serde_json::from_value::<JsonRpcRequest>(payload) else {
        let err = JsonRpcResponse::err(
            Value::Null,
            JsonRpcError::new(ERR_INVALID_REQUEST, "invalid JSON-RPC request", None),
        );
        return (StatusCode::BAD_REQUEST, Json(err)).into_response();
    };
    match state.gateway.handle_request(req, caller).await {
        Some(resp) => (StatusCode::OK, Json(resp)).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

pub(crate) fn is_valid_host(host: &str, expected_port: u16) -> bool {
    let Some((name, port_str)) = host.split_once(':') else {
        return false;
    };
    !port_str.starts_with('0')
        && port_str.bytes().all(|b| b.is_ascii_digit())
        && port_str.parse::<u16>().ok() == Some(expected_port)
        && (name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost"))
}

pub(crate) fn is_valid_origin(origin: &str) -> bool {
    let Some(rest) = origin.strip_prefix("http://") else {
        return false;
    };
    if rest.is_empty()
        || rest
            .bytes()
            .any(|b| matches!(b, b'/' | b'?' | b'#' | b'@' | b' ' | b'\t' | b'\r' | b'\n'))
    {
        return false;
    }
    if let Some(after_v6) = rest.strip_prefix("[::1]") {
        return after_v6.is_empty() || is_valid_port_suffix(after_v6);
    }
    let (host, port_suffix) = rest
        .find(':')
        .map_or((rest, ""), |i| (&rest[..i], &rest[i..]));
    (host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost"))
        && (port_suffix.is_empty() || is_valid_port_suffix(port_suffix))
}

fn is_valid_port_suffix(suffix: &str) -> bool {
    suffix.strip_prefix(':').is_some_and(|p| {
        !p.is_empty()
            && !p.starts_with('0')
            && p.bytes().all(|b| b.is_ascii_digit())
            && p.parse::<u16>().is_ok()
    })
}

fn single_header(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    let mut iter = headers.get_all(name).iter();
    let first = iter.next()?;
    if iter.next().is_some() {
        return None;
    }
    first.to_str().ok()
}

pub(crate) fn constant_time_eq(expected: &[u8], provided: &[u8]) -> bool {
    let mut diff = expected.len() ^ provided.len();
    for (i, &b) in expected.iter().enumerate() {
        diff |= usize::from(b ^ provided.get(i).copied().unwrap_or(0));
    }
    std::hint::black_box(diff) == 0
}
