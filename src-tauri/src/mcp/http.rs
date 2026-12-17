use std::fmt;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::mcp::gateway::McpGateway;
use crate::mcp::protocol::{JsonRpcError, JsonRpcRequest, JsonRpcResponse, ERR_PARSE};
use crate::mcp::McpError;

struct HttpState {
    port: u16,
    token: String,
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
    // Hardcoded loopback + ephemeral port; never expose 0.0.0.0.
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await?;
    let addr = listener.local_addr()?;
    Ok((listener, addr))
}

pub(crate) fn spawn_server(
    listener: TcpListener,
    port: u16,
    token: String,
    max_body_bytes: usize,
    gateway: McpGateway,
) -> (oneshot::Sender<()>, JoinHandle<()>) {
    let state = Arc::new(HttpState {
        port,
        token,
        gateway,
    });
    let app = Router::new()
        .route("/mcp", post(handle_mcp_post))
        .layer(DefaultBodyLimit::max(max_body_bytes))
        .with_state(state);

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

async fn handle_mcp_post(
    State(state): State<Arc<HttpState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let host_ok =
        single_header(&headers, header::HOST).is_some_and(|h| is_valid_host(h, state.port));
    if !host_ok {
        return (StatusCode::FORBIDDEN, Json(json!({ "error": "forbidden" }))).into_response();
    }

    let origin_count = headers.get_all(header::ORIGIN).iter().count();
    if origin_count > 1
        || (origin_count == 1
            && !single_header(&headers, header::ORIGIN).is_some_and(is_valid_origin))
    {
        return (StatusCode::FORBIDDEN, Json(json!({ "error": "forbidden" }))).into_response();
    }

    let auth_ok = single_header(&headers, header::AUTHORIZATION)
        .and_then(|v| v.strip_prefix("Bearer "))
        .is_some_and(|provided| constant_time_eq(state.token.as_bytes(), provided.as_bytes()));
    if !auth_ok {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "unauthorized" })),
        )
            .into_response();
    }

    let req: JsonRpcRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(_) => {
            let err = JsonRpcResponse::err(
                Value::Null,
                JsonRpcError::new(ERR_PARSE, "invalid JSON-RPC payload", None),
            );
            return (StatusCode::BAD_REQUEST, Json(err)).into_response();
        }
    };

    let client_id = headers
        .get("x-cartridge-client")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 64 && s.is_ascii())
        .unwrap_or("mcp-http")
        .to_owned();

    match state.gateway.handle_request(req, client_id).await {
        Some(resp) => (StatusCode::OK, Json(resp)).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

pub(crate) fn is_valid_host(host: &str, expected_port: u16) -> bool {
    let Some((name, port_str)) = host.split_once(':') else {
        return false;
    };
    if !port_str.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let Ok(port) = port_str.parse::<u16>() else {
        return false;
    };
    if port != expected_port || port_str.starts_with('0') {
        return false;
    }
    name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")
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
    let (host, port_suffix) = match rest.find(':') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    let host_ok = host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost");
    host_ok && (port_suffix.is_empty() || is_valid_port_suffix(port_suffix))
}

fn is_valid_port_suffix(suffix: &str) -> bool {
    let Some(port_str) = suffix.strip_prefix(':') else {
        return false;
    };
    !port_str.is_empty()
        && !port_str.starts_with('0')
        && port_str.bytes().all(|b| b.is_ascii_digit())
        && port_str.parse::<u16>().is_ok()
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
        let p = provided.get(i).copied().unwrap_or(0);
        diff |= usize::from(b ^ p);
    }
    std::hint::black_box(diff) == 0
}
