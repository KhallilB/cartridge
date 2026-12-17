use std::thread;

use tokio::sync::{mpsc, oneshot};

use crate::persistence::store::{
    NewProposal, Project, ProjectStore, Proposal, Revision, StoreResult, StoredEvent,
};
use crate::runtime::registry::RuntimeError;

type WriteOp = Box<dyn FnOnce(&mut ProjectStore) + Send>;

/// Async handle to the dedicated single-writer `ProjectStore` worker thread.
#[derive(Clone)]
pub struct ProjectWriter {
    tx: mpsc::Sender<WriteOp>,
}

impl ProjectWriter {
    pub fn spawn(mut store: ProjectStore) -> StoreResult<Self> {
        let (tx, mut rx) = mpsc::channel::<WriteOp>(64);
        thread::Builder::new()
            .name("cartridge-writer".into())
            .spawn(move || {
                while let Some(op) = rx.blocking_recv() {
                    op(&mut store);
                }
            })?;
        Ok(Self { tx })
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

    pub async fn commit_proposal(
        &self,
        pid: &str,
        prop_id: &str,
        rom: &[u8],
        now: i64,
    ) -> Result<Revision, RuntimeError> {
        let (pid, prop_id, rom) = (pid.to_owned(), prop_id.to_owned(), rom.to_vec());
        self.exec(move |s| s.commit_proposal(&pid, &prop_id, &rom, now))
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
