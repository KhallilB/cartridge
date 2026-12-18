use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::io::Cursor;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{json, Value};

use mcp_stdio_shim::error::ShimError;
use mcp_stdio_shim::manifest::{
    load_manifest_from_path, resolve_manifest_path, ManifestLoader, SessionManifest,
    MANIFEST_FILENAME,
};
use mcp_stdio_shim::proxy::Proxy;
use mcp_stdio_shim::transport::{
    parse_http_response, HttpTransport, LoopbackHttpTransport, TransportResponse,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "cartridge-shim-unit-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_manifest(path: &Path, content: &str, mode: u32) {
    fs::write(path, content).expect("write manifest");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("chmod");
    }
    #[cfg(not(unix))]
    let _ = mode;
}

#[test]
fn loads_valid_0600_manifest_and_redacts_debug() {
    let dir = TempDir::new("valid");
    let path = dir.0.join(MANIFEST_FILENAME);
    let secret = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    write_manifest(
        &path,
        &format!(
            r#"{{"port":45123,"token":"{secret}","pid":4242,"protocol_version":"2025-03-26"}}"#
        ),
        0o600,
    );
    let loaded = load_manifest_from_path(&path).expect("load valid manifest");
    assert_eq!(loaded.port, 45123);
    assert_eq!(loaded.token, secret);
    let debug = format!("{loaded:?}");
    assert!(!debug.contains(secret));
    assert!(debug.contains("[REDACTED]"));
}

#[test]
fn rejects_missing_corrupt_unknown_zero_port_and_bad_token() {
    let dir = TempDir::new("invalid");
    assert_eq!(
        load_manifest_from_path(&dir.0.join("absent.json"))
            .unwrap_err()
            .machine_code(),
        "APP_OFFLINE"
    );
    for (name, body) in [
        ("corrupt.json", "{not json"),
        (
            "extra.json",
            r#"{"port":1234,"token":"abc","pid":1,"protocol_version":"2025-03-26","extra":true}"#,
        ),
        (
            "zero.json",
            r#"{"port":0,"token":"abc","pid":1,"protocol_version":"2025-03-26"}"#,
        ),
        (
            "crlf.json",
            r#"{"port":1234,"token":"abc\r\nX-Evil: 1","pid":1,"protocol_version":"2025-03-26"}"#,
        ),
        (
            "nonascii.json",
            r#"{"port":1234,"token":"tok-é","pid":1,"protocol_version":"2025-03-26"}"#,
        ),
    ] {
        let p = dir.0.join(name);
        write_manifest(&p, body, 0o600);
        assert_eq!(
            load_manifest_from_path(&p).unwrap_err().machine_code(),
            "MANIFEST_INVALID"
        );
    }
}

#[cfg(unix)]
#[test]
fn rejects_loose_permissions_and_symlinks_on_unix() {
    use std::os::unix::fs::symlink;
    let dir = TempDir::new("unix-sec");
    let loose = dir.0.join("loose.json");
    write_manifest(
        &loose,
        r#"{"port":1234,"token":"secret","pid":1,"protocol_version":"2025-03-26"}"#,
        0o644,
    );
    assert_eq!(
        load_manifest_from_path(&loose).unwrap_err().machine_code(),
        "MANIFEST_INVALID"
    );

    let target = dir.0.join("real.json");
    write_manifest(
        &target,
        r#"{"port":1234,"token":"secret","pid":1,"protocol_version":"2025-03-26"}"#,
        0o600,
    );
    let link = dir.0.join("link.json");
    symlink(&target, &link).expect("symlink");
    assert_eq!(
        load_manifest_from_path(&link).unwrap_err().machine_code(),
        "MANIFEST_INVALID"
    );
}

#[test]
fn resolve_manifest_path_prefers_cli_override() {
    let custom = PathBuf::from("/tmp/custom-cartridge-manifest.json");
    assert_eq!(
        resolve_manifest_path(Some(&custom)).expect("resolve"),
        custom
    );
}

