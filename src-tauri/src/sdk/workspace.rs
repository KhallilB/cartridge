use std::path::Path;

use serde::{Deserialize, Serialize};

use super::game::{
    AdapterError, AuthoringDiagnostic, EntityId, EntityRecord, EntitySummary, ProfileMatch,
    StagedEdit,
};
use super::schema::{CapabilityDescriptor, EntitySchema};

/// Default timeout for a sandboxed workspace build subprocess.
pub const DEFAULT_BUILD_TIMEOUT_SECS: u64 = 60;

const fn default_build_timeout_secs() -> u64 {
    DEFAULT_BUILD_TIMEOUT_SECS
}

/// Pure file-level patch intent staged by a `SourceWorkspaceAdapter`; only runtime writes disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilePatch {
    pub rel_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_sha256: Option<String>,
    pub content: Vec<u8>,
}

/// Locally approved external build command for a source-backed GBA workspace (ADR-0011).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildProfile {
    pub id: String,
    pub label: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub artifact_rel_path: String,
    #[serde(default = "default_build_timeout_secs")]
    pub timeout_secs: u64,
}

/// Structured result returned by a sandboxed workspace build invocation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceBuildResult {
    pub profile_id: String,
    pub succeeded: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub cancelled: bool,
    pub duration_ms: u64,
    pub stdout: String,
    pub stderr: String,
    #[serde(default)]
    pub diagnostics: Vec<AuthoringDiagnostic>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub committed_rev: Option<i64>,
    pub emulator_reloaded: bool,
}

/// Layer 3 adapter for local GBA source/decomp/homebrew workspaces (ADR-0011).
/// Binary ROM projects never use this trait and remain 100% zero-sidecar.
pub trait SourceWorkspaceAdapter: Send + Sync {
    fn adapter_id(&self) -> &str;

    /// Fail-closed detection of a source workspace layout at `workspace_root`.
    fn detect(&self, workspace_root: &Path) -> ProfileMatch;

    /// Capabilities advertised for this workspace (including `CapabilityKind::SourceBuild`).
    fn capabilities(&self, workspace_root: &Path) -> Vec<CapabilityDescriptor>;

    /// Entity schemas exposed by this workspace.
    fn schemas(&self, workspace_root: &Path) -> Result<Vec<EntitySchema>, AdapterError>;

    /// List entities of `schema_id` in the workspace.
    fn list_entities(
        &self,
        workspace_root: &Path,
        schema_id: &str,
    ) -> Result<Vec<EntitySummary>, AdapterError>;

    /// Read one entity record from the workspace.
    fn read_entity(
        &self,
        workspace_root: &Path,
        schema_id: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError>;

    /// Stage file-level patches for an entity edit without writing to disk.
    fn stage_file_patches(
        &self,
        workspace_root: &Path,
        edit: &StagedEdit,
    ) -> Result<Vec<FilePatch>, AdapterError>;

    /// Suggested build profiles discovered in the workspace; still require local approval.
    fn suggested_build_profiles(&self, _workspace_root: &Path) -> Vec<BuildProfile> {
        Vec::new()
    }
}
