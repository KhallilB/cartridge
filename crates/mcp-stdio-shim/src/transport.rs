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
        Self::new(
            DEFAULT_CONNECT_TIMEOUT,
            DEFAULT_READ_TIMEOUT,
            DEFAULT_MAX_RESPONSE_BYTES,
        )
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
        let mut stream = TcpStream::connect_timeout(&addr, self.connect_timeout).map_err(|e| {
            ShimError::AppOffline(format!("connect to {addr} failed: {}", e.kind()))
        })?;
        let _ = stream.set_read_timeout(Some(self.read_timeout));
        let _ = stream.set_write_timeout(Some(self.connect_timeout));
        let head = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\n\
             X-Cartridge-Client: {CLIENT_HEADER_VALUE}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n",
            manifest.port,
            manifest.token,
            body.len()
        );
        stream
            .write_all(head.as_bytes())
            .and_then(|()| stream.write_all(body))
            .and_then(|()| stream.flush())
            .map_err(|e| ShimError::UpstreamError(format!("write failed: {}", e.kind())))?;
        let cap = self
            .max_response_bytes
            .saturating_add(MAX_HEADER_BYTES)
            .saturating_add(1);
        let mut raw = Vec::new();
        stream
            .take(u64::try_from(cap).unwrap_or(u64::MAX))
            .read_to_end(&mut raw)
            .map_err(|e| ShimError::UpstreamError(format!("read failed: {}", e.kind())))?;
        if raw.len() >= cap {
            return Err(ShimError::UpstreamError(
                "response exceeded maximum size".into(),
            ));
        }
        parse_http_response(&raw, self.max_response_bytes)
    }
}

pub fn parse_http_response(
    raw: &[u8],
    max_body_bytes: usize,
) -> Result<TransportResponse, ShimError> {
    let err = |m: &str| ShimError::UpstreamError(m.into());
    let head_end = find_subslice(raw, b"\r\n\r\n").ok_or_else(|| err("incomplete HTTP headers"))?;
    if head_end > MAX_HEADER_BYTES {
        return Err(err("HTTP headers exceed limit"));
    }
    let body_start = head_end
        .checked_add(4)
        .ok_or_else(|| err("header offset overflow"))?;
    let head = std::str::from_utf8(raw.get(..head_end).ok_or_else(|| err("bad header slice"))?)
        .map_err(|_| err("non-UTF-8 HTTP headers"))?;
    let body_slice = raw.get(body_start..).ok_or_else(|| err("bad body slice"))?;

    let mut lines = head.split("\r\n");
    let status = parse_status_code(lines.next().ok_or_else(|| err("missing status line"))?)?;
    let (mut content_len, mut is_chunked) = (None::<usize>, false);
    for line in lines {
        let (k, v) = line
            .split_once(':')
            .ok_or_else(|| err("malformed HTTP header"))?;
        let (k, v) = (k.trim(), v.trim());
        if k.eq_ignore_ascii_case("content-length") {
            let n = v
                .parse::<usize>()
                .map_err(|_| err("invalid Content-Length"))?;
            if content_len.replace(n).is_some() {
                return Err(err("duplicate Content-Length"));
            }
        } else if k.eq_ignore_ascii_case("transfer-encoding") {
            if is_chunked || !v.eq_ignore_ascii_case("chunked") {
                return Err(err("unsupported or duplicate Transfer-Encoding"));
            }
            is_chunked = true;
        }
    }
    if is_chunked && content_len.is_some() {
        return Err(err("conflicting Transfer-Encoding and Content-Length"));
    }
    let body = if is_chunked {
        decode_chunked(body_slice, max_body_bytes)?
    } else if let Some(len) = content_len {
        if len > max_body_bytes || body_slice.len() != len {
            return Err(err("Content-Length mismatch or exceeds limit"));
        }
        body_slice.to_vec()
    } else {
        if body_slice.len() > max_body_bytes {
            return Err(err("response body exceeds limit"));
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
    let code = rest.split_ascii_whitespace().next().unwrap_or("");
    if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ShimError::UpstreamError("invalid HTTP status code".into()));
    }
    code.parse::<u16>()
        .map_err(|_| ShimError::UpstreamError("invalid HTTP status code".into()))
}

fn decode_chunked(input: &[u8], max_body_bytes: usize) -> Result<Vec<u8>, ShimError> {
    let err = |m: &str| ShimError::UpstreamError(m.into());
    let (mut out, mut pos) = (Vec::new(), 0usize);
    loop {
        let rest = input
            .get(pos..)
            .ok_or_else(|| err("truncated chunked stream"))?;
        let end = find_subslice(rest, b"\r\n").ok_or_else(|| err("unterminated chunk size"))?;
        let hex = std::str::from_utf8(rest.get(..end).ok_or_else(|| err("bad chunk size"))?)
            .map_err(|_| err("non-UTF-8 chunk size"))?
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        let len = usize::from_str_radix(hex, 16).map_err(|_| err("invalid hex chunk size"))?;
        pos = pos
            .checked_add(end)
            .and_then(|v| v.checked_add(2))
            .ok_or_else(|| err("overflow"))?;
        if len == 0 {
            let trailer = input.get(pos..).ok_or_else(|| err("truncated trailer"))?;
            if trailer == b"\r\n" || trailer.ends_with(b"\r\n\r\n") {
                return Ok(out);
            }
            return Err(err("missing terminating CRLF in chunked stream"));
        }
        if out
            .len()
            .checked_add(len)
            .is_none_or(|n| n > max_body_bytes)
        {
            return Err(err("chunked response exceeds limit"));
        }
        let data_end = pos.checked_add(len).ok_or_else(|| err("overflow"))?;
        let crlf_end = data_end.checked_add(2).ok_or_else(|| err("overflow"))?;
        out.extend_from_slice(
            input
                .get(pos..data_end)
                .ok_or_else(|| err("truncated chunk"))?,
        );
        if input.get(data_end..crlf_end) != Some(b"\r\n") {
            return Err(err("missing CRLF after chunk"));
        }
        pos = crlf_end;
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}