#[test]
fn http_parser_handles_content_length_202_chunked_and_rejects_malformed() {
    let ok = parse_http_response(
        b"HTTP/1.1 200 OK\r\nContent-Length: 15\r\n\r\n{\"jsonrpc\":\"2\"}",
        1024,
    )
    .expect("200");
    assert_eq!(
        (ok.status, ok.body.as_slice()),
        (200, br#"{"jsonrpc":"2"}"#.as_slice())
    );

    let acc = parse_http_response(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\n\r\n", 1024)
        .expect("202");
    assert_eq!(acc.status, 202);
    assert!(acc.body.is_empty());

    let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n7\r\n{\"ok\":1\r\n1\r\n}\r\n0\r\n\r\n";
    assert_eq!(
        parse_http_response(chunked, 1024).expect("chunked").body,
        br#"{"ok":1}"#
    );
    assert!(parse_http_response(chunked, 4).is_err());

    for bad in [
        &b"GARBAGE\r\n\r\n"[..],
        b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhi",
        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 4\r\n\r\nhi",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nZ\r\nnothex\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n1\r\na\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
    ] {
        assert!(parse_http_response(bad, 1024).is_err());
    }
}

#[test]
fn offline_port_returns_app_offline_without_leaking_token() {
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).expect("bind");
    // A dropped listener can live on in a concurrently spawned child, so use a port that never listens.
    let held = TcpStream::connect(listener.local_addr().expect("addr")).expect("connect");
    let port = held.local_addr().expect("addr").port();
    let secret = "super-secret-bearer-token-value";
    let m = SessionManifest {
        port,
        token: secret.into(),
        pid: 1,
        protocol_version: "2025-03-26".into(),
    };
    let t =
        LoopbackHttpTransport::new(Duration::from_millis(500), Duration::from_millis(500), 1024);
    let err = t.send(&m, b"{}").unwrap_err();
    assert_eq!(err.machine_code(), "APP_OFFLINE", "{err:?}");
    assert!(!err.to_string().contains(secret));
}

struct MockLoader(RefCell<VecDeque<Result<SessionManifest, ShimError>>>);
impl ManifestLoader for MockLoader {
    fn load(&self) -> Result<SessionManifest, ShimError> {
        self.0
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| Err(ShimError::ManifestMissing("none".into())))
    }
}

struct MockTransport(RefCell<VecDeque<Result<TransportResponse, ShimError>>>);
impl HttpTransport for MockTransport {
    fn send(&self, _: &SessionManifest, _: &[u8]) -> Result<TransportResponse, ShimError> {
        self.0
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| Err(ShimError::AppOffline("none".into())))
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
fn proxy_handles_batches_202_reload_errors_and_edge_cases() {
    let loader = MockLoader(RefCell::new(VecDeque::from([
        Ok(manifest(4000, "stale-secret")),
        Ok(manifest(4001, "fresh-secret")),
        Ok(manifest(4002, "restarted-secret")),
    ])));
    let transport = MockTransport(RefCell::new(VecDeque::from([
        Ok(TransportResponse {
            status: 401,
            body: br#"{"error":"unauthorized"}"#.to_vec(),
        }),
        Ok(TransportResponse {
            status: 200,
            body: br#"{"jsonrpc":"2.0","id":1,"result":{"ok":true}}"#.to_vec(),
        }),
        Ok(TransportResponse {
            status: 202,
            body: Vec::new(),
        }),
        Err(ShimError::AppOffline("refused".into())),
        Ok(TransportResponse {
            status: 200,
            body: br#"[{"jsonrpc":"2.0","id":2,"result":{}}]"#.to_vec(),
        }),
        Ok(TransportResponse {
            status: 200,
            body: b"42".to_vec(),
        }),
    ])));
    let huge = format!("{}\n", "x".repeat(200));
    let input = format!(
        "{}{}{}{}{}",
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\r\n",
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
        "[{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}]\n",
        huge,
        "{\"jsonrpc\":\"2.0\",\"id\":{},\"method\":\"x\"}\n",
    );
    let mut out = Vec::new();
    Proxy::new(loader, transport)
        .with_max_frame_bytes(128)
        .run(&mut Cursor::new(input.as_bytes()), &mut out)
        .expect("run");

    let text = String::from_utf8(out).expect("utf8");
    assert!(!text.contains("stale-secret") && !text.contains("fresh-secret"));
    let lines: Vec<Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).expect("json"))
        .collect();
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0]["id"], json!(1));
    assert_eq!(lines[1][0]["id"], json!(2));
    assert_eq!(
        lines[2]["error"]["data"]["code"],
        json!("PAYLOAD_TOO_LARGE")
    );
    assert_eq!(lines[3]["id"], Value::Null);
    assert_eq!(lines[3]["error"]["data"]["code"], json!("UPSTREAM_ERROR"));
}

#[test]
fn cli_supports_version_and_rejects_unknown_flags() {
    let ver = Command::new(env!("CARGO_BIN_EXE_mcp-stdio-shim"))
        .arg("--version")
        .output()
        .expect("run");
    assert!(ver.status.success());
    assert!(String::from_utf8_lossy(&ver.stdout).contains("mcp-stdio-shim "));

    let bad = Command::new(env!("CARGO_BIN_EXE_mcp-stdio-shim"))
        .arg("--bogus")
        .output()
        .expect("run");
    assert!(!bad.status.success());
}
