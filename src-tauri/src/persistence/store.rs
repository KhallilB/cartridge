use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fmt, fs, io};

use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::persistence::{blobs::BlobStore, schema};

pub type StoreResult<T> = Result<T, PersistenceError>;
use PersistenceError as E;

const SEL_PROP_ID: &str = "SELECT id,project_id,request_id,expected_revision,patch_json,status,reject_reason,expires_at,created_at FROM proposals WHERE project_id=?1 AND id=?2";
const SEL_PROP_REQ: &str = "SELECT id,project_id,request_id,expected_revision,patch_json,status,reject_reason,expires_at,created_at FROM proposals WHERE project_id=?1 AND request_id=?2";
const SEL_REPLACED: &str =
    "SELECT id FROM proposals WHERE project_id=?1 AND status='rejected' AND reject_reason=?2 ORDER BY created_at DESC, id DESC LIMIT 1";
const INS_PROJ: &str =
    "INSERT INTO projects (id,title,base_blob_sha256,head_rev,created_at) VALUES (?1,?2,?3,0,?4)";
const INS_REV: &str = "INSERT INTO revisions (project_id,rev,blob_sha256,parent_rev,summary,created_at) VALUES (?1,?2,?3,?4,?5,?6)";
const INS_PROP: &str = "INSERT INTO proposals (id,project_id,request_id,expected_revision,patch_json,status,reject_reason,expires_at,created_at) VALUES (?1,?2,?3,?4,?5,'pending',NULL,?6,?7)";
const INS_EVT: &str =
    "INSERT INTO events (project_id,kind,payload_json,created_at) VALUES (?1,?2,?3,?4)";
const INS_CHK: &str =
    "INSERT INTO checkpoints (id,project_id,rev,label,kind,created_at) VALUES (?1,?2,?3,?4,?5,?6)";
const SEL_PROJ: &str =
    "SELECT id,title,base_blob_sha256,head_rev,created_at FROM projects WHERE id=?1";
const SEL_PROJS: &str = "SELECT id,title,base_blob_sha256,head_rev,created_at FROM projects ORDER BY created_at DESC, id ASC";
const SEL_PROJS_PAGE: &str = "SELECT id,title,base_blob_sha256,head_rev,created_at FROM projects ORDER BY created_at DESC, id ASC LIMIT ?1 OFFSET ?2";
const SEL_BASE_GROUPS: &str = "SELECT base_blob_sha256,COUNT(*),MAX(created_at) FROM projects GROUP BY base_blob_sha256 ORDER BY MAX(created_at) DESC, base_blob_sha256 ASC LIMIT ?1 OFFSET ?2";
const SEL_PROJ_BASE: &str = "SELECT id,title,base_blob_sha256,head_rev,created_at FROM projects WHERE base_blob_sha256=?1 ORDER BY created_at ASC, id ASC LIMIT 1";
const SEL_REVS: &str = "SELECT project_id,rev,blob_sha256,parent_rev,summary,created_at FROM revisions WHERE project_id=?1 ORDER BY rev ASC";
const SEL_PROPS: &str = "SELECT id,project_id,request_id,expected_revision,patch_json,status,reject_reason,expires_at,created_at FROM proposals WHERE project_id=?1 ORDER BY created_at ASC, id ASC";
const SEL_EVTS: &str = "SELECT seq,project_id,kind,payload_json,created_at FROM events WHERE project_id=?1 AND seq>?2 ORDER BY seq ASC";
const SEL_EVTS_PAGE: &str = "SELECT seq,project_id,kind,payload_json,created_at FROM events WHERE (?1 IS NULL OR project_id=?1) AND seq>?2 ORDER BY seq ASC LIMIT ?3";
const SEL_CHKS: &str = "SELECT c.id,c.project_id,c.rev,c.label,c.kind,r.summary,r.blob_sha256,c.created_at FROM checkpoints c JOIN revisions r ON r.project_id=c.project_id AND r.rev=c.rev WHERE c.project_id=?1 ORDER BY c.rev DESC, c.created_at DESC, c.id DESC LIMIT ?2 OFFSET ?3";
const SEL_CHK_ID: &str = "SELECT c.label,r.blob_sha256 FROM checkpoints c JOIN revisions r ON r.project_id=c.project_id AND r.rev=c.rev WHERE c.project_id=?1 AND c.id=?2";
pub const DEFAULT_CHECKPOINT_LIST_LIMIT: usize = 50;
pub const MAX_CHECKPOINT_LIST_LIMIT: usize = 200;
pub const MAX_CHECKPOINT_LIST_BYTES: usize = 64 * 1024;
pub const MAX_CHECKPOINT_LABEL_LEN: usize = 256;
pub const DEFAULT_PROJECT_LIST_LIMIT: usize = 50;
pub const MAX_PROJECT_LIST_LIMIT: usize = 200;
pub const MAX_PROJECT_LIST_BYTES: usize = 64 * 1024;
pub const MAX_PROJECT_TITLE_LEN: usize = 256;
pub const DEFAULT_EVENTS_POLL_LIMIT: usize = 50;
pub const MAX_EVENTS_POLL_LIMIT: usize = 100;
pub const MAX_EVENTS_POLL_BYTES: usize = 64 * 1024;

