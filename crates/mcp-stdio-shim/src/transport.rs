use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

use crate::error::ShimError;
use crate::manifest::SessionManifest;

pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
pub const DEFAULT_READ_TIMEOUT: Duration = Duration::from_secs(35);
pub const DEFAULT_MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_HEADER_BYTES: usize = 32 * 1024;
pub const CLIENT_HEADER_VALUE: &str = "mcp-stdio-shim";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

pub trait HttpTransport {
    fn send(&self, manifest: &SessionManifest, body: &[u8])
        -> Result<TransportResponse, ShimError>;
}

#[derive(Debug, Clone)]
pub struct LoopbackHttpTransport {
    connect_timeout: Duration,
    read_timeout: Duration,
    max_response_bytes: usize,
}

impl Default for LoopbackHttpTransport {
    fn default() -> Self {
        Self {
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            read_timeout: DEFAULT_READ_TIMEOUT,
            max_response_bytes: DEFAULT_MAX_RESPONSE_BYTES,
        }
    }
}

impl LoopbackHttpTransport {
    pub fn new(
        connect_timeout: Duration,
        read_timeout: Duration,
        max_response_bytes: usize,
    ) -> Self {
        Self {
            connect_timeout,
            read_timeout,
            max_response_bytes,
        }
    }
}

impl HttpTransport for LoopbackHttpTransport {
    fn send(
        &self,
        manifest: &SessionManifest,
        body: &[u8],
    ) -> Result<TransportResponse, ShimError> {
        // Hardcoded loopback IPv4; impossible to connect to non-loopback hosts.
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, manifest.port));
        let mut stream =
            TcpStream::connect_timeout(&addr, self.connect_timeout).map_err(|err| {
                ShimError::AppOffline(format!("failed to connect to {addr}: {}", err.kind()))
            })?;
        let _ = stream.set_read_timeout(Some(self.read_timeout));
        let _ = stream.set_write_timeout(Some(self.connect_timeout));

        let head = format!(
            "POST /mcp HTTP/1.1\r\n\
             Host: 127.0.0.1:{}\r\n\
             Authorization: Bearer {}\r\n\
             X-Cartridge-Client: {}\r\n\
             Content-Type: application/json\r\n\
             Content-Length: {}\r\n\
             Connection: close\r\n\r\n",
            manifest.port,
            manifest.token,
            CLIENT_HEADER_VALUE,
            body.len()
        );
        stream
            .write_all(head.as_bytes())
            .and_then(|()| stream.write_all(body))
            .and_then(|()| stream.flush())
            .map_err(|err| {
                ShimError::UpstreamError(format!("failed to send request: {}", err.kind()))
            })?;

        let read_cap = self
            .max_response_bytes
            .saturating_add(MAX_HEADER_BYTES)
            .saturating_add(1);
        let mut raw = Vec::new();
        let limit = u64::try_from(read_cap).unwrap_or(u64::MAX);
        stream.take(limit).read_to_end(&mut raw).map_err(|err| {
            ShimError::UpstreamError(format!("failed to read response: {}", err.kind()))
        })?;
        if raw.len() >= read_cap {
            return Err(ShimError::UpstreamError(
                "response exceeded maximum allowed size".into(),
            ));
        }

        parse_http_response(&raw, self.max_response_bytes)
    }
}

