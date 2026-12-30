use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Arc, RwLock, RwLockReadGuard};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{de::Error as _, Deserialize, Deserializer, Serialize};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::persistence::blobs::BlobStore;
use crate::persistence::patch::apply_to_source;
use crate::persistence::store::{
    Checkpoint, CheckpointKind, CheckpointListResponse, NewProposal, PersistenceError as Pe,
    Project, ProjectStore, Proposal, Revision, StoreResult, StoredEvent, BY_PROPOSAL,
    MAX_CHECKPOINT_LIST_BYTES, MAX_EVENTS_POLL_BYTES, MAX_PROJECT_LIST_BYTES,
};
use crate::runtime::entities::{AdapterCatalog, CatalogMatch};
use crate::runtime::events::{EventBus, StudioEventKind};
use crate::runtime::project::MAX_ROM_BYTES;
use crate::runtime::registry::RuntimeError;
use crate::sdk::{
    BaseProvenance, BytePatch, CapabilityDescriptor, CapabilityKind, FieldValue, PlatformAdapter,
    RomHeader, StagedEdit,
};

mod openable;
pub use openable::MustOpen;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerSummary {
    pub layer: u8,
    pub profile_id: Option<String>,
    pub profile_title: Option<String>,
    pub downgrade_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectListItem {
    #[serde(flatten)]
    pub project: Project,
    pub header: Option<RomHeader>,
    #[serde(flatten)]
    pub summary: LayerSummary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RomLibraryEntry {
    pub base_blob_sha256: String,
    pub project_count: usize,
    pub latest_created_at: i64,
    pub header: Option<RomHeader>,
    #[serde(flatten)]
    pub summary: LayerSummary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RomProbeResult {
    pub header: RomHeader,
    #[serde(flatten)]
    pub summary: LayerSummary,
    pub capabilities: Vec<CapabilityDescriptor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PagedList<T> {
    pub items: Vec<T>,
    pub total: usize,
    pub offset: usize,
    pub limit: usize,
    pub truncated: bool,
    pub next_offset: Option<usize>,
}

pub type ProjectListResponse = PagedList<ProjectListItem>;
pub type RomLibraryResponse = PagedList<RomLibraryEntry>;

pub(crate) fn probe_rom_bytes(
    rom: &[u8],
    platform: &dyn PlatformAdapter,
    catalog: &AdapterCatalog,
) -> Result<RomProbeResult, String> {
    let header = platform.probe_header(rom).map_err(|e| e.to_string())?;
    let base = Some(BaseProvenance {
        sha256: &header.sha256,
        rom,
    });
    let capabilities = catalog.resolve_capabilities(&header, rom, base);
    let summary = match catalog.match_rom(&header, rom, base) {
        CatalogMatch::Matched {
            profile_id, title, ..
        } => LayerSummary {
            layer: 2,
            profile_id: Some(profile_id),
            profile_title: Some(title),
            downgrade_reason: None,
        },
        CatalogMatch::Downgraded { reason } => LayerSummary {
            layer: 1,
            profile_id: None,
            profile_title: None,
            downgrade_reason: Some(reason),
        },
    };
    Ok(RomProbeResult {
        header,
        summary,
        capabilities,
    })
}

/// Typed staged payload serialized inside `proposals.patch_json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProposalPayload {
    BytePatches {
        patches: Vec<BytePatch>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        schema_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entity_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fields: Option<BTreeMap<String, FieldValue>>,
        /// What the patches change, by record. Only the patches are saved.
        #[serde(
            default,
            deserialize_with = "read_edits",
            skip_serializing_if = "Option::is_none"
        )]
        edits: Option<Vec<StagedEdit>>,
        /// The agent's own words for what a person will notice. Cartridge can't check them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        what_changes: Option<String>,
        /// What each patch is, in the patches' order.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parts: Option<Vec<PatchPart>>,
    },
    RevertToRevision {
        target_revision: i64,
    },
    /// Whole-ROM replacement, already stored as an immutable blob.
    ReplaceRom {
        blob_sha256: String,
        /// Revision the patch was applied to; anything committed after it is replaced.
        source_rev: i64,
        /// Bytes that differ from the revision this would replace.
        changed_bytes: usize,
        /// What the project can do today but not after this import.
        capabilities_lost: Vec<CapabilityKind>,
    },
    CheckpointPin {
        rev: i64,
        label: String,
    },
    CheckpointRewind {
        checkpoint_id: String,
    },
}

/// What an agent says one patch is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchPart {
    pub name: String,
    /// Its bytes are one whole number, lowest byte first.
    pub number: bool,
    pub can_be_negative: bool,
}

/// Only the latest version can be changed, so a suggestion for another could never be approved.
/// One already made may still be asked for again.
fn check_version(store: &ProjectStore, pid: &str, request_id: &str, rev: i64) -> StoreResult<()> {
    let latest = store.get_project(pid)?.head_rev;
    let is_it = |p: &Proposal| p.request_id == request_id && p.expected_revision == rev;
    if rev == latest || store.list_proposals(pid)?.iter().any(is_it) {
        return Ok(());
    }
    Err(Pe::RevisionConflict {
        expected: rev,
        observed: latest,
    })
}

fn version_of(store: &ProjectStore, pid: &str, rev: i64) -> StoreResult<Revision> {
    let latest = store.get_project(pid)?.head_rev;
    let versions = store.list_revisions(pid)?;
    let version = versions.into_iter().find(|r| r.rev == rev);
    version.ok_or(Pe::RevisionConflict {
        expected: rev,
        observed: latest,
    })
}