/// How a version's summary says what made it.
pub(crate) const BY_PROPOSAL: &str = "proposal:";
pub(crate) const BY_UNDO: &str = "undo:";
pub(crate) const BY_REWIND: &str = "Rewind to checkpoint: ";
/// Why a replaced suggestion was rejected, before the newer one's id. The app reads it too.
const REPLACED_BY: &str = "replaced_by:";
/// What the app gives as the reason when the person approved an edited copy instead.
const WITH_EDITS: &str = "Approved with edits";
/// What the app gives as the reason when the person kept an older suggestion instead.
const OLDER_APPROVED: &str = "The older suggestion was approved with edits instead: ";

/// Why a suggestion can't be replaced. `how` is what became of one, such as "approved".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotReplaceable {
    /// This project has no such suggestion.
    Unknown,
    Decided {
        how: String,
    },
    /// `newest` ends the chain of replacements. It has no `how` while it can still be replaced.
    Replaced {
        newest: String,
        how: Option<String>,
    },
}

impl fmt::Display for NotReplaceable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const ALONE: &str = "Leave out replaces to suggest this on its own.";
        match self {
            Self::Unknown => f.write_str(
                "This project has no suggestion with the id in replaces, so nothing was suggested. proposal_list has their ids.",
            ),
            Self::Decided { how } => write!(
                f,
                "The suggestion in replaces was already {how}, so nothing was suggested. {ALONE}"
            ),
            Self::Replaced { newest, how: None } => write!(
                f,
                "The suggestion in replaces was already replaced by {newest}, so nothing was suggested. That one is undecided, so put its id in replaces instead."
            ),
            Self::Replaced { newest, how: Some(how) } => write!(
                f,
                "The suggestion in replaces was already replaced by {newest}, which was {how}, so nothing was suggested. {ALONE}"
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersistenceError {
    RevisionConflict {
        expected: i64,
        observed: i64,
    },
    ProposalExpired,
    ProposalAlreadyConsumed {
        status: String,
    },
    CannotReplace(NotReplaceable),
    NotFound,
    RomAlreadyImported {
        title: String,
    },
    InvalidInput(String),
    BlobIntegrityMismatch {
        expected: String,
        actual: String,
    },
    /// A patch, base or target is not the ROM the caller named.
    ArtifactMismatch(String),
    Io(String),
    Db(String),
}

impl fmt::Display for PersistenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RevisionConflict {
                expected: e,
                observed: o,
            } => write!(
                f,
                "Expected version {e}, but the current version is {o}. Read the project again, then retry."
            ),
            Self::ProposalExpired => f.write_str("This suggestion has expired. Ask for a new one."),
            Self::ProposalAlreadyConsumed { status } => {
                let status = if status == "committed" { "approved" } else { status };
                write!(f, "This suggestion was already {status}")
            }
            Self::CannotReplace(why) => why.fmt(f),
            Self::NotFound => f.write_str("Cartridge can't find that. It may have been deleted."),
            Self::RomAlreadyImported { title } => {
                write!(f, "This game is already in the project '{title}'")
            }
            Self::InvalidInput(m) => f.write_str(m),
            Self::BlobIntegrityMismatch { .. } => f.write_str(
                "Cartridge's copy of this version of the game is damaged, so it can't be opened",
            ),
            Self::ArtifactMismatch(m) => write!(f, "{m}"),
            Self::Io(m) => write!(f, "A file couldn't be read or saved: {m}"),
            Self::Db(m) => write!(f, "The library couldn't be read or saved: {m}"),
        }
    }
}

