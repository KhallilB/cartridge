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
                ReadLineOutcome::Eof => return Ok(()),
                ReadLineOutcome::Oversized => {
                    let err = ShimError::PayloadTooLarge(format!(
                        "frame exceeds {} bytes",
                        self.max_frame_bytes
                    ));
                    write_json_line(writer, &error_envelope(Value::Null, &err))?;
                }
                ReadLineOutcome::Line(line) => {
                    let trimmed = trim_ascii_whitespace(&line);
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Some(reply) = self.handle_frame(trimmed) {
                        write_json_line(writer, &reply)?;
                    }
                }
            }
        }
    }

    fn handle_frame(&mut self, frame: &[u8]) -> Option<Value> {
        let result = self.send_with_reload(frame);
        match result {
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
        let should_reload = matches!(&first, Err(ShimError::AppOffline(_)))
            || matches!(&first, Ok(resp) if resp.status == 401);
        if !should_reload {
            return first;
        }

        self.cached_manifest = None;
        let reloaded = match self.loader.load() {
            Ok(m) => m,
            Err(reload_err) => {
                return if matches!(&first, Ok(resp) if resp.status == 401) {
                    Err(ShimError::AuthFailed)
                } else {
                    Err(reload_err)
                };
            }
        };
        if reloaded == current {
            return match first {
                Ok(resp) if resp.status == 401 => Err(ShimError::AuthFailed),
                other => other,
            };
        }

        self.cached_manifest = Some(reloaded.clone());
        let second = self.transport.send(&reloaded, frame);
        if matches!(&second, Err(ShimError::AppOffline(_)))
            || matches!(&second, Ok(resp) if resp.status == 401)
        {
            self.cached_manifest = None;
        }
        second
    }

    fn map_response(&mut self, frame: &[u8], resp: TransportResponse) -> Option<Value> {
        match resp.status {
            202 => None,
            200 => match serde_json::from_slice::<Value>(&resp.body) {
                Ok(val) if matches!(val, Value::Object(_) | Value::Array(_)) => Some(val),
                _ => error_reply_for_frame(
                    frame,
                    &ShimError::UpstreamError("upstream returned non-JSON-RPC 200 body".into()),
                ),
            },
            400 => match serde_json::from_slice::<Value>(&resp.body) {
                Ok(val) if matches!(val, Value::Object(_) | Value::Array(_)) => Some(val),
                _ => error_reply_for_frame(
                    frame,
                    &ShimError::UpstreamError("upstream rejected request with HTTP 400".into()),
                ),
            },
            401 => {
                self.cached_manifest = None;
                error_reply_for_frame(frame, &ShimError::AuthFailed)
            }
            413 => error_reply_for_frame(
                frame,
                &ShimError::PayloadTooLarge("upstream rejected request with HTTP 413".into()),
            ),
            status => error_reply_for_frame(
                frame,
                &ShimError::UpstreamError(format!("unexpected HTTP status {status}")),
            ),
        }
    }
}

enum ReadLineOutcome {
    Eof,
    Line(Vec<u8>),
    Oversized,
}

