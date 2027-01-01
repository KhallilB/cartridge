use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::json;
use tokio::io::{AsyncRead, AsyncReadExt};
#[cfg(not(windows))]
use tokio::process::{Child, Command};
use tokio_util::sync::CancellationToken;

use crate::emulator::service::{EmulatorService, RomImage};
use crate::persistence::blobs::sha256_hex;
use crate::runtime::project::MAX_ROM_BYTES;
use crate::runtime::registry::{
    parse, require_non_empty, to_json, CallerKind, CommandMeta, CommandRegistry, RiskLevel,
    RuntimeError,
};
use crate::sdk::{
    AuthoringDiagnostic, BuildProfile, CapabilityDescriptor, CapabilityKind, DiagnosticSeverity,
    FilePatch, PlatformAdapter, SourceWorkspaceAdapter, WorkspaceBuildResult,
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

#[derive(Clone)]
struct ActiveBuildHandle {
    cancel: CancellationToken,
    #[cfg(unix)]
    pgid: Option<libc::pid_t>,
    #[cfg(windows)]
    job: Arc<std::os::windows::io::OwnedHandle>,
}

impl ActiveBuildHandle {
    fn terminate(&self) {
        self.cancel.cancel();
        #[cfg(unix)]
        if let Some(pgid) = self.pgid {
            // SAFETY: `pgid` was created by `process_group(0)` and remains tracked until disarmed.
            unsafe {
                let _ = libc::kill(-pgid, libc::SIGKILL);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::System::JobObjects::TerminateJobObject;
            // SAFETY: `self.job` holds an open job handle for the tracked build process tree.
            unsafe {
                let _ = TerminateJobObject(self.job.as_raw_handle(), 1);
            }
        }
    }
}

type ActiveBuildMap = Arc<RwLock<BTreeMap<u64, ActiveBuildHandle>>>;

/// Locally approved source workspaces and build profiles, indexed by `project_id`.
#[derive(Clone, Default)]
pub struct SourceWorkspaceRegistry {
    inner: Arc<RwLock<BTreeMap<String, RegisteredWorkspace>>>,
    build_locks: Arc<RwLock<BTreeMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>>,
    active_builds: ActiveBuildMap,
    next_build_id: Arc<AtomicU64>,
    adapters: Vec<Arc<dyn SourceWorkspaceAdapter>>,
}

impl SourceWorkspaceRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adapters tried, in order, on a registered folder.
    pub fn with_adapters(mut self, adapters: Vec<Arc<dyn SourceWorkspaceAdapter>>) -> Self {
        self.adapters = adapters;
        self
    }

    pub(super) fn adapters(&self) -> &[Arc<dyn SourceWorkspaceAdapter>] {
        &self.adapters
    }

    /// The canonical folder registered for a project.
    pub(super) fn workspace_root(&self, project_id: &str) -> Option<PathBuf> {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        guard.get(project_id).map(|ws| ws.root.clone())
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

    /// Returns the per-canonical-workspace build lock so overlapping builds serialize cleanly.
    pub fn build_lock_for(&self, canonical_root: &Path) -> Arc<tokio::sync::Mutex<()>> {
        if let Ok(guard) = self.build_locks.read() {
            if let Some(lock) = guard.get(canonical_root) {
                return Arc::clone(lock);
            }
        }
        let mut guard = self.build_locks.write().unwrap_or_else(|e| e.into_inner());
        Arc::clone(
            guard
                .entry(canonical_root.to_path_buf())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
        )
    }

    fn track_active_build(&self, handle: ActiveBuildHandle) -> u64 {
        let id = self.next_build_id.fetch_add(1, Ordering::Relaxed);
        let mut guard = self
            .active_builds
            .write()
            .unwrap_or_else(|e| e.into_inner());
        guard.insert(id, handle);
        id
    }

    /// Terminates every tracked active workspace build process group (used on app exit).
    pub fn shutdown_active_builds(&self) {
        let handles: Vec<ActiveBuildHandle> = {
            let mut guard = self
                .active_builds
                .write()
                .unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *guard).into_values().collect()
        };
        for handle in handles {
            handle.terminate();
        }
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
        replace_file_preserving_permissions(&canonical_parent, file_name, &patch.content)
            .map_err(|e| SourceWorkspaceError::Io(e.to_string()))?;
        applied.push(AppliedFilePatch {
            rel_path: patch.rel_path.clone(),
            sha256: sha256_hex(&patch.content),
            size: patch.content.len(),
        });
    }
    Ok(applied)
}

fn replace_file_preserving_permissions(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let target = dir.join(name);
    let existing_perms = fs::metadata(&target).ok().map(|m| m.permissions());
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    if let Some(perms) = existing_perms {
        temp.as_file().set_permissions(perms)?;
    }
    temp.persist(&target).map_err(|e| e.error)?;
    Ok(())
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
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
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
    run_sandboxed_build_tracked(workspace_root, profile, timeout_override, cancel, None).await
}

async fn run_sandboxed_build_tracked(
    workspace_root: &Path,
    profile: &BuildProfile,
    timeout_override: Option<Duration>,
    cancel: CancellationToken,
    registry: Option<&SourceWorkspaceRegistry>,
) -> Result<WorkspaceBuildResult, SourceWorkspaceError> {
    let canonical_root = canonicalize_workspace_root(workspace_root)?;
    validate_build_profile(&canonical_root, profile)?;

    let limit = timeout_override.unwrap_or_else(|| Duration::from_secs(profile.timeout_secs));
    let started = Instant::now();
    let deadline = tokio::time::Instant::now() + limit;

    let mut proc = match BuildProcess::spawn(
        &profile.command,
        &profile.args,
        &canonical_root,
        registry,
        &cancel,
    ) {
        Ok(proc) => proc,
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

    let mut stdout_slot = OutputSlot::new(
        proc.take_stdout()
            .map_err(|e| SourceWorkspaceError::Io(e.to_string()))?
            .map(|pipe| tokio::spawn(read_bounded(pipe, MAX_OUTPUT_BYTES))),
    );
    let mut stderr_slot = OutputSlot::new(
        proc.take_stderr()
            .map_err(|e| SourceWorkspaceError::Io(e.to_string()))?
            .map(|pipe| tokio::spawn(read_bounded(pipe, MAX_OUTPUT_BYTES))),
    );

    let mut timed_out = false;
    let mut cancelled = false;
    let mut exit_code = None;

    tokio::select! {
        status = proc.wait() => {
            match status {
                Ok(s) => exit_code = s.code(),
                Err(e) => return Err(SourceWorkspaceError::Io(e.to_string())),
            }
        }
        () = tokio::time::sleep_until(deadline) => {
            timed_out = true;
            proc.kill_and_reap().await;
        }
        () = cancel.cancelled() => {
            cancelled = true;
            proc.kill_and_reap().await;
        }
    }

    if timed_out || cancelled {
        drain_after_kill(&mut stdout_slot, &mut stderr_slot).await;
    } else {
        tokio::select! {
            () = drain_both(&mut stdout_slot, &mut stderr_slot) => {
                proc.terminate_remaining_descendants_and_disarm();
            }
            () = tokio::time::sleep_until(deadline) => {
                timed_out = true;
                proc.kill_and_reap().await;
                drain_after_kill(&mut stdout_slot, &mut stderr_slot).await;
            }
            () = cancel.cancelled() => {
                cancelled = true;
                proc.kill_and_reap().await;
                drain_after_kill(&mut stdout_slot, &mut stderr_slot).await;
            }
        }
    }
    let (stdout, stderr) = (stdout_slot.captured, stderr_slot.captured);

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

/// Drop-safe process-group guard; kills the child and all descendants if the build future is dropped.
struct BuildProcess {
    #[cfg(not(windows))]
    child: Child,
    #[cfg(unix)]
    pgid: Option<libc::pid_t>,
    #[cfg(windows)]
    child: std::process::Child,
    #[cfg(windows)]
    job: Arc<std::os::windows::io::OwnedHandle>,
    tracking: Option<(u64, ActiveBuildMap)>,
    armed: bool,
}

impl BuildProcess {
    #[cfg(not(windows))]
    fn spawn(
        command: &str,
        args: &[String],
        current_dir: &Path,
        registry: Option<&SourceWorkspaceRegistry>,
        cancel: &CancellationToken,
    ) -> io::Result<Self> {
        let mut cmd = Command::new(command);
        cmd.args(args)
            .current_dir(current_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        cmd.process_group(0);
        let child = cmd.spawn()?;
        #[cfg(unix)]
        let pgid = child.id().map(u32::cast_signed);
        let tracking = registry.map(|reg| {
            let id = reg.track_active_build(ActiveBuildHandle {
                cancel: cancel.clone(),
                #[cfg(unix)]
                pgid,
            });
            (id, Arc::clone(&reg.active_builds))
        });
        Ok(Self {
            child,
            #[cfg(unix)]
            pgid,
            tracking,
            armed: true,
        })
    }

    /// Starts suspended so the process joins the kill-on-close job before spawning any descendants.
    #[cfg(windows)]
    fn spawn(
        command: &str,
        args: &[String],
        current_dir: &Path,
        registry: Option<&SourceWorkspaceRegistry>,
        cancel: &CancellationToken,
    ) -> io::Result<Self> {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};

        let job = Arc::new(create_kill_on_close_job()?);
        let mut cmd = std::process::Command::new(command);
        cmd.args(args)
            .current_dir(current_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW);
        let child = cmd.spawn()?;
        let mut proc = Self {
            child,
            job: Arc::clone(&job),
            tracking: None,
            armed: true,
        };
        if let Err(err) = proc.join_job_and_resume() {
            proc.kill_group_sync();
            let _ = proc.child.wait();
            proc.disarm();
            return Err(err);
        }
        proc.tracking = registry.map(|reg| {
            let id = reg.track_active_build(ActiveBuildHandle {
                cancel: cancel.clone(),
                job,
            });
            (id, Arc::clone(&reg.active_builds))
        });
        Ok(proc)
    }

    #[cfg(windows)]
    fn join_job_and_resume(&self) -> io::Result<()> {
        use std::os::windows::{io::AsRawHandle, process::ChildExt};
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
        use windows_sys::Win32::System::Threading::ResumeThread;

        let (job, child) = (self.job.as_raw_handle(), self.child.as_raw_handle());
        // SAFETY: `self` owns both handles for the duration of this call.
        if unsafe { AssignProcessToJobObject(job, child) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let thread = self.child.main_thread_handle().as_raw_handle();
        // SAFETY: `self.child` owns the primary thread handle while suspended.
        if unsafe { ResumeThread(thread) } == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    #[cfg(not(windows))]
    fn take_stdout(&mut self) -> io::Result<Option<tokio::process::ChildStdout>> {
        Ok(self.child.stdout.take())
    }

    #[cfg(windows)]
    fn take_stdout(&mut self) -> io::Result<Option<tokio::process::ChildStdout>> {
        self.child
            .stdout
            .take()
            .map(tokio::process::ChildStdout::from_std)
            .transpose()
    }

    #[cfg(not(windows))]
    fn take_stderr(&mut self) -> io::Result<Option<tokio::process::ChildStderr>> {
        Ok(self.child.stderr.take())
    }

    #[cfg(windows)]
    fn take_stderr(&mut self) -> io::Result<Option<tokio::process::ChildStderr>> {
        self.child
            .stderr
            .take()
            .map(tokio::process::ChildStderr::from_std)
            .transpose()
    }

    #[cfg(not(windows))]
    async fn wait(&mut self) -> io::Result<std::process::ExitStatus> {
        self.child.wait().await
    }

    #[cfg(windows)]
    async fn wait(&mut self) -> io::Result<std::process::ExitStatus> {
        loop {
            if let Some(status) = self.child.try_wait()? {
                return Ok(status);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn kill_group_sync(&mut self) {
        #[cfg(unix)]
        if let Some(pgid) = self.pgid {
            // SAFETY: `pgid` was created by `process_group(0)` and remains ours while `armed`.
            unsafe {
                let _ = libc::kill(-pgid, libc::SIGKILL);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::System::JobObjects::TerminateJobObject;
            // SAFETY: `self` owns the job handle.
            unsafe {
                let _ = TerminateJobObject(self.job.as_raw_handle(), 1);
            }
            let _ = self.child.kill();
        }
        #[cfg(not(windows))]
        {
            let _ = self.child.start_kill();
        }
    }

    async fn kill_and_reap(&mut self) {
        self.kill_group_sync();
        #[cfg(not(windows))]
        {
            let _ = self.child.wait().await;
        }
        #[cfg(windows)]
        {
            let _ = self.child.wait();
        }
        self.disarm();
    }

    /// Reaps any detached descendants still in the process group / job before releasing the workspace.
    fn terminate_remaining_descendants_and_disarm(&mut self) {
        self.kill_group_sync();
        self.disarm();
    }

    fn disarm(&mut self) {
        self.armed = false;
        self.untrack();
    }

    fn untrack(&mut self) {
        if let Some((id, active)) = self.tracking.take() {
            let mut guard = active.write().unwrap_or_else(|e| e.into_inner());
            guard.remove(&id);
        }
    }
}

impl Drop for BuildProcess {
    fn drop(&mut self) {
        if self.armed {
            self.kill_group_sync();
        }
        self.untrack();
    }
}

#[cfg(windows)]
fn create_kill_on_close_job() -> io::Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::{
        CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    // SAFETY: null security attributes and name request a default anonymous job object.
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if job.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `job` is a freshly created non-null OS handle.
    let job = unsafe { OwnedHandle::from_raw_handle(job) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: `limits` is valid for reads of its size during this call.
    let ok = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}

/// Retains at most `limit` bytes while continuing to drain until EOF so verbose builds never SIGPIPE.
async fn read_bounded<R: AsyncRead + Unpin>(mut reader: R, limit: usize) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if buf.len() < limit {
                    let take = n.min(limit - buf.len());
                    buf.extend_from_slice(&chunk[..take]);
                }
            }
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

/// Cancellation-safe pipe reader slot; avoids re-polling a completed `JoinHandle`.
struct OutputSlot {
    handle: Option<tokio::task::JoinHandle<String>>,
    captured: String,
}

impl OutputSlot {
    fn new(handle: Option<tokio::task::JoinHandle<String>>) -> Self {
        Self {
            handle,
            captured: String::new(),
        }
    }

    async fn wait(&mut self) {
        if let Some(handle) = self.handle.as_mut() {
            if let Ok(text) = handle.await {
                self.captured = text;
            }
            self.handle = None;
        }
    }

    fn abort(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.abort();
        }
    }
}

async fn drain_both(stdout: &mut OutputSlot, stderr: &mut OutputSlot) {
    tokio::join!(stdout.wait(), stderr.wait());
}

async fn drain_after_kill(stdout: &mut OutputSlot, stderr: &mut OutputSlot) {
    if tokio::time::timeout(PIPE_DRAIN_AFTER_KILL, drain_both(stdout, stderr))
        .await
        .is_err()
    {
        stdout.abort();
        stderr.abort();
    }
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
    workspaces: Arc<SourceWorkspaceRegistry>,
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
            let workspaces = Arc::clone(&workspaces);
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

                // Serialize concurrent builds sharing the same canonical workspace directory.
                let build_lock = workspaces.build_lock_for(&workspace_root);
                let _build_permit = build_lock.lock().await;

                let mut result = run_sandboxed_build_tracked(
                    &workspace_root,
                    &profile,
                    None,
                    CancellationToken::new(),
                    Some(workspaces.as_ref()),
                )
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
                drop(_build_permit);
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
    #[cfg(unix)]
    use std::time::{Duration, Instant};

    use serde_json::json;
    use tempfile::TempDir;
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::adapters::gba_platform::GbaPlatformAdapter;
    #[cfg(unix)]
    use crate::emulator::service::RomImage;
    use crate::emulator::service::{EmulatorService, SaveStore};
    use crate::homebrew_fixture::build_homebrew_rom;
    #[cfg(unix)]
    use crate::homebrew_fixture::{compute_header_checksum, rom_sha256_hex};
    use crate::persistence::battery_saves::StoredSave;
    use crate::persistence::blobs::sha256_hex;
    use crate::persistence::store::{ProjectStore, StoreResult};
    use crate::runtime::events::EventBus;
    #[cfg(unix)]
    use crate::runtime::events::StudioEventKind;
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

    #[cfg(unix)]
    fn assert_process_exited(pid: libc::pid_t, context: &str) {
        assert!(pid > 0, "expected positive child pid for {context}");
        // SAFETY: `libc::kill` with signal 0 takes no pointers and only checks whether `pid` exists.
        let alive = unsafe { libc::kill(pid, 0) == 0 };
        if alive {
            // SAFETY: `pid` is a positive child PID spawned by this test; clean up before failing.
            unsafe {
                let _ = libc::kill(pid, libc::SIGKILL);
            }
        }
        assert!(!alive, "{context}: process {pid} survived cleanup");
    }

    #[cfg(unix)]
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
                assert_process_exited(pid, "build timeout process-group kill");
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
        Arc<SourceWorkspaceRegistry>,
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
        let workspaces = Arc::new(SourceWorkspaceRegistry::new());
        let mut reg = CommandRegistry::new();
        register_source_workspace_commands(
            &mut reg,
            platform,
            Arc::clone(&emulator),
            Arc::clone(&workspaces),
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

    #[cfg(unix)]
    #[tokio::test]
    async fn dropping_build_future_terminates_process_group() {
        let dir = TempDir::new().expect("tempdir");
        let marker_pid_file = dir.path().join("dropped_child.pid");
        let script = dir.path().join("drop_hang.sh");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nsleep 30 &\necho $! > \"{}\"\nwait\n",
                marker_pid_file.display()
            ),
        )
        .expect("write script");

        let profile = BuildProfile {
            id: "drop-hang".into(),
            label: "Drop Hang".into(),
            command: "/bin/sh".into(),
            args: vec![script.to_string_lossy().into_owned()],
            artifact_rel_path: "out.gba".into(),
            timeout_secs: 30,
        };

        let mut fut = Box::pin(run_sandboxed_build(
            dir.path(),
            &profile,
            Some(Duration::from_secs(30)),
            CancellationToken::new(),
        ));

        // Poll until the spawned script has written its grandchild PID to disk.
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut grandchild_pid = None;
        while Instant::now() < deadline {
            tokio::select! {
                _ = &mut fut => panic!("build future unexpectedly finished"),
                () = tokio::time::sleep(Duration::from_millis(25)) => {
                    if let Ok(text) = fs::read_to_string(&marker_pid_file) {
                        if let Ok(pid) = text.trim().parse::<libc::pid_t>() {
                            grandchild_pid = Some(pid);
                            break;
                        }
                    }
                }
            }
        }
        let pid = grandchild_pid.expect("grandchild pid should be written before drop");

        // Drop the in-flight future without cancelling the token or hitting timeout.
        drop(fut);

        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_process_exited(pid, "dropped build future");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn verbose_build_over_capture_limit_succeeds_without_sigpipe() {
        let dir = TempDir::new().expect("tempdir");
        let script = dir.path().join("verbose.sh");
        // Emit ~1.5 MiB to stdout (exceeding MAX_OUTPUT_BYTES = 1 MiB) and exit 0.
        fs::write(
            &script,
            "#!/bin/sh\nset -e\ndd if=/dev/zero bs=4096 count=384 2>/dev/null | tr '\\0' 'A'\n",
        )
        .expect("write verbose script");

        let profile = BuildProfile {
            id: "verbose".into(),
            label: "Verbose Build".into(),
            command: "/bin/sh".into(),
            args: vec![script.to_string_lossy().into_owned()],
            artifact_rel_path: "out.gba".into(),
            timeout_secs: 15,
        };

        let result = run_sandboxed_build(dir.path(), &profile, None, CancellationToken::new())
            .await
            .expect("verbose build result");
        assert!(
            result.succeeded,
            "verbose build should exit 0 without SIGPIPE; exit={:?}, stderr={}",
            result.exit_code, result.stderr
        );
        assert_eq!(result.exit_code, Some(0));
        assert_eq!(result.stdout.len(), MAX_OUTPUT_BYTES);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn timeout_applies_while_draining_pipes_held_by_background_descendant() {
        let dir = TempDir::new().expect("tempdir");
        let marker_pid_file = dir.path().join("pipe_holder.pid");
        let script = dir.path().join("orphan_pipe.sh");
        // Spawn a background child that keeps stdout open, then immediately exit 0.
        fs::write(
            &script,
            format!(
                "#!/bin/sh\n(sleep 30) &\necho $! > \"{}\"\necho 'parent done'\nexit 0\n",
                marker_pid_file.display()
            ),
        )
        .expect("write orphan pipe script");

        let profile = BuildProfile {
            id: "orphan-pipe".into(),
            label: "Orphan Pipe Build".into(),
            command: "/bin/sh".into(),
            args: vec![script.to_string_lossy().into_owned()],
            artifact_rel_path: "out.gba".into(),
            timeout_secs: 1,
        };

        let start = Instant::now();
        let result = run_sandboxed_build(
            dir.path(),
            &profile,
            Some(Duration::from_millis(300)),
            CancellationToken::new(),
        )
        .await
        .expect("orphan pipe build result");

        assert!(result.timed_out);
        assert!(!result.succeeded);
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(result
            .diagnostics
            .iter()
            .any(|d| d.code == "BUILD_TIMEOUT" && d.severity == DiagnosticSeverity::Error));

        if let Ok(pid_text) = fs::read_to_string(&marker_pid_file) {
            if let Ok(pid) = pid_text.trim().parse::<libc::pid_t>() {
                tokio::time::sleep(Duration::from_millis(50)).await;
                assert_process_exited(pid, "pipe-drain timeout");
            }
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn concurrent_builds_on_same_workspace_execute_serially_without_clobbering() {
        let data_dir = TempDir::new().expect("data dir");
        let ws_dir = TempDir::new().expect("ws dir");
        let base_rom = build_homebrew_rom();
        let rom_a = make_variant_homebrew_rom(b"CARTRIDGE_AA");
        let rom_b = make_variant_homebrew_rom(b"CARTRIDGE_BB");
        let sha_a = rom_sha256_hex(&rom_a);
        let sha_b = rom_sha256_hex(&rom_b);

        let (reg, ctx, _emulator, workspaces) =
            setup_workspace_runtime(data_dir.path(), &base_rom).await;

        fs::write(ws_dir.path().join("rom_a.bin"), &rom_a).expect("write rom_a");
        fs::write(ws_dir.path().join("rom_b.bin"), &rom_b).expect("write rom_b");

        // Atomic mkdir lock detector: fails with exit 1 if two builds overlap in the workspace.
        let build_script = ws_dir.path().join("serial_build.sh");
        fs::write(
            &build_script,
            "#!/bin/sh\nset -e\nmkdir build_active_lock\ntrap 'rmdir build_active_lock' EXIT\nsleep 0.2\nmkdir -p build\ncp \"$1\" build/game.gba\n",
        )
        .expect("write serial build script");

        workspaces
            .register_workspace(
                "proj-src",
                ws_dir.path().to_path_buf(),
                vec![
                    BuildProfile {
                        id: "build-a".into(),
                        label: "Build A".into(),
                        command: "/bin/sh".into(),
                        args: vec![
                            build_script.to_string_lossy().into_owned(),
                            "rom_a.bin".into(),
                        ],
                        artifact_rel_path: "build/game.gba".into(),
                        timeout_secs: 15,
                    },
                    BuildProfile {
                        id: "build-b".into(),
                        label: "Build B".into(),
                        command: "/bin/sh".into(),
                        args: vec![
                            build_script.to_string_lossy().into_owned(),
                            "rom_b.bin".into(),
                        ],
                        artifact_rel_path: "build/game.gba".into(),
                        timeout_secs: 15,
                    },
                ],
            )
            .expect("register workspace");

        let fut_a = reg.dispatch(
            "workspace_build",
            json!({"project_id": "proj-src", "profile_id": "build-a", "reload_emulator": false}),
            &ctx,
        );
        let fut_b = reg.dispatch(
            "workspace_build",
            json!({"project_id": "proj-src", "profile_id": "build-b", "reload_emulator": false}),
            &ctx,
        );
        let (res_a, res_b) = tokio::join!(fut_a, fut_b);
        let out_a: WorkspaceBuildResult =
            serde_json::from_value(res_a.expect("build-a dispatch")).expect("deserialize a");
        let out_b: WorkspaceBuildResult =
            serde_json::from_value(res_b.expect("build-b dispatch")).expect("deserialize b");

        assert!(
            out_a.succeeded && out_b.succeeded,
            "overlapping builds clobbered each other: a={out_a:?}, b={out_b:?}"
        );
        assert_eq!(out_a.artifact_sha256.as_deref(), Some(sha_a.as_str()));
        assert_eq!(out_b.artifact_sha256.as_deref(), Some(sha_b.as_str()));
        assert_ne!(out_a.committed_rev, out_b.committed_rev);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn retained_registry_handle_from_register_all_enables_workspace_build() {
        let data_dir = TempDir::new().expect("data dir");
        let ws_dir = TempDir::new().expect("ws dir");
        let base_rom = build_homebrew_rom();
        let built_rom = make_variant_homebrew_rom(b"CARTRIDGE_R1");
        let built_sha = rom_sha256_hex(&built_rom);

        let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
        let store = ProjectStore::open(data_dir.path(), Arc::new(MustOpen(Arc::clone(&platform))))
            .expect("open store");
        let events = EventBus::default();
        let writer = ProjectWriter::spawn(store, events.clone()).expect("spawn writer");
        writer
            .create_project("proj-retained", "Retained Registry", &base_rom)
            .await
            .expect("create project");
        let emulator =
            Arc::new(EmulatorService::spawn(Arc::new(MemorySaveStore)).expect("spawn emulator"));
        let workspaces = Arc::new(SourceWorkspaceRegistry::new());
        let mut reg = CommandRegistry::new();
        crate::runtime::register_all_commands_with_workspaces(
            &mut reg,
            platform,
            crate::runtime::entities::AdapterCatalog::new(vec![]),
            data_dir.path().join("patches"),
            emulator,
            Arc::clone(&workspaces),
        )
        .expect("register all commands with retained workspace registry");

        let mut caps = BTreeSet::new();
        caps.insert(CapabilityKind::SourceBuild.as_str().to_string());
        let ctx = CommandContext {
            caller: CallerKind::Ui,
            active_capabilities: caps,
            writer,
            events,
        };

        // Before local registration/approval through the retained handle, build is rejected.
        let err = reg
            .dispatch(
                "workspace_build",
                json!({"project_id": "proj-retained", "profile_id": "local"}),
                &ctx,
            )
            .await
            .expect_err("unregistered workspace must fail");
        assert!(matches!(err, RuntimeError::InvalidParams(_)));

        fs::write(ws_dir.path().join("out.bin"), &built_rom).expect("write staged");
        let script = ws_dir.path().join("build.sh");
        fs::write(
            &script,
            "#!/bin/sh\nmkdir -p build\ncp out.bin build/game.gba\n",
        )
        .expect("write script");

        // Register workspace and approve profile via the retained handle.
        workspaces
            .register_workspace("proj-retained", ws_dir.path().to_path_buf(), vec![])
            .expect("register workspace");
        workspaces
            .approve_profile(
                "proj-retained",
                BuildProfile {
                    id: "local".into(),
                    label: "Local Profile".into(),
                    command: "/bin/sh".into(),
                    args: vec![script.to_string_lossy().into_owned()],
                    artifact_rel_path: "build/game.gba".into(),
                    timeout_secs: 15,
                },
            )
            .expect("approve profile");

        let val = reg
            .dispatch(
                "workspace_build",
                json!({"project_id": "proj-retained", "profile_id": "local"}),
                &ctx,
            )
            .await
            .expect("workspace_build should succeed after local approval");
        let result: WorkspaceBuildResult = serde_json::from_value(val).expect("deserialize result");
        assert!(result.succeeded);
        assert_eq!(result.artifact_sha256.as_deref(), Some(built_sha.as_str()));
        assert_eq!(result.committed_rev, Some(1));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn clean_exit_terminates_detached_background_descendant_with_redirected_stdio() {
        let dir = TempDir::new().expect("tempdir");
        let marker_pid_file = dir.path().join("detached_child.pid");
        let script = dir.path().join("detach_and_exit.sh");
        // Spawn a background descendant with stdio redirected so pipes reach EOF on parent exit.
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nsleep 30 </dev/null >/dev/null 2>&1 &\necho $! > \"{}\"\nexit 0\n",
                marker_pid_file.display()
            ),
        )
        .expect("write detach script");

        let profile = BuildProfile {
            id: "detach".into(),
            label: "Detach Build".into(),
            command: "/bin/sh".into(),
            args: vec![script.to_string_lossy().into_owned()],
            artifact_rel_path: "out.gba".into(),
            timeout_secs: 15,
        };

        let result = run_sandboxed_build(dir.path(), &profile, None, CancellationToken::new())
            .await
            .expect("detached build result");
        assert!(result.succeeded);
        assert_eq!(result.exit_code, Some(0));

        let pid: libc::pid_t = fs::read_to_string(&marker_pid_file)
            .expect("read detached pid")
            .trim()
            .parse()
            .expect("parse detached pid");
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_process_exited(pid, "clean exit detached descendant cleanup");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn shutdown_active_builds_terminates_in_flight_build_process_group() {
        let data_dir = TempDir::new().expect("data dir");
        let ws_dir = TempDir::new().expect("ws dir");
        let base_rom = build_homebrew_rom();
        let (reg, ctx, _emulator, workspaces) =
            setup_workspace_runtime(data_dir.path(), &base_rom).await;

        let marker_pid_file = ws_dir.path().join("shutdown_child.pid");
        let script = ws_dir.path().join("long_build.sh");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nsleep 30 &\necho $! > \"{}\"\nwait\n",
                marker_pid_file.display()
            ),
        )
        .expect("write long build script");

        workspaces
            .register_workspace(
                "proj-src",
                ws_dir.path().to_path_buf(),
                vec![BuildProfile {
                    id: "long".into(),
                    label: "Long Build".into(),
                    command: "/bin/sh".into(),
                    args: vec![script.to_string_lossy().into_owned()],
                    artifact_rel_path: "build/game.gba".into(),
                    timeout_secs: 30,
                }],
            )
            .expect("register workspace");

        let reg_clone = Arc::clone(&reg);
        let ctx_clone = ctx.clone();
        let build_task = tokio::spawn(async move {
            reg_clone
                .dispatch(
                    "workspace_build",
                    json!({"project_id": "proj-src", "profile_id": "long", "reload_emulator": false}),
                    &ctx_clone,
                )
                .await
        });

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut grandchild_pid = None;
        while Instant::now() < deadline {
            if let Ok(text) = fs::read_to_string(&marker_pid_file) {
                if let Ok(pid) = text.trim().parse::<libc::pid_t>() {
                    grandchild_pid = Some(pid);
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let pid = grandchild_pid.expect("grandchild pid should appear while build is running");

        workspaces.shutdown_active_builds();

        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_process_exited(pid, "shutdown_active_builds");

        let _ = tokio::time::timeout(Duration::from_secs(2), build_task).await;
    }

    #[cfg(unix)]
    #[test]
    fn apply_file_patches_preserves_existing_file_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = TempDir::new().expect("tempdir");
        let script = dir.path().join("build.sh");
        fs::write(&script, b"#!/bin/sh\necho old\n").expect("write script");
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod 755");
        let orig_sha = sha256_hex(b"#!/bin/sh\necho old\n");

        apply_file_patches(
            dir.path(),
            &[FilePatch {
                rel_path: "build.sh".into(),
                expected_sha256: Some(orig_sha),
                content: b"#!/bin/sh\necho new\n".to_vec(),
            }],
        )
        .expect("patch executable script");

        let mode = fs::metadata(&script)
            .expect("stat patched script")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o755);
        assert_eq!(fs::read(&script).expect("read"), b"#!/bin/sh\necho new\n");
    }
}
