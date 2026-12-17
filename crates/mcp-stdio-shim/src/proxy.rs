use std::io::{self, BufRead, Write};

use serde_json::{json, Value};

use crate::error::ShimError;
use crate::manifest::{ManifestLoader, SessionManifest};
use crate::transport::{HttpTransport, TransportResponse};

pub const MAX_FRAME_BYTES: usize = 256 * 1024;

pub struct Proxy<L: ManifestLoader, T: HttpTransport> {
    loader: L,
    transport: T,
    cached_manifest: Option<SessionManifest>,
    max_frame_bytes: usize,
}

impl<L: ManifestLoader, T: HttpTransport> Proxy<L, T> {
    pub fn new(loader: L, transport: T) -> Self {
        Self {
            loader,
            transport,
            cached_manifest: None,
            max_frame_bytes: MAX_FRAME_BYTES,
        }
    }

    pub fn with_max_frame_bytes(mut self, max_frame_bytes: usize) -> Self {
        self.max_frame_bytes = max_frame_bytes;
        self
    }

    pub fn run(&mut self, reader: &mut impl BufRead, writer: &mut impl Write) -> io::Result<()> {
        loop {
            match read_bounded_line(reader, self.max_frame_bytes)? {
                LineRead::Eof => return Ok(()),
                LineRead::Oversized => {
                    let err = ShimError::PayloadTooLarge(format!(
                        "frame exceeds {} bytes",
                        self.max_frame_bytes
                    ));
                    write_json_line(writer, &error_envelope(Value::Null, &err))?;
                }
                LineRead::Line(line) => {
                    let trimmed = trim_ascii_ws(&line);
                    if !trimmed.is_empty() {
                        if let Some(reply) = self.handle_frame(trimmed) {
                            write_json_line(writer, &reply)?;
                        }
                    }
                }
            }
        }
    }

    fn handle_frame(&mut self, frame: &[u8]) -> Option<Value> {
        match self.send_with_reload(frame) {
            Ok(resp) => self.map_response(frame, resp),
            Err(err) => error_reply_for_frame(frame, &err),
        }
    }

    fn send_with_reload(&mut self, frame: &[u8]) -> Result<TransportResponse, ShimError> {
        let current = match &self.cached_manifest {
            Some(m) => m.clone(),
            None => {
                let loaded = self.loader.load()?;
                self.cached_manifest = Some(loaded.clone());
                loaded
            }
        };
        let first = self.transport.send(&current, frame);
        let is_401 = matches!(&first, Ok(r) if r.status == 401);
        if !is_401 && !matches!(&first, Err(ShimError::AppOffline(_))) {
            return first;
        }
        self.cached_manifest = None;
        let reloaded = match self.loader.load() {
            Ok(m) => m,
            Err(e) => {
                return if is_401 {
                    Err(ShimError::AuthFailed)
                } else {
                    Err(e)
                }
            }
        };
        if reloaded == current {
            return if is_401 {
                Err(ShimError::AuthFailed)
            } else {
                first
            };
        }
        self.cached_manifest = Some(reloaded.clone());
        let second = self.transport.send(&reloaded, frame);
        if matches!(&second, Err(ShimError::AppOffline(_)))
            || matches!(&second, Ok(r) if r.status == 401)
        {
            self.cached_manifest = None;
        }
        second
    }

    fn map_response(&mut self, frame: &[u8], resp: TransportResponse) -> Option<Value> {
        match resp.status {
            202 => None,
            200 | 400 => match serde_json::from_slice::<Value>(&resp.body) {
                Ok(v) if matches!(v, Value::Object(_) | Value::Array(_)) => Some(v),
                _ => error_reply_for_frame(
                    frame,
                    &ShimError::UpstreamError(format!("non-JSON-RPC HTTP {}", resp.status)),
                ),
            },
            401 => {
                self.cached_manifest = None;
                error_reply_for_frame(frame, &ShimError::AuthFailed)
            }
            413 => error_reply_for_frame(
                frame,
                &ShimError::PayloadTooLarge("upstream HTTP 413".into()),
            ),
            s => error_reply_for_frame(
                frame,
                &ShimError::UpstreamError(format!("unexpected HTTP {s}")),
            ),
        }
    }
}

enum LineRead {
    Eof,
    Line(Vec<u8>),
    Oversized,
}

fn read_bounded_line(reader: &mut impl BufRead, max_bytes: usize) -> io::Result<LineRead> {
    let (mut out, mut oversized) = (Vec::new(), false);
    loop {
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            return Ok(if oversized {
                LineRead::Oversized
            } else if out.is_empty() {
                LineRead::Eof
            } else {
                LineRead::Line(out)
            });
        }
        if let Some(nl) = buf.iter().position(|&b| b == b'\n') {
            if !oversized {
                let mut chunk = buf.get(..nl).unwrap_or(&[]);
                if chunk.last() == Some(&b'\r') {
                    chunk = chunk.get(..chunk.len().saturating_sub(1)).unwrap_or(&[]);
                } else if chunk.is_empty() && out.last() == Some(&b'\r') {
                    out.pop();
                }
                if out.len().saturating_add(chunk.len()) > max_bytes {
                    oversized = true;
                    out.clear();
                } else {
                    out.extend_from_slice(chunk);
                }
            }
            reader.consume(nl.saturating_add(1));
            return Ok(if oversized {
                LineRead::Oversized
            } else {
                LineRead::Line(out)
            });
        }
        let len = buf.len();
        if !oversized {
            if out.len().saturating_add(len) > max_bytes {
                oversized = true;
                out.clear();
            } else {
                out.extend_from_slice(buf);
            }
        }
        reader.consume(len);
    }
}

fn trim_ascii_ws(b: &[u8]) -> &[u8] {
    let s = b
        .iter()
        .position(|c| !c.is_ascii_whitespace())
        .unwrap_or(b.len());
    let e = b
        .iter()
        .rposition(|c| !c.is_ascii_whitespace())
        .map_or(s, |i| i.saturating_add(1));
    b.get(s..e).unwrap_or(&[])
}

fn write_json_line(writer: &mut impl Write, value: &Value) -> io::Result<()> {
    let line =
        serde_json::to_string(value).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    writer.write_all(line.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()
}

fn norm_id(id: &Value) -> Value {
    if matches!(id, Value::String(_) | Value::Number(_) | Value::Null) {
        id.clone()
    } else {
        Value::Null
    }
}

fn error_reply_for_frame(frame: &[u8], err: &ShimError) -> Option<Value> {
    match serde_json::from_slice::<Value>(frame) {
        Ok(Value::Object(m)) => m.get("id").map(|id| error_envelope(norm_id(id), err)),
        Ok(Value::Array(items)) if !items.is_empty() => {
            let mut replies = Vec::new();
            for item in items {
                let Value::Object(m) = item else {
                    return Some(error_envelope(Value::Null, err));
                };
                if let Some(id) = m.get("id") {
                    replies.push(error_envelope(norm_id(id), err));
                }
            }
            (!replies.is_empty()).then_some(Value::Array(replies))
        }
        _ => Some(error_envelope(Value::Null, err)),
    }
}

fn error_envelope(id: Value, err: &ShimError) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": err.rpc_code(),
            "message": err.to_string(),
            "data": { "code": err.machine_code(), "message": err.to_string() }
        }
    })
}
