use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::json;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};
use tokio_util::sync::CancellationToken;

use crate::emulator::service::{EmulatorService, RomImage};
use crate::persistence::blobs::{replace_file, sha256_hex};
use crate::runtime::project::MAX_ROM_BYTES;
use crate::runtime::registry::{
    parse, require_non_empty, to_json, CallerKind, CommandMeta, CommandRegistry, RiskLevel,
    RuntimeError,
};
use crate::sdk::{
    AuthoringDiagnostic, BuildProfile, CapabilityDescriptor, CapabilityKind, DiagnosticSeverity,
    FilePatch, PlatformAdapter, WorkspaceBuildResult,
};

const MAX_OUTPUT_BYTES: usize = 1024 * 1024;
const PIPE_DRAIN_AFTER_KILL: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceWorkspaceError {
    InvalidWorkspaceRoot(String),
    PathEscape {
        rel_path: String,
        reason: String,
    },
    HashMismatch {
        rel_path: String,
        expected: String,
        actual: Option<String>,
    },
    DuplicatePatchPath(String),
    InvalidBuildProfile(String),
    Io(String),
}

impl fmt::Display for SourceWorkspaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidWorkspaceRoot(m) => write!(f, "invalid workspace root: {m}"),
            Self::PathEscape { rel_path, reason } => {
                write!(f, "path '{rel_path}' escapes workspace root: {reason}")
            }
            Self::HashMismatch {
                rel_path,
                expected,
                actual,
            } => write!(
                f,
                "sha256 mismatch for '{rel_path}': expected {expected}, observed {}",
                actual.as_deref().unwrap_or("<missing>")
            ),
            Self::DuplicatePatchPath(p) => write!(f, "duplicate patch target '{p}'"),
            Self::InvalidBuildProfile(m) => write!(f, "invalid build profile: {m}"),
            Self::Io(m) => write!(f, "workspace I/O error: {m}"),
        }
    }
}

impl std::error::Error for SourceWorkspaceError {}

/// Canonicalized path proven to remain inside `canonical_root`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfinedPath {
    canonical_root: PathBuf,
    full_path: PathBuf,
    rel_path: String,
}

impl ConfinedPath {
    pub fn canonical_root(&self) -> &Path {
        &self.canonical_root
    }

    pub fn full_path(&self) -> &Path {
        &self.full_path
    }

    pub fn rel_path(&self) -> &str {
        &self.rel_path
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedFilePatch {
    pub rel_path: String,
    pub sha256: String,
    pub size: usize,
}

#[derive(Debug, Clone)]
struct RegisteredWorkspace {
    root: PathBuf,
    approved_profiles: BTreeMap<String, BuildProfile>,
}

/// Locally approved source workspaces and build profiles, indexed by `project_id`.
#[derive(Clone, Default)]
pub struct SourceWorkspaceRegistry {
    inner: Arc<RwLock<BTreeMap<String, RegisteredWorkspace>>>,
}

impl SourceWorkspaceRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_workspace(
        &self,
        project_id: impl Into<String>,
        workspace_root: PathBuf,
        approved_profiles: Vec<BuildProfile>,
    ) -> Result<(), SourceWorkspaceError> {
        let project_id = project_id.into();
        if project_id.trim().is_empty() {
            return Err(SourceWorkspaceError::InvalidWorkspaceRoot(
                "project_id can't be empty".into(),
            ));
        }
        let canonical_root = canonicalize_workspace_root(&workspace_root)?;
        let mut profiles = BTreeMap::new();
        for profile in approved_profiles {
            validate_build_profile(&canonical_root, &profile)?;
            profiles.insert(profile.id.clone(), profile);
        }
        let mut guard = self
            .inner
            .write()
            .map_err(|_| SourceWorkspaceError::Io("workspace registry lock poisoned".into()))?;
        guard.insert(
            project_id,
            RegisteredWorkspace {
                root: canonical_root,
                approved_profiles: profiles,
            },
        );
        Ok(())
    }

    pub fn approve_profile(
        &self,
        project_id: &str,
        profile: BuildProfile,
    ) -> Result<(), SourceWorkspaceError> {
        let mut guard = self
            .inner
            .write()
            .map_err(|_| SourceWorkspaceError::Io("workspace registry lock poisoned".into()))?;
        let ws = guard.get_mut(project_id).ok_or_else(|| {
            SourceWorkspaceError::InvalidWorkspaceRoot(format!(
                "no source workspace registered for '{project_id}'"
            ))
        })?;
        validate_build_profile(&ws.root, &profile)?;
        ws.approved_profiles.insert(profile.id.clone(), profile);
        Ok(())
    }

    pub fn approved_profile(
        &self,
        project_id: &str,
        profile_id: &str,
    ) -> Option<(PathBuf, BuildProfile)> {
        let guard = self.inner.read().ok()?;
        let ws = guard.get(project_id)?;
        let profile = ws.approved_profiles.get(profile_id)?.clone();
        Some((ws.root.clone(), profile))
    }
}

fn canonicalize_workspace_root(workspace_root: &Path) -> Result<PathBuf, SourceWorkspaceError> {
    let canonical = fs::canonicalize(workspace_root).map_err(|e| {
        SourceWorkspaceError::InvalidWorkspaceRoot(format!("{}: {e}", workspace_root.display()))
    })?;
    if !canonical.is_dir() {
        return Err(SourceWorkspaceError::InvalidWorkspaceRoot(format!(
            "{} is not a directory",
            canonical.display()
        )));
    }
    Ok(canonical)
}

fn validate_build_profile(
    canonical_root: &Path,
    profile: &BuildProfile,
) -> Result<(), SourceWorkspaceError> {
    if profile.id.trim().is_empty() {
        return Err(SourceWorkspaceError::InvalidBuildProfile(
            "profile id can't be empty".into(),
        ));
    }
    if profile.command.trim().is_empty() {
        return Err(SourceWorkspaceError::InvalidBuildProfile(
            "build command can't be empty".into(),
        ));
    }
    if profile.timeout_secs == 0 {
        return Err(SourceWorkspaceError::InvalidBuildProfile(
            "timeout_secs must be greater than 0".into(),
        ));
    }
    resolve_confined_path(canonical_root, &profile.artifact_rel_path)?;
    Ok(())
}

/// Resolves `rel_path` strictly inside `workspace_root`, rejecting traversal, absolute paths,
/// and symlinks (including dangling symlinks) that escape the canonical root.
pub fn resolve_confined_path(
    workspace_root: &Path,
    rel_path: &str,
) -> Result<ConfinedPath, SourceWorkspaceError> {
    let canonical_root = canonicalize_workspace_root(workspace_root)?;
    if rel_path.trim().is_empty() || rel_path.contains('\0') {
        return Err(SourceWorkspaceError::PathEscape {
            rel_path: rel_path.to_string(),
            reason: "path is empty or contains NUL".into(),
        });
    }
    if rel_path.starts_with('/') || rel_path.starts_with('\\') || Path::new(rel_path).is_absolute()
    {
        return Err(SourceWorkspaceError::PathEscape {
            rel_path: rel_path.to_string(),
            reason: "absolute paths are not allowed".into(),
        });
    }

    let mut segments = Vec::new();
    for comp in Path::new(rel_path).components() {
        match comp {
            Component::Normal(seg) => segments.push(seg.to_os_string()),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(SourceWorkspaceError::PathEscape {
                    rel_path: rel_path.to_string(),
                    reason: "path traversal is not allowed".into(),
                });
            }
        }
    }
    if segments.is_empty() {
        return Err(SourceWorkspaceError::PathEscape {
            rel_path: rel_path.to_string(),
            reason: "path has no target component".into(),
        });
    }