/// Nothing stores an empty list, so one means damage.
fn read_edits<'de, D: Deserializer<'de>>(stored: D) -> Result<Option<Vec<StagedEdit>>, D::Error> {
    let edits = Option::<Vec<StagedEdit>>::deserialize(stored)?;
    if edits.as_ref().is_some_and(Vec::is_empty) {
        return Err(D::Error::custom("edits must not be empty"));
    }
    Ok(edits)
}

/// Proposal ids are unique across projects. The length keeps `a` + `b-c` apart from `a-b` + `c`.
pub fn proposal_id(project_id: &str, request_id: &str) -> String {
    format!("prop-{}-{project_id}-{request_id}", project_id.len())
}

/// A patch made for `source_rev`, staged while the project head is `expected_revision`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchDraft {
    pub id: String,
    pub project_id: String,
    pub request_id: String,
    pub source_rev: i64,
    pub expected_revision: i64,
    pub patch: Vec<u8>,
}

/// A pending patch import and what the project could do if it were committed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StagedPatch {
    pub proposal: Proposal,
    pub candidate_sha256: String,
    pub capabilities: Vec<CapabilityDescriptor>,
}

/// Runtime-owned Unix timestamp source (seconds) for expiry and commit checks.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// One day. The version check, not this, keeps an old suggestion from saving over newer work.
pub const DEFAULT_PROPOSAL_TTL_SECS: i64 = 24 * 60 * 60;

/// Proposal metadata supplied by callers; `expires_at` is derived from the runtime clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposalDraft {
    pub id: String,
    pub project_id: String,
    pub request_id: String,
    pub expected_revision: i64,
    pub patch_json: String,
    /// The waiting suggestion this one takes the place of.
    pub replaces: Option<String>,
}

/// A project's versions, oldest first, and what naming some of them needs.
pub(super) struct History {
    pub(super) base_sha256: String,
    pub(super) blobs: BlobStore,
    pub(super) versions: Vec<Revision>,
    /// The newest version's first.
    pub(super) checkpoints: Vec<Checkpoint>,
    pub(super) wanted: Range<i64>,
    /// The stored suggestion behind each wanted version that has one.
    pub(super) made_by: BTreeMap<i64, String>,
}

type WriteOp = Box<dyn FnOnce(&mut ProjectStore, &EventBus) + Send>;

/// Ends one caller's use of the writer. Once `close` returns, nothing it queued can be saved.
#[derive(Clone, Default)]
pub struct WriteGate {
    closed: CancellationToken,
    running: Arc<RwLock<()>>,
}

impl WriteGate {
    /// Waits for whoever is inside, such as a job that is saving.
    pub fn close(&self) {
        self.closed.cancel();
        drop(self.running.write());
    }

    /// `None` once closed. `close` waits while the guard lives, and only `close` can lock this out.
    pub(crate) fn enter(&self) -> Option<RwLockReadGuard<'_, ()>> {
        let inside = self.running.try_read().ok()?;
        (!self.closed.is_cancelled()).then_some(inside)
    }

    pub(crate) async fn closed(&self) {
        self.closed.cancelled().await;
    }
}

/// Async handle to the dedicated single-writer `ProjectStore` worker thread.
#[derive(Clone)]
pub struct ProjectWriter {
    tx: mpsc::Sender<WriteOp>,
    clock: Clock,
    proposal_ttl_secs: i64,
    /// Never closes, except on a writer from `gated`.
    pub(crate) gate: WriteGate,
}

impl ProjectWriter {
    pub fn spawn(store: ProjectStore, events: EventBus) -> StoreResult<Self> {
        Self::spawn_with_clock(store, events, system_clock())
    }

    pub fn spawn_with_clock(
        mut store: ProjectStore,
        events: EventBus,
        clock: Clock,
    ) -> StoreResult<Self> {
        let (tx, mut rx) = mpsc::channel::<WriteOp>(64);
        thread::Builder::new()
            .name("cartridge-writer".into())
            .spawn(move || {
                while let Some(op) = rx.blocking_recv() {
                    op(&mut store, &events);
                }
            })?;
        Ok(Self {
            tx,
            clock,
            proposal_ttl_secs: DEFAULT_PROPOSAL_TTL_SECS,
            gate: WriteGate::default(),
        })
    }

    /// The same writer, for work that must end when `gate` closes.
    pub(crate) fn gated(&self, gate: &WriteGate) -> Self {
        Self {
            gate: gate.clone(),
            ..self.clone()
        }
    }