impl std::error::Error for PersistenceError {}
impl From<io::Error> for PersistenceError {
    fn from(e: io::Error) -> Self {
        Self::Io(e.to_string())
    }
}
impl From<rusqlite::Error> for PersistenceError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Db(e.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub title: String,
    pub base_blob_sha256: String,
    pub head_rev: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaseRomGroup {
    pub base_blob_sha256: String,
    pub project_count: usize,
    pub latest_created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revision {
    pub project_id: String,
    pub rev: i64,
    pub blob_sha256: String,
    pub parent_rev: Option<i64>,
    pub summary: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub id: String,
    pub project_id: String,
    pub request_id: String,
    pub expected_revision: i64,
    pub patch_json: String,
    pub status: String,
    pub reject_reason: Option<String>,
    pub expires_at: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewProposal {
    pub id: String,
    pub project_id: String,
    pub request_id: String,
    pub expected_revision: i64,
    pub patch_json: String,
    pub expires_at: i64,
    /// The waiting suggestion this one takes the place of.
    pub replaces: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredEvent {
    pub seq: i64,
    pub project_id: String,
    pub kind: String,
    pub payload_json: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckpointKind {
    Manual,
    Auto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    pub id: String,
    pub project_id: String,
    pub rev: i64,
    pub label: String,
    pub kind: CheckpointKind,
    pub summary: String,
    pub blob_sha256: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointListResponse {
    pub project_id: String,
    pub items: Vec<Checkpoint>,
    pub total: usize,
    pub offset: usize,
    pub limit: usize,
    pub truncated: bool,
    pub next_offset: Option<usize>,
}

/// What asking for a suggestion did.
#[derive(Debug)]
pub struct Proposed {
    pub proposal: Proposal,
    /// False when the request had already made it.
    pub created: bool,
    /// The one it took the place of just now.
    pub replaced: Option<Proposal>,
}

/// What every new version of a project must pass. The store can't read games, so the runtime decides.
pub trait VersionRule: Send + Sync {
    fn check(&self, rom: &[u8]) -> StoreResult<()>;
    /// The game a suggestion would save, or `None` if it saves none or that can't be told yet.
    fn result_of(&self, store: &ProjectStore, suggestion: &NewProposal) -> Option<Vec<u8>>;
}

struct NoRule;

impl VersionRule for NoRule {
    fn check(&self, _: &[u8]) -> StoreResult<()> {
        Ok(())
    }

    fn result_of(&self, _: &ProjectStore, _: &NewProposal) -> Option<Vec<u8>> {
        None
    }
}

/// Single-writer synchronous store backed by SQLite WAL and SHA-256 blobs.
pub struct ProjectStore {
    conn: Connection,
    blobs: BlobStore,
    rule: Arc<dyn VersionRule>,
}

impl ProjectStore {
    /// For tests: saves games that can't be opened, as made-up ones often can't.
    pub fn open_unchecked(root_dir: &Path) -> StoreResult<Self> {
        Self::open(root_dir, Arc::new(NoRule))
    }

    pub fn open(root_dir: &Path, rule: Arc<dyn VersionRule>) -> StoreResult<Self> {
        fs::create_dir_all(root_dir)?;
        let blobs = BlobStore::open(root_dir)?;
        let mut conn = Connection::open(root_dir.join("cartridge.db"))?;
        schema::initialize(&mut conn)?;
        Ok(Self { conn, blobs, rule })
    }

    pub fn blobs(&self) -> &BlobStore {
        &self.blobs
    }

    fn vault(&self) -> Vault {
        Vault {
            blobs: self.blobs.clone(),
            rule: self.rule.clone(),
        }
    }

    fn tx(&mut self) -> StoreResult<Transaction<'_>> {
        Ok(self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?)
    }

    pub fn create_project(&mut self, id: &str, title: &str, rom: &[u8]) -> StoreResult<Project> {
        if id.trim().is_empty() || title.trim().is_empty() {
            return Err(E::InvalidInput("project id/title empty".into()));
        }
        let now = unix_now();
        let sha = self.blobs.write_atomic(rom)?.as_str().to_owned();
        let tx = self.tx()?;
        tx.execute(INS_PROJ, (id, title, &sha, now))?;
        tx.execute(INS_REV, (id, 0i64, &sha, None::<i64>, "base", now))?;
        let ev = json!({"project_id": id, "base_blob_sha256": &sha}).to_string();
        tx.execute(INS_EVT, (id, "project.created", ev, now))?;
        tx.commit()?;
        self.get_project(id)
    }

    pub fn create_project_with_checkpoint(
        &mut self,
        id: &str,
        title: &str,
        rom: &[u8],
        label: &str,
        now: i64,
    ) -> StoreResult<(Project, Checkpoint)> {
        let title = validate_project_id_and_title(id, title)?;
        let sha = self.blobs.write_atomic(rom)?.as_str().to_owned();
        let tx = self.tx()?;
        let chk = insert_project_with_checkpoint(&tx, id, title, &sha, label, now)?;
        tx.commit()?;
        Ok((self.get_project(id)?, chk))
    }

    /// Creates a project from an already-stored base blob without writing any new blob bytes.
    pub fn create_project_from_base(
        &mut self,
        id: &str,
        title: &str,
        base_blob_sha256: &str,
        label: &str,
        now: i64,
    ) -> StoreResult<(Project, Checkpoint, Vec<u8>)> {
        let verified_rom = self.blobs.read_verified(base_blob_sha256)?;
        let (proj, chk) =
            self.create_project_from_verified_base(id, title, base_blob_sha256, label, now)?;
        Ok((proj, chk, verified_rom))
    }

    pub(crate) fn create_project_from_verified_base(
        &mut self,
        id: &str,
        title: &str,
        base_blob_sha256: &str,
        label: &str,
        now: i64,
    ) -> StoreResult<(Project, Checkpoint)> {
        let title = validate_project_id_and_title(id, title)?;
        let tx = self.tx()?;
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM projects WHERE id=?1)",
            [id],
            |r| r.get(0),
        )?;
        if exists {
            return Err(E::InvalidInput(format!("project '{id}' already exists")));
        }
        let chk = insert_project_with_checkpoint(&tx, id, title, base_blob_sha256, label, now)?;
        tx.commit()?;
        Ok((self.get_project(id)?, chk))
    }

    pub fn rename_project(&mut self, pid: &str, title: &str, now: i64) -> StoreResult<Project> {
        let title = validate_project_id_and_title(pid, title)?;
        let tx = self.tx()?;
        let mut proj = tx
            .query_row(SEL_PROJ, [pid], row_proj)
            .optional()?
            .ok_or(E::NotFound)?;
        tx.execute("UPDATE projects SET title=?1 WHERE id=?2", (title, pid))?;
        let ev = json!({"project_id": pid, "title": title}).to_string();
        tx.execute(INS_EVT, (pid, "project.renamed", ev, now))?;
        tx.commit()?;
        proj.title = title.into();
        Ok(proj)
    }

    /// Deletes a project and its cascaded DB rows while preserving shared files in `blobs/sha256/`.
    pub fn delete_project(&mut self, pid: &str) -> StoreResult<Project> {
        if pid.trim().is_empty() {
            return Err(E::InvalidInput("project id empty".into()));
        }
        let tx = self.tx()?;
        let proj = tx
            .query_row(SEL_PROJ, [pid], row_proj)
            .optional()?
            .ok_or(E::NotFound)?;
        tx.execute("DELETE FROM projects WHERE id=?1", [pid])?;
        tx.commit()?;
        Ok(proj)
    }

    pub fn propose(&mut self, p: NewProposal) -> StoreResult<Proposal> {
        self.propose_or_get(p).map(|done| done.proposal)
    }

    /// Inserts a proposal once per `request_id`, and rejects the one it replaces with it.
    pub fn propose_or_get(&mut self, p: NewProposal) -> StoreResult<Proposed> {
        let fields = [&p.id, &p.project_id, &p.request_id, &p.patch_json];
        if fields.iter().any(|s| s.trim().is_empty()) {
            return Err(E::InvalidInput(
                "A suggestion needs an id, project_id, request_id and changes".into(),
            ));
        }
        // A repeat gets the suggestion it already made, which approving checks.
        let request = (&p.project_id, &p.request_id);
        let is_new = !self.conn.prepare(SEL_PROP_REQ)?.exists(request)?;
        if is_new {
            if let Some(rom) = self.rule.result_of(self, &p) {
                self.rule.check(&rom)?;
            }
        }
        let tx = self.tx()?;
        let prev = tx.query_row(SEL_PROP_REQ, (&p.project_id, &p.request_id), row_prop);
        if let Some(existing) = prev.optional()? {
            let reason = replaced_by(&existing.id);
            let replaced: Option<String> = tx
                .query_row(SEL_REPLACED, (&p.project_id, reason), |r| r.get(0))
                .optional()?;
            if existing.expected_revision != p.expected_revision
                || existing.patch_json != p.patch_json
                || replaced != p.replaces
            {
                return Err(E::InvalidInput(
                    "request_id was already used for another suggestion. Use a new one.".into(),
                ));
            }
            return Ok(Proposed {
                proposal: existing,
                created: false,
                replaced: None,
            });
        }
        let id_used: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM proposals WHERE id=?1)",
            [&p.id],
            |r| r.get(0),
        )?;
        if id_used {
            return Err(E::InvalidInput(
                "id was already used for another suggestion. Use a new one.".into(),
            ));
        }
        let _ = head_rev(&tx, &p.project_id)?;
        let replaced = p
            .replaces
            .as_deref()
            .map(|old| replace_prop(&tx, &p.project_id, old, &p.id))
            .transpose()?;
        let now = unix_now();
        let row = (
            &p.id,
            &p.project_id,
            &p.request_id,
            p.expected_revision,
            &p.patch_json,
            p.expires_at,
            now,
        );
        tx.execute(INS_PROP, row)?;
        let out = fetch_prop(&tx, &p.project_id, &p.id)?;
        tx.commit()?;
        Ok(Proposed {
            proposal: out,
            created: true,
            replaced,
        })
    }

    pub fn commit_proposal(
        &mut self,
        pid: &str,
        prop_id: &str,
        rom: &[u8],
        now: i64,
    ) -> StoreResult<Revision> {
        let vault = self.vault();
        let tx = self.tx()?;
        let head = check_committable(&tx, pid, prop_id, now)?;
        let summary = format!("{BY_PROPOSAL}{prop_id}");
        let rev = push_rev(&tx, &vault, pid, head, rom, summary, now)?;
        tx.execute(
            "UPDATE proposals SET status='committed' WHERE project_id=?1 AND id=?2",
            (pid, prop_id),
        )?;
        tx.commit()?;
        Ok(rev)
    }

    pub fn commit_built_artifact(
        &mut self,
        pid: &str,
        rom: &[u8],
        summary: &str,
        now: i64,
    ) -> StoreResult<Revision> {
        let vault = self.vault();
        let tx = self.tx()?;
        let head = head_rev(&tx, pid)?;
        let rev = push_rev(&tx, &vault, pid, head, rom, summary.to_owned(), now)?;
        tx.commit()?;
        Ok(rev)
    }

    pub fn reject_proposal(
        &mut self,
        pid: &str,
        prop_id: &str,
        reason: &str,
    ) -> StoreResult<Proposal> {
        let tx = self.tx()?;
        let prop = reject_prop(&tx, fetch_prop(&tx, pid, prop_id)?, reason)?;
        tx.commit()?;
        Ok(prop)
    }

    pub fn undo_to_revision(
        &mut self,
        pid: &str,
        target: i64,
        expected: i64,
    ) -> StoreResult<Revision> {
        let vault = self.vault();
        let tx = self.tx()?;
        let head = head_rev(&tx, pid)?;
        if expected != head {
            return Err(E::RevisionConflict {
                expected,
                observed: head,
            });
        }
        let q = "SELECT blob_sha256 FROM revisions WHERE project_id=?1 AND rev=?2";
        let sha: String = tx
            .query_row(q, (pid, target), |r| r.get(0))
            .optional()?
            .ok_or(E::NotFound)?;
        let rom = vault.blobs.read_verified(&sha)?;
        let summary = format!("{BY_UNDO}{target}");
        let rev = push_rev(&tx, &vault, pid, head, &rom, summary, unix_now())?;
        tx.commit()?;
        Ok(rev)
    }

    pub fn get_project(&self, pid: &str) -> StoreResult<Project> {
        self.conn
            .query_row(SEL_PROJ, [pid], row_proj)
            .optional()?
            .ok_or(E::NotFound)
    }

    pub fn list_projects(&self) -> StoreResult<Vec<Project>> {
        let mut st = self.conn.prepare(SEL_PROJS)?;
        let rows = st.query_map([], row_proj)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn list_projects_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> StoreResult<(Vec<Project>, usize)> {
        let (lim, off) = validate_page(offset, limit)?;
        let total: usize = self
            .conn
            .query_row("SELECT COUNT(*) FROM projects", [], |r| r.get(0))?;
        let mut st = self.conn.prepare(SEL_PROJS_PAGE)?;
        let rows = st.query_map((lim, off), row_proj)?;
        Ok((rows.collect::<Result<Vec<_>, _>>()?, total))
    }

    pub fn list_distinct_base_blobs(
        &self,
        offset: usize,
        limit: usize,
    ) -> StoreResult<(Vec<BaseRomGroup>, usize)> {
        let (lim, off) = validate_page(offset, limit)?;
        let total: usize = self.conn.query_row(
            "SELECT COUNT(DISTINCT base_blob_sha256) FROM projects",
            [],
            |r| r.get(0),
        )?;
        let mut st = self.conn.prepare(SEL_BASE_GROUPS)?;
        let rows = st.query_map((lim, off), |r| {
            Ok(BaseRomGroup {
                base_blob_sha256: r.get(0)?,
                project_count: r.get(1)?,
                latest_created_at: r.get(2)?,
            })
        })?;
        Ok((rows.collect::<Result<Vec<_>, _>>()?, total))
    }

    pub fn find_project_by_base(&self, base_sha256: &str) -> StoreResult<Option<Project>> {
        Ok(self
            .conn
            .query_row(SEL_PROJ_BASE, [base_sha256], row_proj)
            .optional()?)
    }

    pub fn list_revisions(&self, pid: &str) -> StoreResult<Vec<Revision>> {
        let mut st = self.conn.prepare(SEL_REVS)?;
        let rows = st.query_map([pid], row_rev)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn get_proposal(&self, pid: &str, prop_id: &str) -> StoreResult<Proposal> {
        fetch_prop(&self.conn, pid, prop_id)
    }

    /// Proposal ids are unique across projects, unlike `request_id`.
    pub fn proposal_id_in_use(&self, id: &str) -> StoreResult<bool> {
        let q = "SELECT EXISTS(SELECT 1 FROM proposals WHERE id=?1)";
        Ok(self.conn.query_row(q, [id], |r| r.get(0))?)
    }

    pub fn list_proposals(&self, pid: &str) -> StoreResult<Vec<Proposal>> {
        let mut st = self.conn.prepare(SEL_PROPS)?;
        let rows = st.query_map([pid], row_prop)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn list_events_after(&self, pid: &str, after_seq: i64) -> StoreResult<Vec<StoredEvent>> {
        let mut st = self.conn.prepare(SEL_EVTS)?;
        let rows = st.query_map((pid, after_seq), row_evt)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn count_pending_proposals(&self, pid: Option<&str>, now: i64) -> StoreResult<usize> {
        let q = "SELECT COUNT(*) FROM proposals WHERE (?1 IS NULL OR project_id=?1) AND status='pending' AND expires_at>?2";
        let n: i64 = self.conn.query_row(q, (pid, now), |r| r.get(0))?;
        Ok(usize::try_from(n).unwrap_or(0))
    }

    pub fn list_events_after_page(
        &self,
        pid: Option<&str>,
        after_seq: i64,
        limit: usize,
        max_bytes: usize,
    ) -> StoreResult<(Vec<StoredEvent>, bool)> {
        if after_seq < 0 || limit == 0 || limit > MAX_EVENTS_POLL_LIMIT || max_bytes == 0 {
            return Err(E::InvalidInput(format!(
                "after_seq can't be below 0, and limit must be 1 to {MAX_EVENTS_POLL_LIMIT}"
            )));
        }
        let fetch = i64::try_from(limit.saturating_add(1))
            .map_err(|_| E::InvalidInput("limit is too large".into()))?;
        let mut st = self.conn.prepare(SEL_EVTS_PAGE)?;
        let budget = max_bytes.saturating_sub(128);
        let (mut items, mut used, mut truncated) = (Vec::new(), 0usize, false);
        for row in st.query_map((pid, after_seq, fetch), row_evt)? {
            let mut item = row?;
            if items.len() >= limit {
                truncated = true;
                break;
            }
            let sep = usize::from(!items.is_empty());
            let sz = serde_json::to_vec(&item).map(|b| b.len()).unwrap_or(0);
            if items.is_empty() && sz > budget {
                item.payload_json =
                    json!({"truncated": true, "original_bytes": item.payload_json.len()})
                        .to_string();
                items.push(item);
                truncated = true;
                break;
            }
            if !items.is_empty() && used.saturating_add(sep).saturating_add(sz) > budget {
                truncated = true;
                break;
            }
            used = used.saturating_add(sep).saturating_add(sz);
            items.push(item);
        }
        Ok((items, truncated))
    }

    pub fn pin_checkpoint(
        &mut self,
        pid: &str,
        rev: i64,
        label: &str,
        kind: CheckpointKind,
        now: i64,
    ) -> StoreResult<Checkpoint> {
        let tx = self.tx()?;
        let q = "SELECT summary, blob_sha256 FROM revisions WHERE project_id=?1 AND rev=?2";
        let meta: (String, String) = tx
            .query_row(q, (pid, rev), |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?
            .ok_or(E::NotFound)?;
        let chk = write_chk(&tx, pid, rev, label, kind, meta, now)?;
        tx.commit()?;
        Ok(chk)
    }

    /// Pins an automatic checkpoint unless `rev` already has one with this label.
    pub fn pin_auto_checkpoint_once(
        &mut self,
        pid: &str,
        rev: i64,
        label: &str,
        now: i64,
    ) -> StoreResult<Option<Checkpoint>> {
        let q = "SELECT EXISTS(SELECT 1 FROM checkpoints WHERE project_id=?1 AND rev=?2 AND label=?3 AND kind='auto')";
        let pinned: bool = self.conn.query_row(q, (pid, rev, label), |r| r.get(0))?;
        if pinned {
            return Ok(None);
        }
        self.pin_checkpoint(pid, rev, label, CheckpointKind::Auto, now)
            .map(Some)
    }

    /// All of them, the newest version's first.
    pub(crate) fn list_checkpoints(&self, pid: &str) -> StoreResult<Vec<Checkpoint>> {
        let mut st = self.conn.prepare(SEL_CHKS)?;
        // SQLite reads a limit below zero as none.
        let rows = st.query_map((pid, -1i64, 0i64), row_chk)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn list_checkpoints_page(
        &self,
        pid: &str,
        offset: usize,
        limit: usize,
        max_bytes: usize,
    ) -> StoreResult<CheckpointListResponse> {
        if limit == 0 || limit > MAX_CHECKPOINT_LIST_LIMIT || max_bytes == 0 {
            return Err(E::InvalidInput(format!(
                "limit must be 1 to {MAX_CHECKPOINT_LIST_LIMIT}"
            )));
        }
        let off =
            i64::try_from(offset).map_err(|_| E::InvalidInput("offset is too large".into()))?;
        let q = "SELECT COUNT(*) FROM checkpoints WHERE project_id=?1";
        let total: usize = self.conn.query_row(q, [pid], |r| r.get(0))?;
        let mut st = self.conn.prepare(SEL_CHKS)?;
        let (mut items, mut used) = (Vec::new(), 0usize);
        for row in st.query_map((pid, limit as i64, off), row_chk)? {
            let item = row?;
            let sz = serde_json::to_vec(&item).map(|b| b.len()).unwrap_or(0);
            if !items.is_empty() && used.saturating_add(sz) > max_bytes {
                break;
            }
            used = used.saturating_add(sz);
            items.push(item);
        }
        let next = offset.saturating_add(items.len());
        let truncated = next < total;
        let next_offset = truncated.then_some(next);
        Ok(CheckpointListResponse {
            project_id: pid.into(),
            items,
            total,
            offset,
            limit,
            truncated,
            next_offset,
        })
    }

    pub fn lookup_checkpoint(
        &self,
        pid: &str,
        chk_id: &str,
    ) -> StoreResult<Option<(String, String)>> {
        Ok(self
            .conn
            .query_row(SEL_CHK_ID, (pid, chk_id), |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?)
    }

    pub fn commit_checkpoint_pin_proposal(
        &mut self,
        pid: &str,
        prop_id: &str,
        rev: i64,
        label: &str,
        now: i64,
    ) -> StoreResult<(Checkpoint, Revision)> {
        let tx = self.tx()?;
        let _ = check_committable(&tx, pid, prop_id, now)?;
        let q = "SELECT project_id,rev,blob_sha256,parent_rev,summary,created_at FROM revisions WHERE project_id=?1 AND rev=?2";
        let row = tx
            .query_row(q, (pid, rev), row_rev)
            .optional()?
            .ok_or(E::NotFound)?;
        let meta = (row.summary.clone(), row.blob_sha256.clone());
        let chk = write_chk(&tx, pid, rev, label, CheckpointKind::Manual, meta, now)?;
        let u = "UPDATE proposals SET status='committed' WHERE project_id=?1 AND id=?2";
        tx.execute(u, (pid, prop_id))?;
        tx.commit()?;
        Ok((chk, row))
    }

    pub fn rewind_to_checkpoint(
        &mut self,
        pid: &str,
        chk_id: &str,
        now: i64,
    ) -> StoreResult<Revision> {
        let vault = self.vault();
        let tx = self.tx()?;
        let head = head_rev(&tx, pid)?;
        let (label, sha): (String, String) = tx
            .query_row(SEL_CHK_ID, (pid, chk_id), |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?
            .ok_or(E::NotFound)?;
        let rom = vault.blobs.read_verified(&sha)?;
        let rev = push_rev(
            &tx,
            &vault,
            pid,
            head,
            &rom,
            format!("{BY_REWIND}{label}"),
            now,
        )?;
        tx.commit()?;
        Ok(rev)
    }
}

fn validate_project_id_and_title<'a>(id: &str, title: &'a str) -> StoreResult<&'a str> {
    let trimmed = title.trim();
    if id.trim().is_empty() || trimmed.is_empty() || trimmed.chars().count() > MAX_PROJECT_TITLE_LEN
    {
        return Err(E::InvalidInput(format!(
            "A project needs an id and a title of at most {MAX_PROJECT_TITLE_LEN} characters"
        )));
    }
    Ok(trimmed)
}

fn validate_page(offset: usize, limit: usize) -> StoreResult<(i64, i64)> {
    if limit == 0 || limit > MAX_PROJECT_LIST_LIMIT {
        return Err(E::InvalidInput(format!(
            "limit must be 1 to {MAX_PROJECT_LIST_LIMIT}"
        )));
    }
    let lim = i64::try_from(limit).map_err(|_| E::InvalidInput("limit is too large".into()))?;
    let off = i64::try_from(offset).map_err(|_| E::InvalidInput("offset is too large".into()))?;
    Ok((lim, off))
}

fn insert_project_with_checkpoint(
    tx: &Transaction<'_>,
    id: &str,
    title: &str,
    sha: &str,
    label: &str,
    now: i64,
) -> StoreResult<Checkpoint> {
    tx.execute(INS_PROJ, (id, title, sha, now))?;
    tx.execute(INS_REV, (id, 0i64, sha, None::<i64>, "base", now))?;
    let ev = json!({"project_id": id, "base_blob_sha256": sha}).to_string();
    tx.execute(INS_EVT, (id, "project.created", ev, now))?;
    write_chk(
        tx,
        id,
        0,
        label,
        CheckpointKind::Auto,
        ("base".into(), sha.into()),
        now,
    )
}

/// Where a new version is kept, and the rule it must pass first.
struct Vault {
    blobs: BlobStore,
    rule: Arc<dyn VersionRule>,
}

/// Every version after the first is made here, so none can skip the rule.
fn push_rev(
    c: &Connection,
    vault: &Vault,
    pid: &str,
    head: i64,
    rom: &[u8],
    summary: String,
    now: i64,
) -> StoreResult<Revision> {
    vault.rule.check(rom)?;
    let sha = vault.blobs.write_atomic(rom)?.as_str().to_owned();
    let rev = head
        .checked_add(1)
        .ok_or_else(|| E::InvalidInput("This project can't hold any more versions".into()))?;
    c.execute(INS_REV, (pid, rev, &sha, head, &summary, now))?;
    c.execute("UPDATE projects SET head_rev=?1 WHERE id=?2", (rev, pid))?;
    let ev = json!({"rev": rev, "blob_sha256": &sha, "summary": &summary}).to_string();
    c.execute(INS_EVT, (pid, "revision.committed", ev, now))?;
    Ok(Revision {
        project_id: pid.into(),
        rev,
        blob_sha256: sha,
        parent_rev: Some(head),
        summary,
        created_at: now,
    })
}

fn head_rev(c: &Connection, pid: &str) -> StoreResult<i64> {
    let q = "SELECT head_rev FROM projects WHERE id=?1";
    c.query_row(q, [pid], |r| r.get(0))
        .optional()?
        .ok_or(E::NotFound)
}

fn check_committable(c: &Connection, pid: &str, prop_id: &str, now: i64) -> StoreResult<i64> {
    let prop = fetch_prop(c, pid, prop_id)?;
    if prop.status != "pending" {
        return Err(E::ProposalAlreadyConsumed {
            status: prop.status,
        });
    }
    if prop.expires_at <= now {
        return Err(E::ProposalExpired);
    }
    let head = head_rev(c, pid)?;
    if prop.expected_revision != head {
        return Err(E::RevisionConflict {
            expected: prop.expected_revision,
            observed: head,
        });
    }
    Ok(head)
}

fn fetch_prop(c: &Connection, pid: &str, id: &str) -> StoreResult<Proposal> {
    c.query_row(SEL_PROP_ID, (pid, id), row_prop)
        .optional()?
        .ok_or(E::NotFound)
}

fn reject_prop(c: &Connection, mut prop: Proposal, reason: &str) -> StoreResult<Proposal> {
    if prop.status != "pending" {
        return Err(E::ProposalAlreadyConsumed {
            status: prop.status,
        });
    }
    let sql =
        "UPDATE proposals SET status='rejected',reject_reason=?1 WHERE project_id=?2 AND id=?3";
    c.execute(sql, (reason, &prop.project_id, &prop.id))?;
    let ev = json!({"proposal_id": prop.id, "reason": reason}).to_string();
    let row = (&prop.project_id, "proposal.rejected", ev, unix_now());
    c.execute(INS_EVT, row)?;
    prop.status = "rejected".into();
    prop.reject_reason = Some(reason.into());
    Ok(prop)
}

fn replaced_by(new_id: &str) -> String {
    format!("{REPLACED_BY}{new_id}")
}

/// An expired one can be replaced too. Its stored status is still "pending".
fn replace_prop(c: &Connection, pid: &str, old_id: &str, new_id: &str) -> StoreResult<Proposal> {
    let old = match fetch_prop(c, pid, old_id) {
        Err(E::NotFound) => return Err(E::CannotReplace(NotReplaceable::Unknown)),
        old => old?,
    };
    if old.status != "pending" {
        return Err(E::CannotReplace(why_closed(c, old)?));
    }
    reject_prop(c, old, &replaced_by(new_id))
}

/// Follows a closed suggestion's replacements to the newest one.
fn why_closed(c: &Connection, old: Proposal) -> StoreResult<NotReplaceable> {
    let old_id = old.id.clone();
    let (mut newest, mut seen) = (old, BTreeSet::new());
    loop {
        let reason = newest.reject_reason.as_deref().unwrap_or_default();
        let Some(next) = reason.strip_prefix(REPLACED_BY) else {
            break;
        };
        // A reason can be a person's own words, so it may lead nowhere or in a circle.
        seen.insert(newest.id.clone());
        if seen.contains(next) {
            break;
        }
        match fetch_prop(c, &newest.project_id, next) {
            Err(E::NotFound) => break,
            found => newest = found?,
        }
    }
    let how = match (&*newest.status, newest.reject_reason.as_deref()) {
        ("pending", _) => None,
        ("committed", _) => Some("approved".to_owned()),
        (_, Some(WITH_EDITS)) => Some("approved with edits".to_owned()),
        (_, Some(reason))
            if reason
                .strip_prefix(OLDER_APPROVED)
                .is_some_and(|id| !id.is_empty()) =>
        {
            Some("passed over because the older suggestion was approved with edits".to_owned())
        }
        (status, _) => Some(status.to_owned()),
    };
    Ok(match how {
        Some(how) if newest.id == old_id => NotReplaceable::Decided { how },
        how => NotReplaceable::Replaced {
            newest: newest.id,
            how,
        },
    })
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

fn row_proj(r: &Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: r.get(0)?,
        title: r.get(1)?,
        base_blob_sha256: r.get(2)?,
        head_rev: r.get(3)?,
        created_at: r.get(4)?,
    })
}

fn row_rev(r: &Row<'_>) -> rusqlite::Result<Revision> {
    Ok(Revision {
        project_id: r.get(0)?,
        rev: r.get(1)?,
        blob_sha256: r.get(2)?,
        parent_rev: r.get(3)?,
        summary: r.get(4)?,
        created_at: r.get(5)?,
    })
}

fn row_prop(r: &Row<'_>) -> rusqlite::Result<Proposal> {
    Ok(Proposal {
        id: r.get(0)?,
        project_id: r.get(1)?,
        request_id: r.get(2)?,
        expected_revision: r.get(3)?,
        patch_json: r.get(4)?,
        status: r.get(5)?,
        reject_reason: r.get(6)?,
        expires_at: r.get(7)?,
        created_at: r.get(8)?,
    })
}

fn row_evt(r: &Row<'_>) -> rusqlite::Result<StoredEvent> {
    Ok(StoredEvent {
        seq: r.get(0)?,
        project_id: r.get(1)?,
        kind: r.get(2)?,
        payload_json: r.get(3)?,
        created_at: r.get(4)?,
    })
}

fn write_chk(
    c: &Connection,
    pid: &str,
    rev: i64,
    label: &str,
    kind: CheckpointKind,
    (summary, blob_sha256): (String, String),
    now: i64,
) -> StoreResult<Checkpoint> {
    let t = label.trim();
    if pid.trim().is_empty() || t.is_empty() || t.chars().count() > MAX_CHECKPOINT_LABEL_LEN {
        return Err(E::InvalidInput(format!(
            "A checkpoint needs a name of at most {MAX_CHECKPOINT_LABEL_LEN} characters"
        )));
    }
    let mut buf = [0u8; 8];
    getrandom::fill(&mut buf).map_err(|e| E::Io(e.to_string()))?;
    let id = format!("chk-{:016x}", u64::from_be_bytes(buf));
    let k = match kind {
        CheckpointKind::Manual => "manual",
        CheckpointKind::Auto => "auto",
    };
    c.execute(INS_CHK, (&id, pid, rev, t, k, now))?;
    let ev = json!({"id": &id, "rev": rev, "label": t, "kind": k}).to_string();
    c.execute(INS_EVT, (pid, "checkpoint.pinned", ev, now))?;
    Ok(Checkpoint {
        id,
        project_id: pid.into(),
        rev,
        label: t.into(),
        kind,
        summary,
        blob_sha256,
        created_at: now,
    })
}

fn row_chk(r: &Row<'_>) -> rusqlite::Result<Checkpoint> {
    let kind = match r.get::<_, String>(4)?.as_str() {
        "manual" => CheckpointKind::Manual,
        "auto" => CheckpointKind::Auto,
        other => return Err(rusqlite::Error::InvalidColumnName(other.into())),
    };
    Ok(Checkpoint {
        id: r.get(0)?,
        project_id: r.get(1)?,
        rev: r.get(2)?,
        label: r.get(3)?,
        kind,
        summary: r.get(5)?,
        blob_sha256: r.get(6)?,
        created_at: r.get(7)?,
    })
}