    let mut current = canonical_root.clone();
    for (idx, seg) in segments.iter().enumerate() {
        let next = current.join(seg);
        match fs::symlink_metadata(&next) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    let resolved =
                        fs::canonicalize(&next).map_err(|_| SourceWorkspaceError::PathEscape {
                            rel_path: rel_path.to_string(),
                            reason: "dangling symlink is not allowed".into(),
                        })?;
                    if !resolved.starts_with(&canonical_root) {
                        return Err(SourceWorkspaceError::PathEscape {
                            rel_path: rel_path.to_string(),
                            reason: "symlink target escapes workspace root".into(),
                        });
                    }
                    current = resolved;
                } else {
                    current = next;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                current = next;
                for rest in &segments[idx + 1..] {
                    current.push(rest);
                }
                break;
            }
            Err(e) => return Err(SourceWorkspaceError::Io(e.to_string())),
        }
    }

    if !current.starts_with(&canonical_root) {
        return Err(SourceWorkspaceError::PathEscape {
            rel_path: rel_path.to_string(),
            reason: "resolved path escapes workspace root".into(),
        });
    }

    Ok(ConfinedPath {
        canonical_root,
        full_path: current,
        rel_path: rel_path.to_string(),
    })
}

/// Validates all `FilePatch` entries first (confinement + `expected_sha256`), then writes atomically.
pub fn apply_file_patches(
    workspace_root: &Path,
    patches: &[FilePatch],
) -> Result<Vec<AppliedFilePatch>, SourceWorkspaceError> {
    let mut seen = BTreeSet::new();
    let mut validated = Vec::with_capacity(patches.len());

    for patch in patches {
        let confined = resolve_confined_path(workspace_root, &patch.rel_path)?;
        if !seen.insert(confined.full_path.clone()) {
            return Err(SourceWorkspaceError::DuplicatePatchPath(
                patch.rel_path.clone(),
            ));
        }
        if let Some(expected) = &patch.expected_sha256 {
            match fs::read(&confined.full_path) {
                Ok(existing) => {
                    let actual = sha256_hex(&existing);
                    if !actual.eq_ignore_ascii_case(expected) {
                        return Err(SourceWorkspaceError::HashMismatch {
                            rel_path: patch.rel_path.clone(),
                            expected: expected.clone(),
                            actual: Some(actual),
                        });
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    return Err(SourceWorkspaceError::HashMismatch {
                        rel_path: patch.rel_path.clone(),
                        expected: expected.clone(),
                        actual: None,
                    });
                }
                Err(e) => return Err(SourceWorkspaceError::Io(e.to_string())),
            }
        }
        validated.push((confined, patch));
    }

    let mut applied = Vec::with_capacity(validated.len());
    for (confined, patch) in validated {
        let parent = confined.full_path.parent().ok_or_else(|| {
            SourceWorkspaceError::Io(format!("no parent directory for '{}'", patch.rel_path))
        })?;
        let file_name = confined
            .full_path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| {
                SourceWorkspaceError::Io(format!("invalid file name for '{}'", patch.rel_path))
            })?;
        fs::create_dir_all(parent).map_err(|e| SourceWorkspaceError::Io(e.to_string()))?;
        let canonical_parent =
            fs::canonicalize(parent).map_err(|e| SourceWorkspaceError::Io(e.to_string()))?;
        if !canonical_parent.starts_with(&confined.canonical_root) {
            return Err(SourceWorkspaceError::PathEscape {
                rel_path: patch.rel_path.clone(),
                reason: "parent directory escapes workspace root".into(),
            });
        }
        replace_file(&canonical_parent, file_name, &patch.content)
            .map_err(|e| SourceWorkspaceError::Io(e.to_string()))?;
        applied.push(AppliedFilePatch {
            rel_path: patch.rel_path.clone(),
            sha256: sha256_hex(&patch.content),
            size: patch.content.len(),
        });
    }
    Ok(applied)
}