pub(crate) fn parse_http_response(
    raw: &[u8],
    max_body_bytes: usize,
) -> Result<TransportResponse, ShimError> {
    let header_end = find_subslice(raw, b"\r\n\r\n")
        .ok_or_else(|| ShimError::UpstreamError("incomplete HTTP response headers".into()))?;
    if header_end > MAX_HEADER_BYTES {
        return Err(ShimError::UpstreamError(
            "HTTP response headers exceed limit".into(),
        ));
    }
    let head_bytes = raw
        .get(..header_end)
        .ok_or_else(|| ShimError::UpstreamError("invalid HTTP header slice".into()))?;
    let body_start = header_end
        .checked_add(4)
        .ok_or_else(|| ShimError::UpstreamError("HTTP header offset overflow".into()))?;
    let body_slice = raw
        .get(body_start..)
        .ok_or_else(|| ShimError::UpstreamError("invalid HTTP body slice".into()))?;

    let head = std::str::from_utf8(head_bytes)
        .map_err(|_| ShimError::UpstreamError("non-UTF-8 HTTP response headers".into()))?;
    let mut lines = head.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| ShimError::UpstreamError("missing HTTP status line".into()))?;
    let status = parse_status_code(status_line)?;

    let mut content_length: Option<usize> = None;
    let mut is_chunked = false;
    for line in lines {
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| ShimError::UpstreamError("malformed HTTP header line".into()))?;
        let name = name.trim();
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            let parsed = value
                .parse::<usize>()
                .map_err(|_| ShimError::UpstreamError("invalid Content-Length header".into()))?;
            if content_length.is_some() {
                return Err(ShimError::UpstreamError(
                    "duplicate Content-Length header".into(),
                ));
            }
            content_length = Some(parsed);
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            if is_chunked || !value.eq_ignore_ascii_case("chunked") {
                return Err(ShimError::UpstreamError(
                    "unsupported or duplicate Transfer-Encoding".into(),
                ));
            }
            is_chunked = true;
        }
    }

    if is_chunked && content_length.is_some() {
        return Err(ShimError::UpstreamError(
            "conflicting Transfer-Encoding and Content-Length".into(),
        ));
    }

    let body = if is_chunked {
        decode_chunked(body_slice, max_body_bytes)?
    } else if let Some(len) = content_length {
        if len > max_body_bytes {
            return Err(ShimError::UpstreamError(
                "response Content-Length exceeds limit".into(),
            ));
        }
        if body_slice.len() != len {
            return Err(ShimError::UpstreamError(
                "response body length does not match Content-Length".into(),
            ));
        }
        body_slice.to_vec()
    } else {
        if body_slice.len() > max_body_bytes {
            return Err(ShimError::UpstreamError(
                "response body exceeds limit".into(),
            ));
        }
        body_slice.to_vec()
    };

    Ok(TransportResponse { status, body })
}

fn parse_status_code(line: &str) -> Result<u16, ShimError> {
    let rest = line
        .strip_prefix("HTTP/1.1 ")
        .or_else(|| line.strip_prefix("HTTP/1.0 "))
        .ok_or_else(|| ShimError::UpstreamError("unsupported HTTP version".into()))?;
    let code_str = rest.split_ascii_whitespace().next().unwrap_or("");
    if code_str.len() != 3 || !code_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ShimError::UpstreamError("invalid HTTP status code".into()));
    }
    code_str
        .parse::<u16>()
        .map_err(|_| ShimError::UpstreamError("invalid HTTP status code".into()))
}

