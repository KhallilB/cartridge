//! `patch_export` and `patch_apply_propose`: BPS files in and out of a project.

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Semaphore;

use crate::persistence::patch::{encode_verified, HandleTrust, PatchFile};
use crate::persistence::store::{PersistenceError as Pe, StoreResult};
use crate::runtime::entities::AdapterCatalog;
use crate::runtime::registry::{
    add, parse, to_json, CallerKind, CommandRegistry, RiskLevel, RuntimeError,
};
use crate::runtime::writer::PatchDraft;
use crate::sdk::PlatformAdapter;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExportedPatch {
    pub project_id: String,
    pub target_rev: i64,
    pub target_sha256: String,
    pub path: PathBuf,
    pub size: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportParams {
    project_id: String,
    base_sha256: String,
    target_rev: i64,
    dest_handle: String,
    #[serde(default)]
    replace_existing: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyParams {
    id: String,
    project_id: String,
    request_id: String,
    source_rev: i64,
    expected_revision: i64,
    patch_handle: String,
}

/// `patch_root` holds one folder per project for patches named by a bare handle.
pub fn register_patch_commands(
    reg: &mut CommandRegistry,
    platform: Arc<dyn PlatformAdapter>,
    catalog: AdapterCatalog,
    patch_root: PathBuf,
) -> Result<(), RuntimeError> {
    let export_root = patch_root.clone();
    let export_slot = JobSlot::new();
    let import_slot = export_slot.clone();
    add(
        reg,
        "patch_export",
        "Save one version as a .bps patch for the original game, after checking that it works.",
        RiskLevel::Control,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id", "base_sha256", "target_rev", "dest_handle"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "base_sha256": {"type": "string", "minLength": 64, "maxLength": 64},
                "target_rev": {"type": "integer", "minimum": 0},
                "dest_handle": {"type": "string", "minLength": 1},
                "replace_existing": {
                    "type": "boolean",
                    "description": "Only the app can set this, after the person confirms replacing the file"
                }
            }
        }),
        move |p, c| {
            let (root, slot) = (export_root.clone(), export_slot.clone());
            async move {
                let r: ExportParams = parse(p)?;
                if r.replace_existing && c.caller != CallerKind::Ui {
                    return Err(RuntimeError::InvalidParams(
                        "Only the person can replace a patch that exists, in Cartridge".into(),
                    ));
                }
                let file =
                    PatchFile::resolve(&root, &r.project_id, &r.dest_handle, trust(&c.caller))?;
                let writer = c.writer.clone();
                slot.run(async move {
                    let target_sha256 = writer
                        .list_revisions(&r.project_id)
                        .await?
                        .into_iter()
                        .find(|row| row.rev == r.target_rev)
                        .ok_or(Pe::NotFound)?
                        .blob_sha256;
                    let (_, _, target, base) = writer
                        .read_project_revision(&r.project_id, Some(r.target_rev))
                        .await?;
                    let (exported, staged) = blocking(move || {
                        let base = base.as_deref().unwrap_or(&target);
                        let patch = encode_verified(base, &r.base_sha256, &target, &target_sha256)?;
                        let staged = if r.replace_existing {
                            Some(file.stage(&patch)?)
                        } else {
                            file.write_new(&patch)?;
                            None
                        };
                        let exported = ExportedPatch {
                            project_id: r.project_id,
                            target_rev: r.target_rev,
                            target_sha256,
                            path: file.path().to_path_buf(),
                            size: patch.len(),
                        };
                        Ok((exported, staged))
                    })
                    .await?;
                    writer
                        .pin_export_checkpoint(&exported.project_id, exported.target_rev)
                        .await?;
                    // Last, so no earlier failure can cost the user the old file.
                    if let Some(staged) = staged {
                        blocking(move || staged.replace()).await?;
                    }
                    to_json(&exported)
                })
                .await
            }
        },
    )?;

    add(
        reg,
        "patch_apply_propose",
        "Suggest applying a .bps patch. source_rev is the version it was made for: 0 if it was made for the original game. Approving it replaces every change made after that version. Give a file name. If the file is missing, the error says which folder to put it in.",
        RiskLevel::StageProposal,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["id", "project_id", "request_id", "source_rev", "expected_revision", "patch_handle"],
            "properties": {
                "id": {"type": "string", "minLength": 1},
                "project_id": {"type": "string", "minLength": 1},
                "request_id": {"type": "string", "minLength": 1},
                "source_rev": {"type": "integer", "minimum": 0},
                "expected_revision": {"type": "integer", "minimum": 0},
                "patch_handle": {"type": "string", "minLength": 1}
            }
        }),
        move |p, c| {
            let (platform, catalog) = (Arc::clone(&platform), catalog.clone());
            let (root, slot) = (patch_root.clone(), import_slot.clone());
            async move {
                let r: ApplyParams = parse(p)?;
                let file =
                    PatchFile::resolve(&root, &r.project_id, &r.patch_handle, trust(&c.caller))?;
                let writer = c.writer.clone();
                slot.run(async move {
                let patch = blocking(move || file.read()).await?;
                let draft = PatchDraft {
                    id: r.id,
                    project_id: r.project_id,
                    request_id: r.request_id,
                    source_rev: r.source_rev,
                    expected_revision: r.expected_revision,
                    patch,
                };
                to_json(&writer.propose_patch(draft, platform, catalog).await?)
                }).await
            }
        },
    )
}

fn trust(caller: &CallerKind) -> HandleTrust {
    match caller {
        CallerKind::Ui => HandleTrust::LocalUi,
        CallerKind::McpAgent { .. } | CallerKind::EmbeddedAgent { .. } => HandleTrust::External,
    }
}

/// One job at a time: encoding a patch for a 32 MiB ROM needs about 350 MiB of working memory.
#[derive(Clone)]
pub(super) struct JobSlot(Arc<Semaphore>);

impl JobSlot {
    pub(super) fn new() -> Self {
        Self(Arc::new(Semaphore::new(1)))
    }

    /// Once started, `job` runs to completion even if the caller times out and stops waiting.
    pub(super) async fn run<T: Send + 'static>(
        self,
        job: impl Future<Output = Result<T, RuntimeError>> + Send + 'static,
    ) -> Result<T, RuntimeError> {
        let internal = |e: String| RuntimeError::Internal(format!("worker: {e}"));
        let permit = self.0.acquire_owned().await;
        let permit = permit.map_err(|e| internal(e.to_string()))?;
        let worker = tokio::spawn(async move {
            let _permit = permit;
            job.await
        });
        worker.await.map_err(|e| internal(e.to_string()))?
    }
}

async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> StoreResult<T> + Send + 'static,
) -> Result<T, RuntimeError> {
    tokio::task::spawn_blocking(job)
        .await
        .map_err(|e| RuntimeError::Internal(format!("patch worker: {e}")))?
        .map_err(RuntimeError::Persistence)
}

#[cfg(test)]
mod tests;
