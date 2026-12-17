use std::sync::Arc;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use tokio::sync::{mpsc, oneshot};

use crate::persistence::store::{
    NewProposal, PersistenceError as Pe, Project, ProjectStore, Proposal, Revision, StoreResult,
    StoredEvent,
};
use crate::runtime::registry::RuntimeError;
use crate::sdk::BytePatch;

/// Runtime-owned Unix timestamp source (seconds) for expiry and commit checks.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

type WriteOp = Box<dyn FnOnce(&mut ProjectStore) + Send>;

/// Async handle to the dedicated single-writer `ProjectStore` worker thread.
#[derive(Clone)]
pub struct ProjectWriter {
    tx: mpsc::Sender<WriteOp>,
    clock: Clock,
}

impl ProjectWriter {
    pub fn spawn(store: ProjectStore) -> StoreResult<Self> {
        Self::spawn_with_clock(store, system_clock())
    }

    pub fn spawn_with_clock(mut store: ProjectStore, clock: Clock) -> StoreResult<Self> {
        let (tx, mut rx) = mpsc::channel::<WriteOp>(64);
        thread::Builder::new()
            .name("cartridge-writer".into())
            .spawn(move || {
                while let Some(op) = rx.blocking_recv() {
                    op(&mut store);
                }
            })?;
        Ok(Self { tx, clock })
    }

    async fn exec<T: Send + 'static>(
        &self,
        op: impl FnOnce(&mut ProjectStore) -> StoreResult<T> + Send + 'static,
    ) -> Result<T, RuntimeError> {
        let (tx, rx) = oneshot::channel();
        let job: WriteOp = Box::new(move |store| {
            let _ = tx.send(op(store));
        });
        self.tx
            .send(job)
            .await
            .map_err(|_| RuntimeError::WriterUnavailable)?;
        rx.await
            .map_err(|_| RuntimeError::WriterUnavailable)?
            .map_err(RuntimeError::Persistence)
    }

    pub async fn create_project(
        &self,
        id: &str,
        title: &str,
        rom: &[u8],
    ) -> Result<Project, RuntimeError> {
        let (id, title, rom) = (id.to_owned(), title.to_owned(), rom.to_vec());
        self.exec(move |s| s.create_project(&id, &title, &rom))
            .await
    }

    pub async fn propose(&self, p: NewProposal) -> Result<Proposal, RuntimeError> {
        self.exec(move |s| s.propose(p)).await
    }

    /// Materializes staged `BytePatch`es onto the verified head ROM and commits atomically.
    pub async fn commit_proposal(
        &self,
        pid: &str,
        prop_id: &str,
    ) -> Result<Revision, RuntimeError> {
        let (pid, prop_id, clock) = (pid.to_owned(), prop_id.to_owned(), Arc::clone(&self.clock));
        self.exec(move |s| commit_staged(s, &pid, &prop_id, clock()))
            .await
    }

    pub async fn reject_proposal(
        &self,
        pid: &str,
        prop_id: &str,
        reason: &str,
    ) -> Result<Proposal, RuntimeError> {
        let (pid, prop_id, reason) = (pid.to_owned(), prop_id.to_owned(), reason.to_owned());
        self.exec(move |s| s.reject_proposal(&pid, &prop_id, &reason))
            .await
    }

    pub async fn undo_to_revision(
        &self,
        pid: &str,
        target: i64,
        expected: i64,
    ) -> Result<Revision, RuntimeError> {
        let pid = pid.to_owned();
        self.exec(move |s| s.undo_to_revision(&pid, target, expected))
            .await
    }

    pub async fn get_project(&self, pid: &str) -> Result<Project, RuntimeError> {
        let pid = pid.to_owned();
        self.exec(move |s| s.get_project(&pid)).await
    }

    pub async fn list_revisions(&self, pid: &str) -> Result<Vec<Revision>, RuntimeError> {
        let pid = pid.to_owned();
        self.exec(move |s| s.list_revisions(&pid)).await
    }

    pub async fn get_proposal(&self, pid: &str, prop_id: &str) -> Result<Proposal, RuntimeError> {
        let (pid, prop_id) = (pid.to_owned(), prop_id.to_owned());
        self.exec(move |s| s.get_proposal(&pid, &prop_id)).await
    }

    pub async fn list_events_after(
        &self,
        pid: &str,
        after_seq: i64,
    ) -> Result<Vec<StoredEvent>, RuntimeError> {
        let pid = pid.to_owned();
        self.exec(move |s| s.list_events_after(&pid, after_seq))
            .await
    }
}

fn commit_staged(
    store: &mut ProjectStore,
    pid: &str,
    prop_id: &str,
    now: i64,
) -> StoreResult<Revision> {
    let prop = store.get_proposal(pid, prop_id)?;
    if prop.status != "pending" {
        return Err(Pe::ProposalAlreadyConsumed {
            status: prop.status,
        });
    }
    if prop.expires_at <= now {
        return Err(Pe::ProposalExpired);
    }
    let proj = store.get_project(pid)?;
    if prop.expected_revision != proj.head_rev {
        return Err(Pe::RevisionConflict {
            expected: prop.expected_revision,
            observed: proj.head_rev,
        });
    }
    let head_rev = store
        .list_revisions(pid)?
        .into_iter()
        .find(|r| r.rev == proj.head_rev)
        .ok_or(Pe::NotFound)?;
    let patches: Vec<BytePatch> = serde_json::from_str(&prop.patch_json)
        .map_err(|e| Pe::InvalidInput(format!("invalid staged patches: {e}")))?;
    let mut rom = store.blobs().read_verified(&head_rev.blob_sha256)?;
    apply_patches(&mut rom, &patches)?;
    store.commit_proposal(pid, prop_id, &rom, now)
}

fn apply_patches(rom: &mut [u8], patches: &[BytePatch]) -> StoreResult<()> {
    if patches.is_empty() {
        return Err(Pe::InvalidInput("proposal contains no patches".into()));
    }
    let rom_len = rom.len();
    for patch in patches {
        if patch.bytes.is_empty() {
            return Err(Pe::InvalidInput("patch bytes must be non-empty".into()));
        }
        let end = patch
            .offset
            .checked_add(patch.bytes.len())
            .ok_or_else(|| Pe::InvalidInput("patch offset overflow".into()))?;
        let target = rom.get_mut(patch.offset..end).ok_or_else(|| {
            Pe::InvalidInput(format!(
                "patch 0x{:X}..0x{:X} exceeds ROM size {}",
                patch.offset, end, rom_len
            ))
        })?;
        target.copy_from_slice(&patch.bytes);
    }
    Ok(())
}

fn system_clock() -> Clock {
    Arc::new(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_secs()).ok())
            .unwrap_or(0)
    })
}