/// Parses compiler `file:line:col: severity: message` and `file:line: severity: message` stderr lines.
pub fn parse_compiler_diagnostics(stderr: &str) -> Vec<AuthoringDiagnostic> {
    let mut diagnostics = Vec::new();
    for raw_line in stderr.lines() {
        let line = raw_line.trim();
        if let Some(diag) = parse_compiler_line(line) {
            diagnostics.push(diag);
        }
    }
    diagnostics
}

fn parse_compiler_line(line: &str) -> Option<AuthoringDiagnostic> {
    const MARKERS: [(&str, &str, DiagnosticSeverity); 4] = [
        (
            ": fatal error:",
            "COMPILER_ERROR",
            DiagnosticSeverity::Error,
        ),
        (": error:", "COMPILER_ERROR", DiagnosticSeverity::Error),
        (
            ": warning:",
            "COMPILER_WARNING",
            DiagnosticSeverity::Warning,
        ),
        (": note:", "COMPILER_NOTE", DiagnosticSeverity::Info),
    ];

    let (idx, marker, code, severity) = MARKERS
        .iter()
        .filter_map(|&(m, code, sev)| line.find(m).map(|idx| (idx, m, code, sev)))
        .min_by_key(|(idx, _, _, _)| *idx)?;

    let loc = &line[..idx];
    let message = line[idx + marker.len()..].trim();
    if message.is_empty() {
        return None;
    }

    let (file, line_no, col_no) = parse_file_location(loc)?;
    let mut constraints = BTreeMap::new();
    constraints.insert("line".into(), line_no.to_string());
    let field_path = match col_no {
        Some(col) => {
            constraints.insert("column".into(), col.to_string());
            format!("{line_no}:{col}")
        }
        None => line_no.to_string(),
    };

    Some(AuthoringDiagnostic {
        code: code.to_string(),
        severity,
        resource_ref: Some(file.to_string()),
        field_path: Some(field_path),
        message: message.to_string(),
        constraints,
        suggested_fix: None,
    })
}

fn parse_file_location(loc: &str) -> Option<(&str, u32, Option<u32>)> {
    let (prefix, last) = loc.rsplit_once(':')?;
    let last_num: u32 = last.trim().parse().ok()?;
    if let Some((file, prev)) = prefix.rsplit_once(':') {
        if let Ok(line_num) = prev.trim().parse::<u32>() {
            let file = file.trim();
            if !file.is_empty() {
                return Some((file, line_num, Some(last_num)));
            }
        }
    }
    let file = prefix.trim();
    (!file.is_empty()).then_some((file, last_num, None))
}

/// Checks whether the build profile's local command is available, failing closed with a diagnostic.
pub fn probe_build_profile_capability(
    profile: &BuildProfile,
) -> (CapabilityDescriptor, Option<AuthoringDiagnostic>) {
    if is_command_available(&profile.command) {
        return (
            CapabilityDescriptor {
                kind: CapabilityKind::SourceBuild,
                available: true,
                reason: None,
            },
            None,
        );
    }
    let reason = format!(
        "build command '{}' for profile '{}' was not found on this machine",
        profile.command, profile.id
    );
    let diag = missing_toolchain_diagnostic(&profile.id, &profile.command);
    (
        CapabilityDescriptor {
            kind: CapabilityKind::SourceBuild,
            available: false,
            reason: Some(reason),
        },
        Some(diag),
    )
}

fn missing_toolchain_diagnostic(profile_id: &str, command: &str) -> AuthoringDiagnostic {
    let mut constraints = BTreeMap::new();
    constraints.insert("command".into(), command.to_string());
    AuthoringDiagnostic {
        code: "MISSING_TOOLCHAIN".into(),
        severity: DiagnosticSeverity::Error,
        resource_ref: Some(profile_id.to_string()),
        field_path: None,
        message: format!("required build command '{command}' is not installed or not on PATH"),
        constraints,
        suggested_fix: Some(
            "Install the workspace's local GBA build toolchain and ensure the command is on PATH."
                .into(),
        ),
    }
}

