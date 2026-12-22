use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::State;

use crate::mcp::connection::{current_connection, home_dir, inspect_claude, inspect_codex};
use crate::mcp::McpServerHandle;

const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CliHealthStatus {
    Ready,
    NeedsMcp,
    NotInstalled,
    PermissionDenied,
    NotExecutable,
}

/// Read-only invocation, permission, and MCP registration status for one allowlisted agent CLI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CliAgentCheck {
    pub id: String,
    pub label: String,
    pub executable: String,
    pub executable_path: Option<String>,
    pub version: Option<String>,
    pub installed: bool,
    pub can_invoke: bool,
    pub mcp_registered: Option<bool>,
    pub status: CliHealthStatus,
    pub detail: String,
    pub recommended_fix: Option<String>,
}

fn candidate_dirs(home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(path_var) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path_var));
    }
    // macOS GUI apps launched from Finder omit Homebrew/user-local bin directories.
    for fixed in ["/opt/homebrew/bin", "/usr/local/bin"] {
        dirs.push(PathBuf::from(fixed));
    }
    if let Some(h) = home {
        dirs.push(h.join(".local/bin"));
        dirs.push(h.join(".npm-global/bin"));
        dirs.push(h.join(".cargo/bin"));
    }
    dirs
}

fn find_executable(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let suffix = std::env::consts::EXE_SUFFIX;
    for dir in dirs {
        let candidate = dir.join(format!("{name}{suffix}"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

const MAX_CAPTURE_BYTES: u64 = 8 * 1024;

fn spawn_pipe_reader<R: Read + Send + 'static>(
    pipe: Option<R>,
) -> std::sync::mpsc::Receiver<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(mut stream) = pipe {
        std::thread::spawn(move || {
            let mut captured = Vec::new();
            let mut chunk = [0u8; 4096];
            // Keep draining after MAX_CAPTURE_BYTES so noisy CLIs don't hit SIGPIPE.
            loop {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let room = (MAX_CAPTURE_BYTES as usize).saturating_sub(captured.len());
                        if room > 0 {
                            captured.extend_from_slice(&chunk[..n.min(room)]);
                        }
                    }
                }
            }
            let _ = tx.send(String::from_utf8_lossy(&captured).into_owned());
        });
    } else {
        let _ = tx.send(String::new());
    }
    rx
}

fn probe_version_blocking(path: &Path) -> Result<String, (CliHealthStatus, String)> {
    let mut child = match Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
            return Err((CliHealthStatus::PermissionDenied, err.to_string()));
        }
        Err(err) => return Err((CliHealthStatus::NotExecutable, err.to_string())),
    };

    // Drain both pipes concurrently so noisy children never deadlock on a full pipe buffer.
    let stdout_rx = spawn_pipe_reader(child.stdout.take());
    let stderr_rx = spawn_pipe_reader(child.stderr.take());

    let deadline = Instant::now() + PROBE_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err((
                    CliHealthStatus::NotExecutable,
                    "Timed out after 2s running --version".into(),
                ));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(err) => return Err((CliHealthStatus::NotExecutable, err.to_string())),
        }
    };

    if !status.success() {
        return Err((
            CliHealthStatus::NotExecutable,
            format!("Exited with status {status}"),
        ));
    }

    // Keep the same deadline while collecting pipes in case a descendant holds them open.
    let remaining = deadline.saturating_duration_since(Instant::now());
    let stdout = stdout_rx.recv_timeout(remaining).map_err(|_| {
        (
            CliHealthStatus::NotExecutable,
            "Timed out after 2s draining --version output".into(),
        )
    })?;
    let remaining = deadline.saturating_duration_since(Instant::now());
    let stderr = stderr_rx.recv_timeout(remaining).unwrap_or_default();

    let first = stdout
        .lines()
        .chain(stderr.lines())
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("ok");
    Ok(first.chars().take(64).collect())
}

async fn probe_version(path: PathBuf) -> Result<String, (CliHealthStatus, String)> {
    tokio::task::spawn_blocking(move || probe_version_blocking(&path))
        .await
        .map_err(|e| {
            (
                CliHealthStatus::NotExecutable,
                format!("Probe join error: {e}"),
            )
        })?
}