fn decode_chunked(input: &[u8], max_body_bytes: usize) -> Result<Vec<u8>, ShimError> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    loop {
        let rest = input
            .get(pos..)
            .ok_or_else(|| ShimError::UpstreamError("truncated chunked stream".into()))?;
        let line_end = find_subslice(rest, b"\r\n")
            .ok_or_else(|| ShimError::UpstreamError("unterminated chunk size line".into()))?;
        let size_line = std::str::from_utf8(
            rest.get(..line_end)
                .ok_or_else(|| ShimError::UpstreamError("invalid chunk size slice".into()))?,
        )
        .map_err(|_| ShimError::UpstreamError("non-UTF-8 chunk size".into()))?;
        let hex_part = size_line.split(';').next().unwrap_or("").trim();
        if hex_part.is_empty() {
            return Err(ShimError::UpstreamError("empty chunk size".into()));
        }
        let chunk_len = usize::from_str_radix(hex_part, 16)
            .map_err(|_| ShimError::UpstreamError("invalid hex chunk size".into()))?;
        pos = pos
            .checked_add(line_end)
            .and_then(|v| v.checked_add(2))
            .ok_or_else(|| ShimError::UpstreamError("chunk offset overflow".into()))?;

        if chunk_len == 0 {
            let trailer = input
                .get(pos..)
                .ok_or_else(|| ShimError::UpstreamError("truncated chunk trailer".into()))?;
            if trailer == b"\r\n" || trailer.ends_with(b"\r\n\r\n") {
                return Ok(out);
            }
            return Err(ShimError::UpstreamError(
                "missing terminating CRLF in chunked stream".into(),
            ));
        }

        let new_len = out
            .len()
            .checked_add(chunk_len)
            .ok_or_else(|| ShimError::UpstreamError("chunked body overflow".into()))?;
        if new_len > max_body_bytes {
            return Err(ShimError::UpstreamError(
                "chunked response exceeds maximum size".into(),
            ));
        }
        let data_end = pos
            .checked_add(chunk_len)
            .ok_or_else(|| ShimError::UpstreamError("chunk data overflow".into()))?;
        let chunk = input
            .get(pos..data_end)
            .ok_or_else(|| ShimError::UpstreamError("truncated chunk payload".into()))?;
        out.extend_from_slice(chunk);

        let crlf_end = data_end
            .checked_add(2)
            .ok_or_else(|| ShimError::UpstreamError("chunk terminator overflow".into()))?;
        if input.get(data_end..crlf_end) != Some(b"\r\n") {
            return Err(ShimError::UpstreamError(
                "missing CRLF after chunk payload".into(),
            ));
        }
        pos = crlf_end;
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn parses_content_length_and_202_empty_responses() {
        let ok_raw = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 15\r\n\r\n{\"jsonrpc\":\"2\"}";
        let resp = parse_http_response(ok_raw, 1024).expect("parse 200");
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, br#"{"jsonrpc":"2"}"#);

        let accepted_raw = b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\n\r\n";
        let accepted = parse_http_response(accepted_raw, 1024).expect("parse 202");
        assert_eq!(accepted.status, 202);
        assert!(accepted.body.is_empty());
    }

    #[test]
    fn decodes_chunked_response_and_enforces_size_cap() {
        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n7\r\n{\"ok\":1\r\n1\r\n}\r\n0\r\n\r\n";
        let resp = parse_http_response(chunked, 1024).expect("parse chunked");
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, br#"{"ok":1}"#);

        let err = parse_http_response(chunked, 4).unwrap_err();
        assert_eq!(err.machine_code(), "UPSTREAM_ERROR");
    }

    #[test]
    fn rejects_malformed_status_truncated_and_conflicting_content_length() {
        assert!(parse_http_response(b"GARBAGE\r\n\r\n", 1024).is_err());
        assert!(
            parse_http_response(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhi", 1024).is_err()
        );
        assert!(parse_http_response(
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 4\r\n\r\nhi",
            1024
        )
        .is_err());
        assert!(parse_http_response(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nZ\r\nnothex\r\n0\r\n\r\n",
            1024
        )
        .is_err());
        assert!(parse_http_response(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n1\r\na\r\n0\r\n\r\n",
            1024
        )
        .is_err());
        assert!(parse_http_response(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
            1024
        )
        .is_err());
    }

    #[test]
    fn offline_port_returns_app_offline_without_leaking_token() {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).expect("bind");
        let port = listener.local_addr().expect("addr").port();
        drop(listener);

        let secret = "super-secret-bearer-token-value";
        let manifest = SessionManifest {
            port,
            token: secret.into(),
            pid: 1,
            protocol_version: "2025-03-26".into(),
        };
        let transport = LoopbackHttpTransport::new(
            Duration::from_millis(500),
            Duration::from_millis(500),
            1024,
        );
        let err = transport.send(&manifest, b"{}").unwrap_err();
        assert_eq!(err.machine_code(), "APP_OFFLINE");
        let display = err.to_string();
        assert!(!display.contains(secret), "error must not leak token");
    }
}