fn read_bounded_line(reader: &mut impl BufRead, max_bytes: usize) -> io::Result<ReadLineOutcome> {
    let mut out = Vec::new();
    let mut oversized = false;
    loop {
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            return Ok(if oversized {
                ReadLineOutcome::Oversized
            } else if out.is_empty() {
                ReadLineOutcome::Eof
            } else {
                ReadLineOutcome::Line(out)
            });
        }
        if let Some(nl_pos) = buf.iter().position(|&b| b == b'\n') {
            if !oversized {
                let mut chunk = buf.get(..nl_pos).unwrap_or(&[]);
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
            reader.consume(nl_pos.saturating_add(1));
            return Ok(if oversized {
                ReadLineOutcome::Oversized
            } else {
                ReadLineOutcome::Line(out)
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

fn trim_ascii_whitespace(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map_or(start, |i| i.saturating_add(1));
    bytes.get(start..end).unwrap_or(&[])
}

fn write_json_line(writer: &mut impl Write, value: &Value) -> io::Result<()> {
    let line = serde_json::to_string(value)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    writer.write_all(line.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()
}

fn normalize_rpc_id(id: &Value) -> Value {
    if matches!(id, Value::String(_) | Value::Number(_) | Value::Null) {
        id.clone()
    } else {
        Value::Null
    }
}

fn error_reply_for_frame(frame: &[u8], err: &ShimError) -> Option<Value> {
    match serde_json::from_slice::<Value>(frame) {
        Ok(Value::Object(map)) => map
            .get("id")
            .map(|id| error_envelope(normalize_rpc_id(id), err)),
        Ok(Value::Array(items)) if !items.is_empty() => {
            let mut all_objects = true;
            let mut replies = Vec::new();
            for item in items {
                match item {
                    Value::Object(map) => {
                        if let Some(id) = map.get("id") {
                            replies.push(error_envelope(normalize_rpc_id(id), err));
                        }
                    }
                    _ => {
                        all_objects = false;
                        break;
                    }
                }
            }
            if !all_objects {
                Some(error_envelope(Value::Null, err))
            } else if replies.is_empty() {
                None
            } else {
                Some(Value::Array(replies))
            }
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
            "data": {
                "code": err.machine_code(),
                "message": err.to_string(),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::io::Cursor;

    use serde_json::{json, Value};

    use super::*;
    use crate::error::ShimError;
    use crate::transport::TransportResponse;

    struct MockLoader {
        results: RefCell<VecDeque<Result<SessionManifest, ShimError>>>,
        calls: RefCell<usize>,
    }

    impl MockLoader {
        fn new(results: Vec<Result<SessionManifest, ShimError>>) -> Self {
            Self {
                results: RefCell::new(results.into()),
                calls: RefCell::new(0),
            }
        }
    }

    impl ManifestLoader for MockLoader {
        fn load(&self) -> Result<SessionManifest, ShimError> {
            *self.calls.borrow_mut() += 1;
            self.results
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| Err(ShimError::ManifestMissing("no manifest".into())))
        }
    }

    struct MockTransport {
        responses: RefCell<VecDeque<Result<TransportResponse, ShimError>>>,
        seen_tokens: RefCell<Vec<String>>,
    }

    impl MockTransport {
        fn new(responses: Vec<Result<TransportResponse, ShimError>>) -> Self {
            Self {
                responses: RefCell::new(responses.into()),
                seen_tokens: RefCell::new(Vec::new()),
            }
        }
    }

    impl HttpTransport for MockTransport {
        fn send(
            &self,
            manifest: &SessionManifest,
            _body: &[u8],
        ) -> Result<TransportResponse, ShimError> {
            self.seen_tokens.borrow_mut().push(manifest.token.clone());
            self.responses
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| Err(ShimError::AppOffline("no mock response".into())))
        }
    }

    fn manifest(port: u16, token: &str) -> SessionManifest {
        SessionManifest {
            port,
            token: token.into(),
            pid: 100,
            protocol_version: "2025-03-26".into(),
        }
    }

    #[test]
    fn proxies_requests_suppresses_202_and_roundtrips_batches() {
        let loader = MockLoader::new(vec![Ok(manifest(4000, "tok-1"))]);
        let transport = MockTransport::new(vec![
            Ok(TransportResponse {
                status: 200,
                body: br#"{"jsonrpc":"2.0","id":1,"result":{"ok":true}}"#.to_vec(),
            }),
            Ok(TransportResponse {
                status: 202,
                body: Vec::new(),
            }),
            Ok(TransportResponse {
                status: 200,
                body: br#"[{"jsonrpc":"2.0","id":2,"result":{"a":1}},{"jsonrpc":"2.0","id":3,"result":{"b":2}}]"#.to_vec(),
            }),
        ]);

        let input = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
            "[{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"},{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}]\n",
        );
        let mut reader = Cursor::new(input.as_bytes());
        let mut out = Vec::new();

        let mut proxy = Proxy::new(loader, transport);
        proxy.run(&mut reader, &mut out).expect("run proxy");

        let text = String::from_utf8(out).expect("utf8 stdout");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "202 notification must produce zero stdout");
        let first: Value = serde_json::from_str(lines[0]).expect("line 0 json");
        assert_eq!(first["id"], json!(1));
        let batch: Value = serde_json::from_str(lines[1]).expect("line 1 batch json");
        assert_eq!(batch.as_array().map(Vec::len), Some(2));
    }

    #[test]
    fn reloads_manifest_once_on_401_and_succeeds_with_fresh_token() {
        let loader = MockLoader::new(vec![
            Ok(manifest(4000, "stale-secret-token")),
            Ok(manifest(4001, "fresh-secret-token")),
        ]);
        let transport = MockTransport::new(vec![
            Ok(TransportResponse {
                status: 401,
                body: br#"{"error":"unauthorized"}"#.to_vec(),
            }),
            Ok(TransportResponse {
                status: 200,
                body: br#"{"jsonrpc":"2.0","id":"r1","result":{"ok":true}}"#.to_vec(),
            }),
        ]);

        let input = "{\"jsonrpc\":\"2.0\",\"id\":\"r1\",\"method\":\"tools/list\"}\n";
        let mut reader = Cursor::new(input.as_bytes());
        let mut out = Vec::new();

        let mut proxy = Proxy::new(loader, transport);
        proxy.run(&mut reader, &mut out).expect("run proxy");

        let text = String::from_utf8(out).expect("utf8");
        let resp: Value = serde_json::from_str(text.trim()).expect("json");
        assert_eq!(resp["id"], json!("r1"));
        assert_eq!(resp["result"]["ok"], json!(true));
        assert!(!text.contains("stale-secret-token"));
        assert!(!text.contains("fresh-secret-token"));
    }

    #[test]
    fn reloads_manifest_once_on_connection_refused_after_restart() {
        let loader = MockLoader::new(vec![
            Ok(manifest(4000, "old-tok")),
            Ok(manifest(4002, "new-tok")),
        ]);
        let transport = MockTransport::new(vec![
            Err(ShimError::AppOffline("connection refused".into())),
            Ok(TransportResponse {
                status: 200,
                body: br#"{"jsonrpc":"2.0","id":9,"result":{"restarted":true}}"#.to_vec(),
            }),
        ]);

        let input = "{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"tools/list\"}\n";
        let mut reader = Cursor::new(input.as_bytes());
        let mut out = Vec::new();

        let mut proxy = Proxy::new(loader, transport);
        proxy.run(&mut reader, &mut out).expect("run proxy");

        let resp: Value = serde_json::from_slice(&out).expect("json");
        assert_eq!(resp["id"], json!(9));
        assert_eq!(resp["result"]["restarted"], json!(true));
    }

    #[test]
    fn emits_structured_errors_for_offline_auth_failed_and_oversized_frames() {
        let loader = MockLoader::new(vec![
            Err(ShimError::ManifestMissing("absent".into())),
            Ok(manifest(4000, "bad-token-xyz")),
            Ok(manifest(4000, "bad-token-xyz")),
            Ok(manifest(4000, "good-token")),
        ]);
        let transport = MockTransport::new(vec![
            Ok(TransportResponse {
                status: 401,
                body: br#"{"error":"unauthorized"}"#.to_vec(),
            }),
            Ok(TransportResponse {
                status: 200,
                body: br#"{"jsonrpc":"2.0","id":10,"result":{"after_oversized":true}}"#.to_vec(),
            }),
        ]);

        let huge = format!("{}\n", "x".repeat(200));
        let input = format!(
            "{}{}{}{}",
            "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/list\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"tools/list\"}\n",
            huge,
            "{\"jsonrpc\":\"2.0\",\"id\":10,\"method\":\"tools/list\"}\n",
        );
        let mut reader = Cursor::new(input.as_bytes());
        let mut out = Vec::new();

        let mut proxy = Proxy::new(loader, transport).with_max_frame_bytes(128);
        proxy.run(&mut reader, &mut out).expect("run proxy");

        let text = String::from_utf8(out).expect("utf8");
        assert!(
            !text.contains("bad-token-xyz"),
            "stdout must never leak token"
        );
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).expect("valid json line"))
            .collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0]["id"], json!(7));
        assert_eq!(lines[0]["error"]["data"]["code"], json!("APP_OFFLINE"));
        assert_eq!(lines[1]["id"], json!(8));
        assert_eq!(lines[1]["error"]["data"]["code"], json!("AUTH_FAILED"));
        assert_eq!(lines[2]["id"], Value::Null);
        assert_eq!(
            lines[2]["error"]["data"]["code"],
            json!("PAYLOAD_TOO_LARGE")
        );
        assert_eq!(lines[3]["id"], json!(10));
        assert_eq!(lines[3]["result"]["after_oversized"], json!(true));
    }

    #[test]
    fn handles_exact_size_crlf_invalid_id_and_non_object_200_body() {
        let exact_req = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        let loader = MockLoader::new(vec![Ok(manifest(4000, "tok"))]);
        let transport = MockTransport::new(vec![
            Ok(TransportResponse {
                status: 200,
                body: br#"{"jsonrpc":"2.0","id":1,"result":{}}"#.to_vec(),
            }),
            Ok(TransportResponse {
                status: 200,
                body: b"42".to_vec(),
            }),
        ]);
        let input =
            format!("{exact_req}\r\n{{\"jsonrpc\":\"2.0\",\"id\":{{}},\"method\":\"x\"}}\n");
        let mut reader = Cursor::new(input.as_bytes());
        let mut out = Vec::new();

        let mut proxy = Proxy::new(loader, transport).with_max_frame_bytes(exact_req.len());
        proxy.run(&mut reader, &mut out).expect("run proxy");

        let lines: Vec<Value> = String::from_utf8(out)
            .expect("utf8")
            .lines()
            .map(|l| serde_json::from_str(l).expect("json"))
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["id"], json!(1));
        assert_eq!(lines[1]["id"], Value::Null);
        assert_eq!(lines[1]["error"]["data"]["code"], json!("UPSTREAM_ERROR"));
    }
}