fn is_command_available(command: &str) -> bool {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return false;
    }
    let path = Path::new(trimmed);
    if path.components().count() > 1 {
        return is_executable_file(path);
    }
    let Some(path_var) = env::var_os("PATH") else {
        return false;
    };
    env::split_paths(&path_var).any(|dir| {
        let candidate = dir.join(trimmed);
        #[cfg(windows)]
        {
            is_executable_file(&candidate)
                || (candidate.extension().is_none()
                    && is_executable_file(&dir.join(format!("{trimmed}.exe"))))
        }
        #[cfg(not(windows))]
        {
            is_executable_file(&candidate)
        }
    })
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Runs a locally approved `BuildProfile` in `workspace_root` without invoking an implicit shell,
/// enforcing timeout/cancellation with process-group termination and structured diagnostics.
pub async fn run_sandboxed_build(
    workspace_root: &Path,
    profile: &BuildProfile,
    timeout_override: Option<Duration>,
    cancel: CancellationToken,
) -> Result<WorkspaceBuildResult, SourceWorkspaceError> {
    let canonical_root = canonicalize_workspace_root(workspace_root)?;
    validate_build_profile(&canonical_root, profile)?;

    let limit = timeout_override.unwrap_or_else(|| Duration::from_secs(profile.timeout_secs));
    let started = Instant::now();

    let mut cmd = Command::new(&profile.command);
    cmd.args(&profile.args)
        .current_dir(&canonical_root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(unix)]
    {
        cmd.process_group(0);
    }

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(WorkspaceBuildResult {
                profile_id: profile.id.clone(),
                succeeded: false,
                exit_code: None,
                timed_out: false,
                cancelled: false,
                duration_ms: duration_ms(started.elapsed()),
                stdout: String::new(),
                stderr: e.to_string(),
                diagnostics: vec![missing_toolchain_diagnostic(&profile.id, &profile.command)],
                artifact_sha256: None,
                committed_rev: None,
                emulator_reloaded: false,
            });
        }
        Err(e) => return Err(SourceWorkspaceError::Io(e.to_string())),
    };

    let stdout_task = child
        .stdout
        .take()
        .map(|pipe| tokio::spawn(read_bounded(pipe, MAX_OUTPUT_BYTES)));
    let stderr_task = child
        .stderr
        .take()
        .map(|pipe| tokio::spawn(read_bounded(pipe, MAX_OUTPUT_BYTES)));

    let mut timed_out = false;
    let mut cancelled = false;
    let mut exit_code = None;

    tokio::select! {
        status = child.wait() => {
            match status {
                Ok(s) => exit_code = s.code(),
                Err(e) => return Err(SourceWorkspaceError::Io(e.to_string())),
            }
        }
        () = tokio::time::sleep(limit) => {
            timed_out = true;
            kill_process_group(&mut child).await;
        }
        () = cancel.cancelled() => {
            cancelled = true;
            kill_process_group(&mut child).await;
        }
    }

    let stdout = collect_output(stdout_task, timed_out || cancelled).await;
    let stderr = collect_output(stderr_task, timed_out || cancelled).await;
    let mut diagnostics = parse_compiler_diagnostics(&stderr);

    if timed_out {
        diagnostics.push(error_diagnostic(
            "BUILD_TIMEOUT",
            &profile.id,
            format!("build timed out after {} ms", duration_ms(limit)),
            Some(
                "Inspect the build profile or increase timeout_secs if a clean build needs longer.",
            ),
        ));
    } else if cancelled {
        diagnostics.push(error_diagnostic(
            "BUILD_CANCELLED",
            &profile.id,
            "build was cancelled".into(),
            None,
        ));
    } else if exit_code != Some(0) && diagnostics.is_empty() {
        diagnostics.push(error_diagnostic(
            "BUILD_FAILED",
            &profile.id,
            format!(
                "build command exited with status {}",
                exit_code.map_or_else(|| "signal".into(), |c| c.to_string())
            ),
            None,
        ));
    }

    let succeeded = !timed_out && !cancelled && exit_code == Some(0);
    Ok(WorkspaceBuildResult {
        profile_id: profile.id.clone(),
        succeeded,
        exit_code,
        timed_out,
        cancelled,
        duration_ms: duration_ms(started.elapsed()),
        stdout,
        stderr,
        diagnostics,
        artifact_sha256: None,
        committed_rev: None,
        emulator_reloaded: false,
    })
}

async fn read_bounded<R: AsyncRead + Unpin>(mut reader: R, limit: usize) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    while buf.len() < limit {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let take = n.min(limit.saturating_sub(buf.len()));
                buf.extend_from_slice(&chunk[..take]);
            }
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

async fn collect_output(task: Option<tokio::task::JoinHandle<String>>, was_killed: bool) -> String {
    let Some(task) = task else {
        return String::new();
    };
    if was_killed {
        tokio::time::timeout(PIPE_DRAIN_AFTER_KILL, task)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default()
    } else {
        task.await.unwrap_or_default()
    }
}

async fn kill_process_group(child: &mut Child) {
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        let pgid = pid.cast_signed();
        // SAFETY: `child` has not been reaped yet and leads its own process group (`process_group(0)`).
        unsafe {
            let _ = libc::kill(-pgid, libc::SIGKILL);
        }
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
}

fn duration_ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkspaceBuildParams {
    project_id: String,
    profile_id: String,
    #[serde(default)]
    reload_emulator: Option<bool>,
}

