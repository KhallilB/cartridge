use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::asset::AssetSpec;
use super::game::{
    AuthoringDiagnostic, AuthoringMutation, EntityId, EntityRecord, EntitySummary, ProfileMatch,
};
use super::schema::{CapabilityDescriptor, CapabilityKind, EntitySchema};
use super::script::{ScriptProgram, ScriptVerbDescriptor};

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

/// Every problem found in one pass, never just the first.
pub type WorkspaceResult<T> = Result<T, Vec<AuthoringDiagnostic>>;

/// Read-only view of one workspace, including changes staged earlier in the same bundle.
/// Paths are relative to its root and use `/`. Implementations confine and bound every read.
pub trait WorkspaceFiles {
    /// `None` when there is no such file.
    fn read(&self, rel_path: &str) -> WorkspaceResult<Option<Arc<[u8]>>>;

    /// Names directly inside a folder, sorted; empty when there is no such folder.
    fn list(&self, rel_dir: &str) -> WorkspaceResult<Vec<String>>;

    fn exists(&self, rel_path: &str) -> bool;
}

/// Files one resource would change, and the id later resources use for its `$ref`.
/// Patches hold whole files and leave `expected_sha256` empty: runtime fills it from disk.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedFiles {
    pub resolved_id: String,
    pub patches: Vec<FilePatch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<AuthoringDiagnostic>,
}

/// A record that one part of a script's step means, however the step names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRecord {
    /// Where it is in the program, such as `/blocks/0/ops/0/actor`.
    pub at: String,
    pub schema_id: String,
    pub id: EntityId,
    /// By the record's own name, which can't come to mean another one.
    pub by_name: bool,
}

/// Layer 3 adapter for local GBA source/decomp/homebrew workspaces (ADR-0011).
/// Pure: it reads through `WorkspaceFiles` and never writes or starts a program.
pub trait SourceWorkspaceAdapter: Send + Sync {
    fn adapter_id(&self) -> &str;

    /// Fail-closed detection of a source workspace layout.
    fn detect(&self, files: &dyn WorkspaceFiles) -> ProfileMatch;

    /// Capabilities advertised for this workspace (including `CapabilityKind::SourceBuild`).
    fn capabilities(&self, files: &dyn WorkspaceFiles) -> Vec<CapabilityDescriptor>;

    /// Entity schemas exposed by this workspace.
    fn schemas(&self, files: &dyn WorkspaceFiles) -> WorkspaceResult<Vec<EntitySchema>>;

    /// List entities of `schema_id` in the workspace.
    fn list_entities(
        &self,
        files: &dyn WorkspaceFiles,
        schema_id: &str,
    ) -> WorkspaceResult<Vec<EntitySummary>>;

    /// Read one entity record from the workspace.
    fn read_entity(
        &self,
        files: &dyn WorkspaceFiles,
        schema_id: &str,
        id: &EntityId,
    ) -> WorkspaceResult<EntityRecord>;

    /// Every record of a schema; override to read what they share only once.
    fn read_entities(
        &self,
        files: &dyn WorkspaceFiles,
        schema_id: &str,
    ) -> WorkspaceResult<Vec<EntityRecord>> {
        let all = self.list_entities(files, schema_id)?.into_iter();
        all.map(|entity| self.read_entity(files, schema_id, &entity.id))
            .collect()
    }

    /// The one spelling of a field name that has aliases.
    fn canonical_field_name<'a>(&self, field: &'a str) -> &'a str {
        field
    }

    /// The one spelling of a schema id that has aliases.
    fn canonical_schema_id<'a>(&self, schema_id: &'a str) -> &'a str {
        schema_id
    }

    /// Script actions this workspace supports; empty by default (fail-closed).
    fn script_verbs(&self, _files: &dyn WorkspaceFiles) -> Vec<ScriptVerbDescriptor> {
        Vec::new()
    }

    /// Stage file changes for one record; fails closed unless overridden.
    fn stage_file_patches(
        &self,
        _files: &dyn WorkspaceFiles,
        mutation: &AuthoringMutation,
    ) -> WorkspaceResult<StagedFiles> {
        unsupported(mutation.required_capability(), mutation.schema_id())
    }

    /// Stage file changes for one script; fails closed unless overridden.
    fn stage_script(
        &self,
        _files: &dyn WorkspaceFiles,
        schema_id: &str,
        _id: Option<&EntityId>,
        _program: &ScriptProgram,
    ) -> WorkspaceResult<StagedFiles> {
        unsupported(CapabilityKind::ScriptEdit, schema_id)
    }

    /// The records a script's steps change; empty by default.
    fn step_records(
        &self,
        _files: &dyn WorkspaceFiles,
        _schema_id: &str,
        _id: Option<&EntityId>,
        _program: &ScriptProgram,
    ) -> WorkspaceResult<Vec<StepRecord>> {
        Ok(Vec::new())
    }

    /// Stage file changes for one picture; fails closed unless overridden.
    fn stage_asset(
        &self,
        _files: &dyn WorkspaceFiles,
        schema_id: &str,
        _id: Option<&EntityId>,
        _spec: &AssetSpec,
    ) -> WorkspaceResult<StagedFiles> {
        unsupported(CapabilityKind::AssetImport, schema_id)
    }

    /// Suggested build profiles discovered in the workspace; still require local approval.
    fn suggested_build_profiles(&self, _files: &dyn WorkspaceFiles) -> Vec<BuildProfile> {
        Vec::new()
    }
}

fn unsupported<T>(capability: CapabilityKind, resource: &str) -> WorkspaceResult<T> {
    Err(vec![AuthoringDiagnostic::unsupported_capability(
        capability, resource,
    )])
}

#[cfg(test)]
#[path = "workspace_tests.rs"]
mod tests;
