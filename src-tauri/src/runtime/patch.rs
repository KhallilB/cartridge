//! `patch_export` and `patch_apply_propose`: BPS files in and out of a project.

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
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyParams {
    id: String,
    project_id: String,
    request_id: String,
    source_rev: i64,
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
    // One export at a time: encoding a 32 MiB ROM needs about 350 MiB of working memory.
    let export_slot = Arc::new(Semaphore::new(1));
    add(
        reg,
        "patch_export",
        "Export a committed revision as a verified .bps patch against the project's base ROM",
        RiskLevel::Control,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["project_id", "base_sha256", "target_rev", "dest_handle"],
            "properties": {
                "project_id": {"type": "string", "minLength": 1},
                "base_sha256": {"type": "string", "minLength": 64, "maxLength": 64},
                "target_rev": {"type": "integer", "minimum": 0},
                "dest_handle": {"type": "string", "minLength": 1}
            }
        }),
        move |p, c| {
            let (root, slot) = (export_root.clone(), Arc::clone(&export_slot));
            async move {
                let r: ExportParams = parse(p)?;
                let file =
                    PatchFile::resolve(&root, &r.project_id, &r.dest_handle, trust(&c.caller))?;
                let permit = slot
                    .acquire_owned()
                    .await
                    .map_err(|e| RuntimeError::Internal(e.to_string()))?;
                let target_sha256 = c
                    .writer
                    .list_revisions(&r.project_id)
                    .await?
                    .into_iter()
                    .find(|row| row.rev == r.target_rev)
                    .ok_or(Pe::NotFound)?
                    .blob_sha256;
                let (_, _, target, base) = c
                    .writer
                    .read_project_revision(&r.project_id, Some(r.target_rev))
                    .await?;
                let exported = blocking(move || {
                    // Held here so a timed-out caller cannot free the slot early.
                    let _permit = permit;
                    let base = base.as_deref().unwrap_or(&target);
                    let patch = encode_verified(base, &r.base_sha256, &target, &target_sha256)?;
                    file.write_new(&patch)?;
                    Ok(ExportedPatch {
                        project_id: r.project_id,
                        target_rev: r.target_rev,
                        target_sha256,
                        path: file.path().to_path_buf(),
                        size: patch.len(),
                    })
                })
                .await?;
                to_json(&exported)
            }
        },
    )?;

    add(
        reg,
        "patch_apply_propose",
        "Stage a .bps patch made for the project's head revision as a pending proposal",
        RiskLevel::StageProposal,
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["id", "project_id", "request_id", "source_rev", "patch_handle"],
            "properties": {
                "id": {"type": "string", "minLength": 1},
                "project_id": {"type": "string", "minLength": 1},
                "request_id": {"type": "string", "minLength": 1},
                "source_rev": {"type": "integer", "minimum": 0},
                "patch_handle": {"type": "string", "minLength": 1}
            }
        }),
        move |p, c| {
            let (platform, catalog) = (Arc::clone(&platform), catalog.clone());
            let root = patch_root.clone();
            async move {
                let r: ApplyParams = parse(p)?;
                let file =
                    PatchFile::resolve(&root, &r.project_id, &r.patch_handle, trust(&c.caller))?;
                let patch = blocking(move || file.read()).await?;
                let draft = PatchDraft {
                    id: r.id,
                    project_id: r.project_id,
                    request_id: r.request_id,
                    source_rev: r.source_rev,
                    patch,
                };
                to_json(&c.writer.propose_patch(draft, platform, catalog).await?)
            }
        },
    )
}

fn trust(caller: &CallerKind) -> HandleTrust {
    match caller {
        CallerKind::Ui => HandleTrust::LocalUi,
        CallerKind::McpAgent { .. } => HandleTrust::External,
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