/// Registers `workspace_build` on `CommandRegistry` behind the `source_build` capability.
pub fn register_source_workspace_commands(
    reg: &mut CommandRegistry,
    platform: Arc<dyn PlatformAdapter>,
    emulator: Arc<EmulatorService>,
    workspaces: SourceWorkspaceRegistry,
) -> Result<(), RuntimeError> {
    let meta = CommandMeta {
        name: "workspace_build".into(),
        description: "Run a locally approved source workspace build profile, verify the output .gba artifact, commit a revision, and hot-reload the emulator when running.".into(),
        risk: RiskLevel::Control,
        required_capabilities: vec![CapabilityKind::SourceBuild.as_str().into()],
        input_schema: json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id", "profile_id"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "profile_id": {"type": "string", "minLength": 1},
                "reload_emulator": {"type": "boolean"}
            }
        }),
    };

    reg.register(
        meta,
        Arc::new(move |params, ctx| {
            let platform = Arc::clone(&platform);
            let emulator = Arc::clone(&emulator);
            let workspaces = workspaces.clone();
            Box::pin(async move {
                let r: WorkspaceBuildParams = parse(params)?;
                require_non_empty(&r.project_id, "project_id")?;
                require_non_empty(&r.profile_id, "profile_id")?;

                let Some((workspace_root, profile)) =
                    workspaces.approved_profile(&r.project_id, &r.profile_id)
                else {
                    return match ctx.caller {
                        CallerKind::McpAgent { .. } | CallerKind::EmbeddedAgent { .. } => {
                            Err(RuntimeError::LocalApprovalRequired {
                                command: "workspace_build".into(),
                            })
                        }
                        CallerKind::Ui => Err(RuntimeError::InvalidParams(format!(
                            "build profile '{}' is not locally approved for project '{}'",
                            r.profile_id, r.project_id
                        ))),
                    };
                };

                let mut result =
                    run_sandboxed_build(&workspace_root, &profile, None, CancellationToken::new())
                        .await
                        .map_err(|e| RuntimeError::InvalidParams(e.to_string()))?;

                if !result.succeeded {
                    return to_json(&result);
                }

                let artifact_bytes =
                    match read_and_verify_artifact(&workspace_root, &profile, platform.as_ref()) {
                        Ok(bytes) => bytes,
                        Err(diag) => {
                            result.succeeded = false;
                            result.diagnostics.push(*diag);
                            return to_json(&result);
                        }
                    };

                let summary = format!("source_build:{}", profile.id);
                let rev = ctx
                    .writer
                    .commit_built_artifact(&r.project_id, artifact_bytes.clone(), summary)
                    .await?;
                result.artifact_sha256 = Some(rev.blob_sha256.clone());
                result.committed_rev = Some(rev.rev);

                let should_reload = r.reload_emulator.unwrap_or_else(|| {
                    emulator.status().project_id.as_deref() == Some(&r.project_id)
                });
                if should_reload {
                    let image = RomImage {
                        project_id: r.project_id.clone(),
                        rev: rev.rev,
                        artifact_sha256: rev.blob_sha256,
                        bytes: artifact_bytes,
                    };
                    let emu = Arc::clone(&emulator);
                    let takeover = matches!(ctx.caller, CallerKind::Ui).then(|| emu.take_over());
                    tokio::task::spawn_blocking(move || {
                        let _takeover = takeover;
                        emu.load(image)
                    })
                    .await
                    .map_err(|e| RuntimeError::Internal(format!("emulator reload panicked: {e}")))?
                    .map_err(RuntimeError::Emulator)?;
                    result.emulator_reloaded = true;
                }

                to_json(&result)
            })
        }),
    )
}

fn read_and_verify_artifact(
    workspace_root: &Path,
    profile: &BuildProfile,
    platform: &dyn PlatformAdapter,
) -> Result<Vec<u8>, Box<AuthoringDiagnostic>> {
    let confined =
        resolve_confined_path(workspace_root, &profile.artifact_rel_path).map_err(|e| {
            Box::new(invalid_artifact_diagnostic(
                &profile.artifact_rel_path,
                e.to_string(),
            ))
        })?;
    let meta = fs::metadata(confined.full_path()).map_err(|e| {
        Box::new(invalid_artifact_diagnostic(
            &profile.artifact_rel_path,
            format!("built artifact not found: {e}"),
        ))
    })?;
    let len = usize::try_from(meta.len()).unwrap_or(usize::MAX);
    if len > MAX_ROM_BYTES {
        return Err(Box::new(invalid_artifact_diagnostic(
            &profile.artifact_rel_path,
            format!("built artifact exceeds max ROM size ({MAX_ROM_BYTES} bytes)"),
        )));
    }
    let bytes = fs::read(confined.full_path()).map_err(|e| {
        Box::new(invalid_artifact_diagnostic(
            &profile.artifact_rel_path,
            format!("failed reading built artifact: {e}"),
        ))
    })?;
    let header = platform.probe_header(&bytes).map_err(|e| {
        Box::new(invalid_artifact_diagnostic(
            &profile.artifact_rel_path,
            format!("built artifact failed GBA header verification: {e}"),
        ))
    })?;
    if !header.header_checksum_valid {
        return Err(Box::new(invalid_artifact_diagnostic(
            &profile.artifact_rel_path,
            "built artifact has an invalid GBA header checksum".into(),
        )));
    }
    let actual_sha = sha256_hex(&bytes);
    if actual_sha != header.sha256 {
        return Err(Box::new(invalid_artifact_diagnostic(
            &profile.artifact_rel_path,
            "built artifact SHA-256 verification mismatch".into(),
        )));
    }
    Ok(bytes)
}

fn error_diagnostic(
    code: &str,
    resource_ref: &str,
    message: String,
    suggested_fix: Option<&str>,
) -> AuthoringDiagnostic {
    AuthoringDiagnostic {
        code: code.into(),
        severity: DiagnosticSeverity::Error,
        resource_ref: Some(resource_ref.to_string()),
        field_path: None,
        message,
        constraints: BTreeMap::new(),
        suggested_fix: suggested_fix.map(str::to_string),
    }
}