    async fn exec<T: Send + 'static>(
        &self,
        op: impl FnOnce(&mut ProjectStore, &EventBus) -> StoreResult<T> + Send + 'static,
    ) -> Result<T, RuntimeError> {
        let (tx, rx) = oneshot::channel();
        let gate = self.gate.clone();
        let job: WriteOp = Box::new(move |store, events| {
            if let Some(_open) = gate.enter() {
                let _ = tx.send(op(store, events));
            }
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
        self.exec(move |s, _| s.create_project(&id, &title, &rom))
            .await
    }

    /// Imports a ROM with an `"Initial import"` auto-checkpoint, then publishes.
    pub async fn import_project(
        &self,
        id: &str,
        title: &str,
        rom: Vec<u8>,
    ) -> Result<Project, RuntimeError> {
        let (id, title, clock) = (id.to_owned(), title.to_owned(), Arc::clone(&self.clock));
        self.exec(move |s, ev| {
            if s.get_project(&id).is_ok() {
                return Err(Pe::InvalidInput(format!("project '{id}' already exists")));
            }
            let (proj, chk) =
                s.create_project_with_checkpoint(&id, &title, &rom, "Initial import", clock())?;
            publish_after_commit(ev, &proj.id, StudioEventKind::ProjectOpened, &proj);
            publish_after_commit(ev, &proj.id, StudioEventKind::CheckpointPinned, &chk);
            Ok(proj)
        })
        .await
    }

    /// Creates a project from an existing verified base blob with zero duplicate blob writes.
    pub async fn create_project_from_base(
        &self,
        id: &str,
        title: &str,
        base_blob_sha256: &str,
        platform: Arc<dyn PlatformAdapter>,
        catalog: AdapterCatalog,
    ) -> Result<(Project, RomHeader, String, Vec<CapabilityDescriptor>), RuntimeError> {
        let (id, title, sha, clock) = (
            id.to_owned(),
            title.to_owned(),
            base_blob_sha256.to_owned(),
            Arc::clone(&self.clock),
        );
        self.exec(move |s, ev| {
            let rom = s.blobs().read_verified(&sha)?;
            let probe =
                probe_rom_bytes(&rom, platform.as_ref(), &catalog).map_err(Pe::InvalidInput)?;
            let (proj, chk) =
                s.create_project_from_verified_base(&id, &title, &sha, "Initial import", clock())?;
            publish_after_commit(ev, &proj.id, StudioEventKind::ProjectOpened, &proj);
            publish_after_commit(ev, &proj.id, StudioEventKind::CheckpointPinned, &chk);
            Ok((proj, probe.header, sha, probe.capabilities))
        })
        .await
    }

    pub async fn rename_project(&self, pid: &str, title: &str) -> Result<Project, RuntimeError> {
        let (pid, title, clock) = (pid.to_owned(), title.to_owned(), Arc::clone(&self.clock));
        self.exec(move |s, ev| {
            let proj = s.rename_project(&pid, &title, clock())?;
            publish_after_commit(ev, &proj.id, StudioEventKind::ProjectRenamed, &proj);
            Ok(proj)
        })
        .await
    }

    pub async fn delete_project(&self, pid: &str) -> Result<Project, RuntimeError> {
        let pid = pid.to_owned();
        self.exec(move |s, ev| {
            let proj = s.delete_project(&pid)?;
            publish_after_commit(ev, &proj.id, StudioEventKind::ProjectDeleted, &proj);
            Ok(proj)
        })
        .await
    }

    pub async fn probe_base_blob(
        &self,
        sha: &str,
        p: Arc<dyn PlatformAdapter>,
        cat: AdapterCatalog,
    ) -> Result<RomProbeResult, RuntimeError> {
        let sha = sha.to_owned();
        self.exec(move |s, _| {
            let rom = s.blobs().read_verified(&sha)?;
            probe_rom_bytes(&rom, p.as_ref(), &cat).map_err(Pe::InvalidInput)
        })
        .await
    }

    pub async fn list_projects_page(
        &self,
        off: usize,
        lim: usize,
        p: Arc<dyn PlatformAdapter>,
        cat: AdapterCatalog,
    ) -> Result<ProjectListResponse, RuntimeError> {
        self.exec(move |s, _| {
            let (rows, total) = s.list_projects_page(off, lim)?;
            let mut cache: BTreeMap<String, (Option<RomHeader>, LayerSummary)> = BTreeMap::new();
            let it = rows.into_iter().map(|project| {
                let sha = &project.base_blob_sha256;
                let (header, summary) = cache
                    .entry(sha.clone())
                    .or_insert_with(|| summarize_base(s, sha, p.as_ref(), &cat))
                    .clone();
                ProjectListItem {
                    project,
                    header,
                    summary,
                }
            });
            Ok(build_page(it, total, off, lim))
        })
        .await
    }

    pub async fn list_rom_library(
        &self,
        off: usize,
        lim: usize,
        p: Arc<dyn PlatformAdapter>,
        cat: AdapterCatalog,
    ) -> Result<RomLibraryResponse, RuntimeError> {
        self.exec(move |s, _| {
            let (groups, total) = s.list_distinct_base_blobs(off, lim)?;
            let it = groups.into_iter().map(|g| {
                let (header, summary) = summarize_base(s, &g.base_blob_sha256, p.as_ref(), &cat);
                RomLibraryEntry {
                    base_blob_sha256: g.base_blob_sha256,
                    project_count: g.project_count,
                    latest_created_at: g.latest_created_at,
                    header,
                    summary,
                }
            });
            Ok(build_page(it, total, off, lim))
        })
        .await
    }

    /// Verifies base/head blobs and ROM header, resolves capabilities, and publishes `ProjectOpened`.
    pub async fn open_project(
        &self,
        pid: &str,
        platform: Arc<dyn PlatformAdapter>,
        catalog: AdapterCatalog,
    ) -> Result<(Project, RomHeader, String, Vec<CapabilityDescriptor>), RuntimeError> {
        let pid = pid.to_owned();
        self.exec(move |s, events| {
            let proj = s.get_project(&pid)?;
            let head = head_revision(s, &proj)?;
            let base_rom = s.blobs().read_verified(&proj.base_blob_sha256)?;
            let head_rom_owned = if head.blob_sha256 == proj.base_blob_sha256 {
                None
            } else {
                Some(s.blobs().read_verified(&head.blob_sha256)?)
            };
            let head_rom = head_rom_owned.as_deref().unwrap_or(&base_rom);
            let header = platform
                .probe_header(head_rom)
                .map_err(|e| Pe::InvalidInput(e.to_string()))?;
            let caps = catalog.resolve_capabilities(
                &header,
                head_rom,
                Some(BaseProvenance {
                    sha256: &proj.base_blob_sha256,
                    rom: &base_rom,
                }),
            );
            publish_after_commit(events, &proj.id, StudioEventKind::ProjectOpened, &proj);
            Ok((proj, header, head.blob_sha256, caps))
        })
        .await
    }

    /// Pure read-only load of project metadata, verified head header, head SHA-256, and capabilities.
    pub async fn get_project_head(
        &self,
        pid: &str,
        platform: Arc<dyn PlatformAdapter>,
        catalog: AdapterCatalog,
    ) -> Result<(Project, RomHeader, String, Vec<CapabilityDescriptor>), RuntimeError> {
        let pid = pid.to_owned();
        self.exec(move |s, _| {
            let proj = s.get_project(&pid)?;
            let head = head_revision(s, &proj)?;
            let head_rom = s.blobs().read_verified(&head.blob_sha256)?;
            let base_rom_owned = if head.blob_sha256 == proj.base_blob_sha256 {
                None
            } else {
                Some(s.blobs().read_verified(&proj.base_blob_sha256)?)
            };
            let base_rom = base_rom_owned.as_deref().unwrap_or(&head_rom);
            let header = platform
                .probe_header(&head_rom)
                .map_err(|e| Pe::InvalidInput(e.to_string()))?;
            let caps = catalog.resolve_capabilities(
                &header,
                &head_rom,
                Some(BaseProvenance {
                    sha256: &proj.base_blob_sha256,
                    rom: base_rom,
                }),
            );
            Ok((proj, header, head.blob_sha256, caps))
        })
        .await
    }

    /// Reads project metadata, a verified revision blob, and (when distinct) the verified base blob.
    pub async fn read_project_revision(
        &self,
        pid: &str,
        rev: Option<i64>,
    ) -> Result<(Project, i64, Vec<u8>, Option<Vec<u8>>), RuntimeError> {
        let pid = pid.to_owned();
        self.exec(move |s, _| {
            let proj = s.get_project(&pid)?;
            let target_rev = rev.unwrap_or(proj.head_rev);
            let row = s
                .list_revisions(&pid)?
                .into_iter()
                .find(|r| r.rev == target_rev)
                .ok_or(Pe::NotFound)?;
            let bytes = s.blobs().read_verified(&row.blob_sha256)?;
            let base_bytes = if row.blob_sha256 == proj.base_blob_sha256 {
                None
            } else {
                Some(s.blobs().read_verified(&proj.base_blob_sha256)?)
            };
            Ok((proj, target_rev, bytes, base_bytes))
        })
        .await
    }

    pub async fn read_revision_blob(
        &self,
        pid: &str,
        rev: Option<i64>,
    ) -> Result<(i64, Vec<u8>), RuntimeError> {
        let pid = pid.to_owned();
        self.exec(move |s, _| {
            let proj = s.get_project(&pid)?;
            let target_rev = rev.unwrap_or(proj.head_rev);
            let row = s
                .list_revisions(&pid)?
                .into_iter()
                .find(|r| r.rev == target_rev)
                .ok_or(Pe::NotFound)?;
            let bytes = s.blobs().read_verified(&row.blob_sha256)?;
            Ok((target_rev, bytes))
        })
        .await
    }

    /// Reads a project and two verified revision blobs; the second is `None` if both are identical.
    pub async fn read_revision_pair(
        &self,
        pid: &str,
        from_rev: i64,
        to_rev: i64,
    ) -> Result<(Project, Vec<u8>, Option<Vec<u8>>), RuntimeError> {
        let pid = pid.to_owned();
        self.exec(move |s, _| {
            let proj = s.get_project(&pid)?;
            let revs = s.list_revisions(&pid)?;
            let from = revs
                .iter()
                .find(|r| r.rev == from_rev)
                .ok_or(Pe::NotFound)?;
            let to = revs.iter().find(|r| r.rev == to_rev).ok_or(Pe::NotFound)?;
            let from_bytes = s.blobs().read_verified(&from.blob_sha256)?;
            if from.blob_sha256 == to.blob_sha256 {
                return Ok((proj, from_bytes, None));
            }
            let to_bytes = s.blobs().read_verified(&to.blob_sha256)?;
            Ok((proj, from_bytes, Some(to_bytes)))
        })
        .await
    }

    pub async fn propose(&self, draft: ProposalDraft) -> Result<Proposal, RuntimeError> {
        self.propose_with_check(draft, |_, _| Ok(())).await
    }

    /// Refuses a version other than the latest, unless `request_id` repeats a suggestion for it.
    pub async fn check_version(
        &self,
        pid: &str,
        request_id: &str,
        rev: i64,
    ) -> Result<(), RuntimeError> {
        let (pid, request_id) = (pid.to_owned(), request_id.to_owned());
        self.exec(move |s, _| check_version(s, &pid, &request_id, rev))
            .await
    }

    /// Refuses a change outside the game now, since saving it could only fail.
    pub async fn propose_patches(
        &self,
        draft: ProposalDraft,
        patches: Vec<BytePatch>,
    ) -> Result<Proposal, RuntimeError> {
        let made_for = draft.expected_revision;
        self.propose_with_check(draft, move |s, pid| {
            let version = version_of(s, pid, made_for)?;
            check_patches(s.blobs().size(&version.blob_sha256)?, &patches)
        })
        .await
    }

    pub async fn propose_revert(
        &self,
        draft: ProposalDraft,
        target_revision: i64,
    ) -> Result<Proposal, RuntimeError> {
        let made_for = draft.expected_revision;
        self.propose_with_check(draft, move |s, pid| {
            let target = find_revision(s, pid, target_revision)?;
            refuse_same_game(s, pid, made_for, &target.blob_sha256)
        })
        .await
    }

    pub async fn propose_checkpoint_pin(
        &self,
        draft: ProposalDraft,
        rev: i64,
    ) -> Result<Proposal, RuntimeError> {
        self.propose_with_check(draft, move |s, pid| find_revision(s, pid, rev).map(|_| ()))
            .await
    }

    pub async fn propose_checkpoint_rewind(
        &self,
        draft: ProposalDraft,
        checkpoint_id: String,
    ) -> Result<Proposal, RuntimeError> {
        let made_for = draft.expected_revision;
        self.propose_with_check(draft, move |s, pid| {
            let (_, sha256) = s
                .lookup_checkpoint(pid, &checkpoint_id)?
                .ok_or(Pe::NotFound)?;
            refuse_same_game(s, pid, made_for, &sha256)
        })
        .await
    }

    /// Every kind of suggestion but a whole game passes here, and that one checks its own version.
    async fn propose_with_check(
        &self,
        draft: ProposalDraft,
        check: impl FnOnce(&ProjectStore, &str) -> StoreResult<()> + Send + 'static,
    ) -> Result<Proposal, RuntimeError> {
        let expires_at = (self.clock)().saturating_add(self.proposal_ttl_secs);
        let p = NewProposal {
            id: draft.id,
            project_id: draft.project_id,
            request_id: draft.request_id,
            expected_revision: draft.expected_revision,
            patch_json: draft.patch_json,
            expires_at,
            replaces: draft.replaces,
        };
        self.exec(move |s, events| {
            check_version(s, &p.project_id, &p.request_id, p.expected_revision)?;
            check(s, &p.project_id)?;
            let done = s.propose_or_get(p)?;
            let created = done.created.then_some(&done.proposal);
            for (kind, prop) in [
                (StudioEventKind::ProposalCreated, created),
                (StudioEventKind::ProposalRejected, done.replaced.as_ref()),
            ] {
                if let Some(prop) = prop {
                    publish_after_commit(events, &prop.project_id, kind, prop);
                }
            }
            Ok(done.proposal)
        })
        .await
    }

    /// Rebuilds the patched ROM, re-probes it and stages it; the project head does not move.
    pub async fn propose_patch(
        &self,
        draft: PatchDraft,
        platform: Arc<dyn PlatformAdapter>,
        catalog: AdapterCatalog,
    ) -> Result<StagedPatch, RuntimeError> {
        let expires_at = (self.clock)().saturating_add(self.proposal_ttl_secs);
        self.exec(move |s, events| {
            let reused = || {
                Pe::InvalidInput(
                    "request_id was already used for another suggestion. Use a new one.".into(),
                )
            };
            if draft.id.trim().is_empty() || draft.request_id.trim().is_empty() {
                return Err(Pe::InvalidInput("id and request_id can't be empty".into()));
            }
            let proj = s.get_project(&draft.project_id)?;
            let existing = s
                .list_proposals(&proj.id)?
                .into_iter()
                .find(|p| p.request_id == draft.request_id);
            // A retry is checked against its own revision: the head may have moved since.
            match &existing {
                Some(p) if p.expected_revision != draft.expected_revision => return Err(reused()),
                None if draft.expected_revision != proj.head_rev => {
                    return Err(Pe::RevisionConflict {
                        expected: draft.expected_revision,
                        observed: proj.head_rev,
                    });
                }
                // Checked here because a failed insert would leave the candidate blob behind.
                None if s.proposal_id_in_use(&draft.id)? => {
                    return Err(Pe::InvalidInput(
                        "id was already used for another suggestion. Use a new one.".into(),
                    ));
                }
                _ => {}
            }
            let revisions = s.list_revisions(&proj.id)?;
            let blob_at = |rev: i64| {
                let row = revisions.iter().find(|r| r.rev == rev);
                row.map(|r| r.blob_sha256.as_str()).ok_or(Pe::NotFound)
            };
            let source_sha256 = blob_at(draft.source_rev)?;
            let source = s.blobs().read_verified(source_sha256)?;
            let candidate = apply_to_source(&source, &draft.patch, MAX_ROM_BYTES)?;
            let probe = |rom: &[u8]| {
                let header = platform.probe_header(rom);
                header.map_err(|e| Pe::InvalidInput(e.to_string()))
            };
            let header = probe(&candidate)?;
            let candidate_sha256 = header.sha256.clone();
            // Reads a ROM only when it is not the source we already hold.
            let read_other = |sha256: &str| {
                (sha256 != source_sha256)
                    .then(|| s.blobs().read_verified(sha256))
                    .transpose()
            };
            let base_owned = read_other(&proj.base_blob_sha256)?;
            let resolve = |header: &RomHeader, rom: &[u8]| {
                let base = BaseProvenance {
                    sha256: &proj.base_blob_sha256,
                    rom: base_owned.as_deref().unwrap_or(&source),
                };
                catalog.resolve_capabilities(header, rom, Some(base))
            };
            let capabilities = resolve(&header, &candidate);
            // Not the current head: a retry must describe the revision it was staged against.
            let replaced_owned = read_other(blob_at(draft.expected_revision)?)?;
            let replaced = replaced_owned.as_deref().unwrap_or(&source);
            // A head too damaged to probe has nothing to lose, and an import may repair it.
            let current = probe(replaced).map_or_else(|_| Vec::new(), |h| resolve(&h, replaced));
            let patch_json = serde_json::to_string(&ProposalPayload::ReplaceRom {
                blob_sha256: candidate_sha256.clone(),
                source_rev: draft.source_rev,
                changed_bytes: changed_bytes(replaced, &candidate),
                capabilities_lost: capabilities_lost(&current, &capabilities),
            })
            .map_err(|e| Pe::InvalidInput(e.to_string()))?;
            if existing
                .as_ref()
                .is_some_and(|p| p.patch_json != patch_json)
            {
                return Err(reused());
            }
            let proposal = match existing {
                Some(proposal) => proposal,
                None => {
                    s.blobs().write_atomic(&candidate)?;
                    let proposal = s.propose(NewProposal {
                        id: draft.id,
                        project_id: draft.project_id,
                        request_id: draft.request_id,
                        expected_revision: draft.expected_revision,
                        patch_json,
                        expires_at,
                        replaces: None,
                    })?;
                    publish_after_commit(
                        events,
                        &proposal.project_id,
                        StudioEventKind::ProposalCreated,
                        &proposal,
                    );
                    proposal
                }
            };
            Ok(StagedPatch {
                proposal,
                candidate_sha256,
                capabilities,
            })
        })
        .await
    }

    /// Materializes staged `BytePatch`es onto the verified head ROM and commits atomically.
    pub async fn commit_proposal(
        &self,
        pid: &str,
        prop_id: &str,
    ) -> Result<Revision, RuntimeError> {
        let (pid, prop_id, clock) = (pid.to_owned(), prop_id.to_owned(), Arc::clone(&self.clock));
        self.exec(move |s, events| {
            let (rev, pinned) = commit_staged(s, &pid, &prop_id, clock())?;
            if let Some(chk) = pinned {
                publish_after_commit(
                    events,
                    &chk.project_id,
                    StudioEventKind::CheckpointPinned,
                    &chk,
                );
            } else {
                publish_after_commit(
                    events,
                    &rev.project_id,
                    StudioEventKind::RevisionCommitted,
                    &rev,
                );
            }
            Ok(rev)
        })
        .await
    }

    pub async fn reject_proposal(
        &self,
        pid: &str,
        prop_id: &str,
        reason: &str,
    ) -> Result<Proposal, RuntimeError> {
        let (pid, prop_id, reason) = (pid.to_owned(), prop_id.to_owned(), reason.to_owned());
        self.exec(move |s, events| {
            let prop = s.reject_proposal(&pid, &prop_id, &reason)?;
            publish_after_commit(
                events,
                &prop.project_id,
                StudioEventKind::ProposalRejected,
                &prop,
            );
            Ok(prop)
        })
        .await
    }

    pub async fn undo_to_revision(
        &self,
        pid: &str,
        target: i64,
        expected: i64,
    ) -> Result<Revision, RuntimeError> {
        let pid = pid.to_owned();
        self.exec(move |s, events| {
            let rev = s.undo_to_revision(&pid, target, expected)?;
            publish_after_commit(
                events,
                &rev.project_id,
                StudioEventKind::RevisionCommitted,
                &rev,
            );
            Ok(rev)
        })
        .await
    }

    /// Commits a verified source-workspace build artifact as a new revision.
    pub async fn commit_built_artifact(
        &self,
        pid: &str,
        rom: Vec<u8>,
        summary: String,
    ) -> Result<Revision, RuntimeError> {
        let (pid, clock) = (pid.to_owned(), Arc::clone(&self.clock));
        self.exec(move |s, events| {
            let rev = s.commit_built_artifact(&pid, &rom, &summary, clock())?;
            publish_after_commit(
                events,
                &rev.project_id,
                StudioEventKind::RevisionCommitted,
                &rev,
            );
            Ok(rev)
        })
        .await
    }

    pub async fn get_project(&self, pid: &str) -> Result<Project, RuntimeError> {
        let pid = pid.to_owned();
        self.exec(move |s, _| s.get_project(&pid)).await
    }

    pub async fn list_projects(&self) -> Result<Vec<Project>, RuntimeError> {
        self.exec(|s, _| s.list_projects()).await
    }

    pub async fn list_revisions(&self, pid: &str) -> Result<Vec<Revision>, RuntimeError> {
        let pid = pid.to_owned();
        self.exec(move |s, _| {
            let _ = s.get_project(&pid)?;
            s.list_revisions(&pid)
        })
        .await
    }

    /// All versions, and what naming the newest `limit` of those below `before` needs.
    pub(super) async fn read_history(
        &self,
        pid: &str,
        before: i64,
        limit: usize,
    ) -> Result<History, RuntimeError> {
        let pid = pid.to_owned();
        self.exec(move |s, _| {
            let project = s.get_project(&pid)?;
            let versions = s.list_revisions(&pid)?;
            let end = before.min(project.head_rev.saturating_add(1));
            let most = i64::try_from(limit).unwrap_or(i64::MAX);
            let wanted = end.saturating_sub(most).max(0)..end;
            let mut made_by = BTreeMap::new();
            for version in versions.iter().filter(|v| wanted.contains(&v.rev)) {
                if let Some(id) = version.summary.strip_prefix(BY_PROPOSAL) {
                    match s.get_proposal(&pid, id) {
                        Ok(proposal) => made_by.insert(version.rev, proposal.patch_json),
                        Err(Pe::NotFound) => None,
                        Err(e) => return Err(e),
                    };
                }
            }
            Ok(History {
                checkpoints: s.list_checkpoints(&pid)?,
                base_sha256: project.base_blob_sha256,
                blobs: s.blobs().clone(),
                versions,
                wanted,
                made_by,
            })
        })
        .await
    }

    pub async fn list_proposals(&self, pid: &str) -> Result<Vec<Proposal>, RuntimeError> {
        let pid = pid.to_owned();
        self.exec(move |s, _| {
            let _ = s.get_project(&pid)?;
            s.list_proposals(&pid)
        })
        .await
    }

    pub async fn get_proposal(&self, pid: &str, prop_id: &str) -> Result<Proposal, RuntimeError> {
        let (pid, prop_id) = (pid.to_owned(), prop_id.to_owned());
        self.exec(move |s, _| s.get_proposal(&pid, &prop_id)).await
    }

    /// Returns `(proposal, now)` so callers can derive live expiry from the runtime clock.
    pub async fn get_proposal_with_now(
        &self,
        pid: &str,
        prop_id: &str,
    ) -> Result<(Proposal, i64), RuntimeError> {
        let (pid, prop_id, clock) = (pid.to_owned(), prop_id.to_owned(), Arc::clone(&self.clock));
        self.exec(move |s, _| Ok((s.get_proposal(&pid, &prop_id)?, clock())))
            .await
    }

    pub async fn count_pending_proposals(&self, pid: Option<&str>) -> Result<usize, RuntimeError> {
        let (pid, clock) = (pid.map(str::to_owned), Arc::clone(&self.clock));
        self.exec(move |s, _| s.count_pending_proposals(pid.as_deref(), clock()))
            .await
    }

    pub async fn poll_events(
        &self,
        pid: Option<&str>,
        after_seq: i64,
        limit: usize,
    ) -> Result<(Vec<StoredEvent>, bool), RuntimeError> {
        let pid = pid.map(str::to_owned);
        self.exec(move |s, _| {
            s.list_events_after_page(pid.as_deref(), after_seq, limit, MAX_EVENTS_POLL_BYTES)
        })
        .await
    }

    pub async fn list_events_after(
        &self,
        pid: &str,
        after_seq: i64,
    ) -> Result<Vec<StoredEvent>, RuntimeError> {
        let pid = pid.to_owned();
        self.exec(move |s, _| s.list_events_after(&pid, after_seq))
            .await
    }

    pub async fn pin_checkpoint(
        &self,
        pid: &str,
        rev: i64,
        label: &str,
    ) -> Result<Checkpoint, RuntimeError> {
        let (pid, label, clock) = (pid.to_owned(), label.to_owned(), Arc::clone(&self.clock));
        self.exec(move |s, ev| {
            let chk = s.pin_checkpoint(&pid, rev, &label, CheckpointKind::Manual, clock())?;
            publish_after_commit(ev, &chk.project_id, StudioEventKind::CheckpointPinned, &chk);
            Ok(chk)
        })
        .await
    }

    /// Marks an exported revision as a milestone (ADR-0008); repeat exports keep one checkpoint.
    pub async fn pin_export_checkpoint(&self, pid: &str, rev: i64) -> Result<(), RuntimeError> {
        let (pid, clock) = (pid.to_owned(), Arc::clone(&self.clock));
        self.exec(move |s, ev| {
            if let Some(chk) = s.pin_auto_checkpoint_once(&pid, rev, "BPS export", clock())? {
                publish_after_commit(ev, &pid, StudioEventKind::CheckpointPinned, &chk);
            }
            Ok(())
        })
        .await
    }

    pub async fn list_checkpoints(
        &self,
        pid: &str,
        off: usize,
        lim: usize,
    ) -> Result<CheckpointListResponse, RuntimeError> {
        let pid = pid.to_owned();
        self.exec(move |s, _| {
            let _ = s.get_project(&pid)?;
            s.list_checkpoints_page(&pid, off, lim, MAX_CHECKPOINT_LIST_BYTES)
        })
        .await
    }

    pub async fn rewind_to_checkpoint(
        &self,
        pid: &str,
        chk_id: &str,
    ) -> Result<Revision, RuntimeError> {
        let (pid, chk_id, clock) = (pid.to_owned(), chk_id.to_owned(), Arc::clone(&self.clock));
        self.exec(move |s, ev| {
            let rev = s.rewind_to_checkpoint(&pid, &chk_id, clock())?;
            let k = StudioEventKind::RevisionCommitted;
            publish_after_commit(ev, &rev.project_id, k, &rev);
            Ok(rev)
        })
        .await
    }
}

fn summarize_base(
    s: &ProjectStore,
    sha: &str,
    platform: &dyn PlatformAdapter,
    catalog: &AdapterCatalog,
) -> (Option<RomHeader>, LayerSummary) {
    match s
        .blobs()
        .read_verified(sha)
        .map_err(|e| e.to_string())
        .and_then(|rom| probe_rom_bytes(&rom, platform, catalog))
    {
        Ok(p) => (Some(p.header), p.summary),
        Err(reason) => (
            None,
            LayerSummary {
                layer: 1,
                profile_id: None,
                profile_title: None,
                downgrade_reason: Some(reason),
            },
        ),
    }
}

fn build_page<T: Serialize>(
    iter: impl Iterator<Item = T>,
    total: usize,
    offset: usize,
    limit: usize,
) -> PagedList<T> {
    let (mut items, mut used) = (Vec::new(), 0usize);
    for item in iter {
        let sz = serde_json::to_vec(&item).map(|b| b.len()).unwrap_or(0);
        if !items.is_empty() && used.saturating_add(sz) > MAX_PROJECT_LIST_BYTES {
            break;
        }
        used = used.saturating_add(sz);
        items.push(item);
    }
    let next = offset.saturating_add(items.len());
    let truncated = next < total;
    PagedList {
        items,
        total,
        offset,
        limit,
        truncated,
        next_offset: truncated.then_some(next),
    }
}

fn head_revision(store: &ProjectStore, proj: &Project) -> StoreResult<Revision> {
    find_revision(store, &proj.id, proj.head_rev)
}

fn find_revision(store: &ProjectStore, pid: &str, rev: i64) -> StoreResult<Revision> {
    let mut revisions = store.list_revisions(pid)?.into_iter();
    revisions.find(|r| r.rev == rev).ok_or(Pe::NotFound)
}

/// Compares with the version the suggestion was made for, so a repeated request still finds it.
fn refuse_same_game(
    store: &ProjectStore,
    pid: &str,
    made_for: i64,
    sha256: &str,
) -> StoreResult<()> {
    if find_revision(store, pid, made_for)?.blob_sha256 != sha256 {
        return Ok(());
    }
    Err(Pe::InvalidInput(format!(
        "Version {made_for} is already the same as that one, so going back to it changes nothing. To undo the latest change, choose the version before it."
    )))
}

fn publish_after_commit<T: serde::Serialize>(
    events: &EventBus,
    project_id: &str,
    kind: StudioEventKind,
    val: &T,
) {
    if let Ok(payload) = serde_json::to_value(val) {
        events.publish(project_id, kind, payload);
    }
}

fn commit_staged(
    store: &mut ProjectStore,
    pid: &str,
    prop_id: &str,
    now: i64,
) -> StoreResult<(Revision, Option<Checkpoint>)> {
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
    let payload: ProposalPayload = serde_json::from_str(&prop.patch_json)
        .map_err(|e| Pe::InvalidInput(format!("This suggestion can't be read: {e}")))?;
    if let ProposalPayload::CheckpointPin { rev, label } = payload {
        let (chk, row) = store.commit_checkpoint_pin_proposal(pid, prop_id, rev, &label, now)?;
        return Ok((row, Some(chk)));
    }
    let rom = rom_after(store, pid, proj.head_rev, payload)?;
    Ok((store.commit_proposal(pid, prop_id, &rom, now)?, None))
}

/// The game that approving `payload` saves, when it was made for version `made_for`.
fn rom_after(
    store: &ProjectStore,
    pid: &str,
    made_for: i64,
    payload: ProposalPayload,
) -> StoreResult<Vec<u8>> {
    let revisions = store.list_revisions(pid)?;
    let rom = match payload {
        ProposalPayload::BytePatches { patches, .. } => {
            let version = revisions
                .into_iter()
                .find(|r| r.rev == made_for)
                .ok_or(Pe::NotFound)?;
            let mut rom = store.blobs().read_verified(&version.blob_sha256)?;
            apply_patches(&mut rom, &patches)?;
            rom
        }
        ProposalPayload::RevertToRevision { target_revision } => {
            let target = revisions
                .into_iter()
                .find(|r| r.rev == target_revision)
                .ok_or(Pe::NotFound)?;
            store.blobs().read_verified(&target.blob_sha256)?
        }
        ProposalPayload::ReplaceRom { blob_sha256, .. } => {
            store.blobs().read_verified(&blob_sha256)?
        }
        ProposalPayload::CheckpointRewind { checkpoint_id } => {
            let (_, sha) = store
                .lookup_checkpoint(pid, &checkpoint_id)?
                .ok_or(Pe::NotFound)?;
            store.blobs().read_verified(&sha)?
        }
        ProposalPayload::CheckpointPin { .. } => {
            return Err(Pe::InvalidInput("A checkpoint saves no new version".into()));
        }
    };
    Ok(rom)
}

/// Bytes past the end of the shorter ROM count as changed.
fn changed_bytes(before: &[u8], after: &[u8]) -> usize {
    let differing = before.iter().zip(after).filter(|(b, a)| b != a).count();
    differing + before.len().abs_diff(after.len())
}

fn capabilities_lost(
    before: &[CapabilityDescriptor],
    after: &[CapabilityDescriptor],
) -> Vec<CapabilityKind> {
    let kept = |kind| after.iter().any(|c| c.available && c.kind == kind);
    let had = before.iter().filter(|c| c.available).map(|c| c.kind);
    had.filter(|kind| !kept(*kind)).collect()
}

/// Refuses a patch that writes nothing or leaves the ROM.
pub(super) fn check_patches(rom_len: usize, patches: &[BytePatch]) -> StoreResult<()> {
    for BytePatch { offset, bytes } in patches {
        if bytes.is_empty() {
            return Err(Pe::InvalidInput(
                "Each change needs at least one byte".into(),
            ));
        }
        let end = offset.checked_add(bytes.len());
        if end.is_none_or(|end| end > rom_len) {
            return Err(Pe::InvalidInput(format!(
                "The change at 0x{offset:08X} goes past the end of the game, which is {rom_len} bytes long"
            )));
        }
    }
    Ok(())
}

pub(super) fn apply_patches(rom: &mut [u8], patches: &[BytePatch]) -> StoreResult<()> {
    if patches.is_empty() {
        return Err(Pe::InvalidInput("This suggestion changes nothing".into()));
    }
    check_patches(rom.len(), patches)?;
    for patch in patches {
        let range = patch.offset..patch.offset.saturating_add(patch.bytes.len());
        if let Some(target) = rom.get_mut(range) {
            target.copy_from_slice(&patch.bytes);
        }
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