pub(crate) fn classify_check(
    id: &str,
    label: &str,
    executable: &str,
    path: Option<PathBuf>,
    version_result: Option<Result<String, (CliHealthStatus, String)>>,
    mcp_registered: Option<bool>,
) -> CliAgentCheck {
    let executable_path = path.as_ref().map(|p| p.to_string_lossy().into_owned());
    let Some(path_str) = executable_path.clone() else {
        return CliAgentCheck {
            id: id.into(),
            label: label.into(),
            executable: executable.into(),
            executable_path: None,
            version: None,
            installed: false,
            can_invoke: false,
            mcp_registered,
            status: CliHealthStatus::NotInstalled,
            detail: format!("`{executable}` not found on PATH."),
            recommended_fix: Some(format!("Install {label}, then click Check again.")),
        };
    };

    match version_result {
        Some(Ok(version)) => match mcp_registered {
            Some(true) => CliAgentCheck {
                id: id.into(),
                label: label.into(),
                executable: executable.into(),
                executable_path: Some(path_str),
                version: Some(version),
                installed: true,
                can_invoke: true,
                mcp_registered: Some(true),
                status: CliHealthStatus::Ready,
                detail: "Ready and registered with Cartridge.".into(),
                recommended_fix: None,
            },
            Some(false) => CliAgentCheck {
                id: id.into(),
                label: label.into(),
                executable: executable.into(),
                executable_path: Some(path_str),
                version: Some(version),
                installed: true,
                can_invoke: true,
                mcp_registered: Some(false),
                status: CliHealthStatus::NeedsMcp,
                detail: "CLI works, but Cartridge is not registered yet.".into(),
                recommended_fix: Some("Click Connect to register Cartridge.".into()),
            },
            None => CliAgentCheck {
                id: id.into(),
                label: label.into(),
                executable: executable.into(),
                executable_path: Some(path_str),
                version: Some(version),
                installed: true,
                can_invoke: true,
                mcp_registered: None,
                status: CliHealthStatus::Ready,
                detail: "CLI works. Uses a session token per launch.".into(),
                recommended_fix: Some("Copy the agy command after restarting Cartridge.".into()),
            },
        },
        Some(Err((CliHealthStatus::PermissionDenied, msg))) => CliAgentCheck {
            id: id.into(),
            label: label.into(),
            executable: executable.into(),
            executable_path: Some(path_str.clone()),
            version: None,
            installed: true,
            can_invoke: false,
            mcp_registered,
            status: CliHealthStatus::PermissionDenied,
            detail: format!("Permission denied: {msg}"),
            recommended_fix: Some(format!(
                "Run `chmod +x \"{path_str}\"` or allow access in System Settings."
            )),
        },
        Some(Err((_, msg))) => CliAgentCheck {
            id: id.into(),
            label: label.into(),
            executable: executable.into(),
            executable_path: Some(path_str),
            version: None,
            installed: true,
            can_invoke: false,
            mcp_registered,
            status: CliHealthStatus::NotExecutable,
            detail: msg,
            recommended_fix: Some(format!(
                "Reinstall {label} or check `{executable} --version` in your terminal."
            )),
        },
        None => CliAgentCheck {
            id: id.into(),
            label: label.into(),
            executable: executable.into(),
            executable_path: Some(path_str),
            version: None,
            installed: true,
            can_invoke: false,
            mcp_registered,
            status: CliHealthStatus::NotExecutable,
            detail: "Could not run --version.".into(),
            recommended_fix: Some(format!(
                "Reinstall {label} or check `{executable} --version` in your terminal."
            )),
        },
    }
}

async fn check_one(
    id: &str,
    label: &str,
    executable: &str,
    dirs: &[PathBuf],
    mcp_registered: Option<bool>,
) -> CliAgentCheck {
    let path = find_executable(executable, dirs);
    let version_result = match path.clone() {
        Some(p) => Some(probe_version(p).await),
        None => None,
    };
    classify_check(id, label, executable, path, version_result, mcp_registered)
}

/// Tauri-only read-only health check for allowlisted user-installed agent CLIs.
#[tauri::command]
pub async fn mcp_check_cli_agents(
    server: State<'_, McpServerHandle>,
) -> Result<Vec<CliAgentCheck>, String> {
    let home = home_dir();
    let dirs = candidate_dirs(home.as_deref());
    let conn = current_connection(&server);

    let claude_reg = home.as_deref().map(|h| inspect_claude(h, &conn).registered);
    let codex_reg = home.as_deref().map(|h| inspect_codex(h, &conn).registered);

    let (claude, codex, agy) = tokio::join!(
        check_one("claude", "Claude Code", "claude", &dirs, claude_reg),
        check_one("codex", "Codex CLI", "codex", &dirs, codex_reg),
        check_one("agy", "agy", "agy", &dirs, None),
    );
    Ok(vec![claude, codex, agy])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_ready_needs_mcp_missing_and_permission_denied() {
        let missing = classify_check("claude", "Claude Code", "claude", None, None, Some(false));
        assert_eq!(missing.status, CliHealthStatus::NotInstalled);
        assert!(missing
            .recommended_fix
            .unwrap()
            .contains("Install Claude Code"));

        let needs_mcp = classify_check(
            "codex",
            "Codex CLI",
            "codex",
            Some(PathBuf::from("/opt/homebrew/bin/codex")),
            Some(Ok("0.42.0".into())),
            Some(false),
        );
        assert_eq!(needs_mcp.status, CliHealthStatus::NeedsMcp);
        assert!(needs_mcp.can_invoke);
        assert!(needs_mcp.recommended_fix.unwrap().contains("Click Connect"));

        let ready = classify_check(
            "claude",
            "Claude Code",
            "claude",
            Some(PathBuf::from("/usr/local/bin/claude")),
            Some(Ok("1.2.3".into())),
            Some(true),
        );
        assert_eq!(ready.status, CliHealthStatus::Ready);
        assert!(ready.recommended_fix.is_none());

        let denied = classify_check(
            "claude",
            "Claude Code",
            "claude",
            Some(PathBuf::from("/usr/local/bin/claude")),
            Some(Err((CliHealthStatus::PermissionDenied, "EACCES".into()))),
            Some(false),
        );
        assert_eq!(denied.status, CliHealthStatus::PermissionDenied);
        assert!(!denied.can_invoke);
        assert!(denied.recommended_fix.unwrap().contains("chmod +x"));
    }

    #[test]
    fn drains_excess_pipe_bytes_without_sigpipe() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        struct CountingReader {
            remaining: usize,
            read_total: Arc<AtomicUsize>,
        }
        impl Read for CountingReader {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let n = self.remaining.min(buf.len());
                buf[..n].fill(b'x');
                self.remaining -= n;
                self.read_total.fetch_add(n, Ordering::SeqCst);
                Ok(n)
            }
        }

        let total = 24 * 1024;
        let read_total = Arc::new(AtomicUsize::new(0));
        let rx = spawn_pipe_reader(Some(CountingReader {
            remaining: total,
            read_total: Arc::clone(&read_total),
        }));
        let captured = rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(captured.len(), MAX_CAPTURE_BYTES as usize);
        assert_eq!(read_total.load(Ordering::SeqCst), total);
    }
}