fn invalid_artifact_diagnostic(rel_path: &str, message: String) -> AuthoringDiagnostic {
    error_diagnostic(
        "INVALID_ARTIFACT",
        rel_path,
        message,
        Some("Verify the build profile's artifact_rel_path produces a valid .gba ROM."),
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::Path;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use serde_json::json;
    use tempfile::TempDir;
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::adapters::gba_platform::GbaPlatformAdapter;
    use crate::emulator::service::{EmulatorService, RomImage, SaveStore};
    use crate::homebrew_fixture::{build_homebrew_rom, compute_header_checksum, rom_sha256_hex};
    use crate::persistence::battery_saves::StoredSave;
    use crate::persistence::blobs::sha256_hex;
    use crate::persistence::store::{ProjectStore, StoreResult};
    use crate::runtime::events::{EventBus, StudioEventKind};
    use crate::runtime::registry::{CallerKind, CommandContext, CommandRegistry, RuntimeError};
    use crate::runtime::writer::{MustOpen, ProjectWriter};
    use crate::sdk::{CapabilityKind, DiagnosticSeverity, FilePatch};

    struct MemorySaveStore;
    impl SaveStore for MemorySaveStore {
        fn read(&self, _project_id: &str) -> StoreResult<StoredSave> {
            Ok(StoredSave::Missing)
        }
        fn write(&self, _project_id: &str, _save: &[u8]) -> StoreResult<()> {
            Ok(())
        }
    }

    fn make_variant_homebrew_rom(title_12: &[u8; 12]) -> Vec<u8> {
        let mut rom = build_homebrew_rom();
        rom[0xA0..0xAC].copy_from_slice(title_12);
        rom[0xBD] = compute_header_checksum(&rom);
        rom
    }

    #[test]
    fn path_confinement_rejects_traversal_absolute_and_symlink_escapes() {
        let outer = TempDir::new().expect("outer tempdir");
        let root = outer.path().join("workspace");
        fs::create_dir_all(root.join("src")).expect("create workspace");
        let secret = outer.path().join("outside.txt");
        fs::write(&secret, b"secret").expect("write outside");

        assert!(matches!(
            resolve_confined_path(&root, "../outside.txt"),
            Err(SourceWorkspaceError::PathEscape { .. })
        ));
        assert!(matches!(
            resolve_confined_path(&root, "src/../../outside.txt"),
            Err(SourceWorkspaceError::PathEscape { .. })
        ));
        assert!(matches!(
            resolve_confined_path(&root, "/etc/passwd"),
            Err(SourceWorkspaceError::PathEscape { .. })
        ));

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(&secret, root.join("link_out.txt")).expect("symlink file");
            assert!(matches!(
                resolve_confined_path(&root, "link_out.txt"),
                Err(SourceWorkspaceError::PathEscape { .. })
            ));

            let outside_dir = outer.path().join("outside_dir");
            fs::create_dir_all(&outside_dir).expect("outside dir");
            symlink(&outside_dir, root.join("dir_link")).expect("symlink dir");
            assert!(matches!(
                resolve_confined_path(&root, "dir_link/new_file.c"),
                Err(SourceWorkspaceError::PathEscape { .. })
            ));

            symlink(
                outer.path().join("dangling_outside.c"),
                root.join("dangling.c"),
            )
            .expect("dangling symlink");
            assert!(matches!(
                resolve_confined_path(&root, "dangling.c"),
                Err(SourceWorkspaceError::PathEscape { .. })
            ));
        }

        let ok = resolve_confined_path(&root, "src/main.c").expect("valid confined path");
        assert!(ok.full_path().starts_with(ok.canonical_root()));
    }

    #[test]
    fn atomic_file_patches_enforce_expected_sha256_and_write_atomically() {
        let dir = TempDir::new().expect("tempdir");
        let root = dir.path();
        fs::create_dir_all(root.join("src")).expect("mkdir src");
        let initial = b"int hp = 10;\n";
        fs::write(root.join("src/stats.c"), initial).expect("seed file");
        let initial_sha = sha256_hex(initial);

        // Wrong expected_sha256 must reject the whole batch without mutating any file.
        let bad_batch = vec![
            FilePatch {
                rel_path: "src/new_file.c".into(),
                expected_sha256: None,
                content: b"int a = 1;\n".to_vec(),
            },
            FilePatch {
                rel_path: "src/stats.c".into(),
                expected_sha256: Some("0".repeat(64)),
                content: b"int hp = 99;\n".to_vec(),
            },
        ];
        assert!(matches!(
            apply_file_patches(root, &bad_batch),
            Err(SourceWorkspaceError::HashMismatch { .. })
        ));
        assert!(!root.join("src/new_file.c").exists());
        assert_eq!(fs::read(root.join("src/stats.c")).expect("read"), initial);

        // Matching expected_sha256 applies atomically.
        let good_batch = vec![
            FilePatch {
                rel_path: "src/stats.c".into(),
                expected_sha256: Some(initial_sha),
                content: b"int hp = 42;\n".to_vec(),
            },
            FilePatch {
                rel_path: "include/generated/config.h".into(),
                expected_sha256: None,
                content: b"#define VERSION 2\n".to_vec(),
            },
        ];
        let applied = apply_file_patches(root, &good_batch).expect("apply patches");
        assert_eq!(applied.len(), 2);
        assert_eq!(
            fs::read(root.join("src/stats.c")).expect("read updated"),
            b"int hp = 42;\n"
        );
        assert_eq!(
            fs::read(root.join("include/generated/config.h")).expect("read created"),
            b"#define VERSION 2\n"
        );
    }

    #[test]
    fn parses_compiler_stderr_into_authoring_diagnostics() {
        let stderr = "\
In file included from src/main.c:4:
src/main.c:42:13: error: expected ';' before '}' token
src/battle.c:108:5: warning: unused variable 'x' [-Wunused-variable]
src/headers.c:12:1: fatal error: missing.h: No such file or directory
src/legacy.c:77: error: undeclared identifier 'foo'
";
        let diags = parse_compiler_diagnostics(stderr);
        assert_eq!(diags.len(), 4);

        assert_eq!(diags[0].code, "COMPILER_ERROR");
        assert_eq!(diags[0].severity, DiagnosticSeverity::Error);
        assert_eq!(diags[0].resource_ref.as_deref(), Some("src/main.c"));
        assert_eq!(diags[0].field_path.as_deref(), Some("42:13"));
        assert_eq!(diags[0].message, "expected ';' before '}' token");

        assert_eq!(diags[1].code, "COMPILER_WARNING");
        assert_eq!(diags[1].severity, DiagnosticSeverity::Warning);
        assert_eq!(diags[1].resource_ref.as_deref(), Some("src/battle.c"));
        assert_eq!(diags[1].field_path.as_deref(), Some("108:5"));

        assert_eq!(diags[2].code, "COMPILER_ERROR");
        assert_eq!(diags[2].severity, DiagnosticSeverity::Error);
        assert_eq!(diags[2].resource_ref.as_deref(), Some("src/headers.c"));

        assert_eq!(diags[3].code, "COMPILER_ERROR");
        assert_eq!(diags[3].resource_ref.as_deref(), Some("src/legacy.c"));
        assert_eq!(diags[3].field_path.as_deref(), Some("77"));
    }

    #[tokio::test]
    async fn missing_toolchain_fails_closed_with_diagnostic() {
        let dir = TempDir::new().expect("tempdir");
        let profile = BuildProfile {
            id: "missing-cc".into(),
            label: "Missing Toolchain".into(),
            command: "cartridge-definitely-nonexistent-toolchain-9999".into(),
            args: vec!["-j2".into()],
            artifact_rel_path: "build/game.gba".into(),
            timeout_secs: 5,
        };

        let (cap, diag) = probe_build_profile_capability(&profile);
        assert_eq!(cap.kind, CapabilityKind::SourceBuild);
        assert!(!cap.available);
        assert!(cap.reason.is_some());
        let diag = diag.expect("missing toolchain diagnostic");
        assert_eq!(diag.code, "MISSING_TOOLCHAIN");
        assert_eq!(diag.severity, DiagnosticSeverity::Error);

        let result = run_sandboxed_build(dir.path(), &profile, None, CancellationToken::new())
            .await
            .expect("build result");
        assert!(!result.succeeded);
        assert!(result
            .diagnostics
            .iter()
            .any(|d| d.code == "MISSING_TOOLCHAIN" && d.severity == DiagnosticSeverity::Error));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn build_timeout_kills_process_group_and_returns_diagnostic() {
        let dir = TempDir::new().expect("tempdir");
        let marker_pid_file = dir.path().join("child.pid");
        let script = dir.path().join("hang.sh");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nsleep 30 &\necho $! > \"{}\"\nwait\n",
                marker_pid_file.display()
            ),
        )
        .expect("write hang script");

        let profile = BuildProfile {
            id: "hang".into(),
            label: "Hang Build".into(),
            command: "/bin/sh".into(),
            args: vec![script.to_string_lossy().into_owned()],
            artifact_rel_path: "out.gba".into(),
            timeout_secs: 1,
        };

        let start = Instant::now();
        let result = run_sandboxed_build(
            dir.path(),
            &profile,
            Some(Duration::from_millis(250)),
            CancellationToken::new(),
        )
        .await
        .expect("timeout result");
        assert!(result.timed_out);
        assert!(!result.succeeded);
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(result
            .diagnostics
            .iter()
            .any(|d| d.code == "BUILD_TIMEOUT" && d.severity == DiagnosticSeverity::Error));

        // Verify the spawned background sleep process was also terminated by process-group kill.
        if let Ok(pid_text) = fs::read_to_string(&marker_pid_file) {
            if let Ok(pid) = pid_text.trim().parse::<libc::pid_t>() {
                tokio::time::sleep(Duration::from_millis(50)).await;
                let alive = unsafe { libc::kill(pid, 0) == 0 };
                assert!(
                    !alive,
                    "grandchild process {pid} survived process-group kill"
                );
            }
        }
    }

    async fn setup_workspace_runtime(
        dir: &Path,
        base_rom: &[u8],
    ) -> (
        Arc<CommandRegistry>,
        CommandContext,
        Arc<EmulatorService>,
        SourceWorkspaceRegistry,
    ) {
        let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
        let store =
            ProjectStore::open(dir, Arc::new(MustOpen(Arc::clone(&platform)))).expect("open store");
        let events = EventBus::default();
        let writer = ProjectWriter::spawn(store, events.clone()).expect("spawn writer");
        writer
            .create_project("proj-src", "Clean Room Source", base_rom)
            .await
            .expect("create project");
        let emulator =
            Arc::new(EmulatorService::spawn(Arc::new(MemorySaveStore)).expect("spawn emulator"));
        let workspaces = SourceWorkspaceRegistry::new();
        let mut reg = CommandRegistry::new();
        register_source_workspace_commands(
            &mut reg,
            platform,
            Arc::clone(&emulator),
            workspaces.clone(),
        )
        .expect("register source workspace commands");
        let mut caps = BTreeSet::new();
        caps.insert(CapabilityKind::SourceBuild.as_str().to_string());
        let ctx = CommandContext {
            caller: CallerKind::Ui,
            active_capabilities: caps,
            writer,
            events,
        };
        (Arc::new(reg), ctx, emulator, workspaces)
    }

    #[tokio::test]
    async fn mcp_agent_cannot_run_unapproved_profile_or_arbitrary_command() {
        let data_dir = TempDir::new().expect("data dir");
        let ws_dir = TempDir::new().expect("ws dir");
        let base_rom = build_homebrew_rom();
        let (reg, mut ctx, _emu, workspaces) =
            setup_workspace_runtime(data_dir.path(), &base_rom).await;

        workspaces
            .register_workspace("proj-src", ws_dir.path().to_path_buf(), vec![])
            .expect("register workspace");

        ctx.caller = CallerKind::McpAgent {
            client_id: "external-agent".into(),
        };

        // Unapproved profile fails closed with LocalApprovalRequired.
        let err = reg
            .dispatch(
                "workspace_build",
                json!({
                    "project_id": "proj-src",
                    "profile_id": "unapproved"
                }),
                &ctx,
            )
            .await
            .expect_err("unapproved profile must be rejected");
        assert!(matches!(err, RuntimeError::LocalApprovalRequired { .. }));

        // Arbitrary shell command field is rejected at schema boundary.
        let err = reg
            .dispatch(
                "workspace_build",
                json!({
                    "project_id": "proj-src",
                    "profile_id": "default",
                    "command": "sh -c 'echo pwned'"
                }),
                &ctx,
            )
            .await
            .expect_err("arbitrary command field must be rejected");
        assert!(matches!(err, RuntimeError::InvalidParams(_)));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn clean_room_mock_build_verifies_sha256_commits_revision_and_reloads_emulator() {
        let data_dir = TempDir::new().expect("data dir");
        let ws_dir = TempDir::new().expect("ws dir");
        let base_rom = build_homebrew_rom();
        let built_rom = make_variant_homebrew_rom(b"CARTRIDGE_V2");
        let built_sha = rom_sha256_hex(&built_rom);

        let (reg, ctx, emulator, workspaces) =
            setup_workspace_runtime(data_dir.path(), &base_rom).await;

        // Boot rev 0 in EmulatorService so hot-reload is verified against a live libmgba session.
        emulator
            .load(RomImage {
                project_id: "proj-src".into(),
                rev: 0,
                artifact_sha256: rom_sha256_hex(&base_rom),
                bytes: base_rom.clone(),
            })
            .expect("load rev 0 into libmgba");
        assert_eq!(emulator.status().loaded_rev, Some(0));

        // Write clean-room staged ROM payload + mock build script that copies it to build/game.gba.
        let staged_artifact = ws_dir.path().join("staged_v2.bin");
        fs::write(&staged_artifact, &built_rom).expect("write staged artifact");
        let build_script = ws_dir.path().join("mock_build.sh");
        fs::write(
            &build_script,
            "#!/bin/sh\nmkdir -p build\ncp staged_v2.bin build/game.gba\necho 'build complete'\n",
        )
        .expect("write mock build script");

        workspaces
            .register_workspace(
                "proj-src",
                ws_dir.path().to_path_buf(),
                vec![BuildProfile {
                    id: "debug".into(),
                    label: "Clean Room Debug".into(),
                    command: "/bin/sh".into(),
                    args: vec![build_script.to_string_lossy().into_owned()],
                    artifact_rel_path: "build/game.gba".into(),
                    timeout_secs: 15,
                }],
            )
            .expect("register workspace");

        let mut rx = ctx.events.subscribe();
        let value = reg
            .dispatch(
                "workspace_build",
                json!({
                    "project_id": "proj-src",
                    "profile_id": "debug"
                }),
                &ctx,
            )
            .await
            .expect("workspace_build should succeed");
        let result: WorkspaceBuildResult =
            serde_json::from_value(value).expect("deserialize WorkspaceBuildResult");

        assert!(result.succeeded);
        assert_eq!(result.exit_code, Some(0));
        assert_eq!(result.artifact_sha256.as_deref(), Some(built_sha.as_str()));
        assert_eq!(result.committed_rev, Some(1));
        assert!(result.emulator_reloaded);

        // Verify revision was committed through src-tauri/src/runtime/.
        let revs = ctx
            .writer
            .list_revisions("proj-src")
            .await
            .expect("list revisions");
        assert_eq!(revs.len(), 2);
        assert_eq!(revs[1].rev, 1);
        assert_eq!(revs[1].blob_sha256, built_sha);

        // Verify RevisionCommitted event was published.
        let ev = rx.try_recv().expect("revision event");
        assert_eq!(ev.kind, StudioEventKind::RevisionCommitted);

        // Verify EmulatorService (libmgba) hot-reloaded rev 1 with matching SHA-256.
        let status = emulator.status();
        assert_eq!(status.project_id.as_deref(), Some("proj-src"));
        assert_eq!(status.loaded_rev, Some(1));
        assert_eq!(
            status.loaded_artifact_sha256.as_deref(),
            Some(built_sha.as_str())
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn invalid_gba_artifact_fails_closed_without_committing_or_reloading() {
        let data_dir = TempDir::new().expect("data dir");
        let ws_dir = TempDir::new().expect("ws dir");
        let base_rom = build_homebrew_rom();
        let (reg, ctx, emulator, workspaces) =
            setup_workspace_runtime(data_dir.path(), &base_rom).await;

        emulator
            .load(RomImage {
                project_id: "proj-src".into(),
                rev: 0,
                artifact_sha256: rom_sha256_hex(&base_rom),
                bytes: base_rom.clone(),
            })
            .expect("load rev 0");

        let build_script = ws_dir.path().join("bad_build.sh");
        fs::write(
            &build_script,
            "#!/bin/sh\nmkdir -p build\nprintf 'not-a-gba-rom' > build/game.gba\n",
        )
        .expect("write bad build script");

        workspaces
            .register_workspace(
                "proj-src",
                ws_dir.path().to_path_buf(),
                vec![BuildProfile {
                    id: "bad".into(),
                    label: "Bad Artifact Build".into(),
                    command: "/bin/sh".into(),
                    args: vec![build_script.to_string_lossy().into_owned()],
                    artifact_rel_path: "build/game.gba".into(),
                    timeout_secs: 15,
                }],
            )
            .expect("register workspace");

        let value = reg
            .dispatch(
                "workspace_build",
                json!({
                    "project_id": "proj-src",
                    "profile_id": "bad"
                }),
                &ctx,
            )
            .await
            .expect("command returns structured failure");
        let result: WorkspaceBuildResult =
            serde_json::from_value(value).expect("deserialize result");

        assert!(!result.succeeded);
        assert!(result.committed_rev.is_none());
        assert!(!result.emulator_reloaded);
        assert!(result
            .diagnostics
            .iter()
            .any(|d| d.code == "INVALID_ARTIFACT"));

        let revs = ctx
            .writer
            .list_revisions("proj-src")
            .await
            .expect("list revisions");
        assert_eq!(revs.len(), 1);
        assert_eq!(emulator.status().loaded_rev, Some(0));
    }
}
