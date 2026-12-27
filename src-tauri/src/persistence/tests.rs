use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use rusqlite::Connection;

use crate::persistence::blobs::BlobStore;
use crate::persistence::schema;
use crate::persistence::store::{NewProposal, PersistenceError, ProjectStore};

static TEST_DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let n = TEST_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "cartridge-crt005-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp test dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn assert_send<T: Send>() {}

#[test]
fn project_store_is_send() {
    assert_send::<ProjectStore>();
}

#[test]
fn migrations_validate_and_reject_future_schema_version() {
    schema::migrations()
        .validate()
        .expect("embedded SQLite migrations must validate cleanly");

    let dir = TempDir::new("future-schema");
    {
        let conn = Connection::open(dir.path.join("cartridge.db")).expect("open raw db");
        conn.pragma_update(None, "user_version", 999)
            .expect("set future user_version");
    }

    let err = match ProjectStore::open_unchecked(&dir.path) {
        Ok(_) => panic!("future schema version must fail closed"),
        Err(err) => err,
    };
    assert!(
        matches!(err, PersistenceError::Db(_)),
        "expected Db error for future schema version, got {err:?}"
    );
}

#[test]
fn sqlite_wal_foreign_keys_four_tables_and_reopen() {
    let dir = TempDir::new("wal-reopen");
    {
        let mut store = ProjectStore::open_unchecked(&dir.path).expect("open store");
        let project = store
            .create_project("proj-1", "Clean Room Demo", b"base-rom-v0")
            .expect("create project");
        assert_eq!(project.head_rev, 0);
        assert_eq!(store.list_revisions("proj-1").expect("revs").len(), 1);
        let events = store.list_events_after("proj-1", 0).expect("events");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, "project.created");
    }

    // Verify SQLite pragmas and all 4 tables directly on disk.
    let conn = Connection::open(dir.path.join("cartridge.db")).expect("open raw db");
    let journal_mode: String = conn
        .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
        .expect("journal_mode");
    assert_eq!(journal_mode.to_lowercase(), "wal");

    let user_version: i64 = conn
        .query_row("PRAGMA user_version;", [], |r| r.get(0))
        .expect("user_version");
    assert_eq!(user_version, 2);

    for table in [
        "projects",
        "revisions",
        "proposals",
        "events",
        "checkpoints",
    ] {
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |r| r.get(0),
            )
            .expect("query table");
        assert_eq!(exists, 1, "expected table {table}");
    }
    drop(conn);

    // Reopen through ProjectStore and confirm data and foreign keys persist.
    let mut reopened = ProjectStore::open_unchecked(&dir.path).expect("reopen store");
    let loaded = reopened
        .get_project("proj-1")
        .expect("get reopened project");
    assert_eq!(loaded.title, "Clean Room Demo");
    assert_eq!(loaded.head_rev, 0);
    assert_eq!(
        reopened
            .blobs()
            .read_verified(&loaded.base_blob_sha256)
            .expect("read base blob"),
        b"base-rom-v0"
    );

    // Proposing against a non-existent project fails cleanly.
    let err = reopened
        .propose(NewProposal {
            id: "prop-missing".into(),
            project_id: "does-not-exist".into(),
            request_id: "req-1".into(),
            expected_revision: 0,
            patch_json: "{}".into(),
            expires_at: 2_000,
            replaces: None,
        })
        .expect_err("missing project must fail");
    assert_eq!(err, PersistenceError::NotFound);
}

#[test]
fn atomic_blob_store_dedup_integrity_and_path_traversal_rejection() {
    let dir = TempDir::new("blobs");
    let blobs = BlobStore::open(&dir.path).expect("open blob store");

    let d1 = blobs.write_atomic(b"clean-room-rom").expect("write first");
    let d2 = blobs.write_atomic(b"clean-room-rom").expect("write dedup");
    assert_eq!(d1, d2);
    assert_eq!(d1.as_str().len(), 64);
    assert!(blobs.exists(d1.as_str()));
    assert_eq!(
        blobs.read_verified(d1.as_str()).expect("read verified"),
        b"clean-room-rom"
    );

    // Reject path traversal, short hex, uppercase hex, and non-hex strings.
    let invalid_digests = [
        "../etc/passwd",
        "../../secret",
        "deadbeef",
        &d1.as_str().to_uppercase(),
        &"g".repeat(64),
        "",
    ];
    for bad in invalid_digests {
        assert!(!blobs.exists(bad), "exists must reject {bad:?}");
        let err = blobs.read_verified(bad).expect_err("must reject invalid");
        assert!(
            matches!(err, PersistenceError::InvalidInput(_)),
            "expected InvalidInput for {bad:?}, got {err:?}"
        );
    }

    // Valid digest that does not exist returns NotFound.
    let missing = "0".repeat(64);
    assert!(!blobs.exists(&missing));
    assert_eq!(
        blobs.read_verified(&missing),
        Err(PersistenceError::NotFound)
    );

    // Corrupting the blob on disk is caught by read_verified.
    let blob_path = dir.path.join("blobs").join("sha256").join(d1.as_str());
    fs::write(&blob_path, b"corrupted-data").expect("corrupt blob");
    let err = blobs
        .read_verified(d1.as_str())
        .expect_err("must detect corruption");
    assert_eq!(
        err.to_string(),
        "Cartridge's copy of this version of the game is damaged, so it can't be opened"
    );
    assert!(matches!(
        err,
        PersistenceError::BlobIntegrityMismatch { .. }
    ));
}

#[test]
fn proposal_idempotency_expiry_and_consumed_rejection() {
    let dir = TempDir::new("proposals");
    let mut store = ProjectStore::open_unchecked(&dir.path).expect("open store");
    store
        .create_project("p1", "Test", b"rom-v0")
        .expect("create");

    // Idempotent retry on (project_id, request_id) returns original proposal.
    let first = store
        .propose(NewProposal {
            id: "prop-1".into(),
            project_id: "p1".into(),
            request_id: "req-idem".into(),
            expected_revision: 0,
            patch_json: r#"{"op":"replace"}"#.into(),
            expires_at: 100,
            replaces: None,
        })
        .expect("propose 1");
    let retry = store
        .propose(NewProposal {
            id: "prop-1-retry".into(),
            project_id: "p1".into(),
            request_id: "req-idem".into(),
            expected_revision: 0,
            patch_json: r#"{"op":"replace"}"#.into(),
            expires_at: 999,
            replaces: None,
        })
        .expect("propose retry");
    assert_eq!(first, retry);

    // Returning the old proposal here would report a new edit as staged and drop it.
    for (patch, rev) in [(r#"{"op":"different"}"#, 0), (r#"{"op":"replace"}"#, 1)] {
        let reused = store.propose(NewProposal {
            id: "prop-1-reused".into(),
            project_id: "p1".into(),
            request_id: "req-idem".into(),
            expected_revision: rev,
            patch_json: patch.into(),
            expires_at: 999,
            replaces: None,
        });
        assert!(
            matches!(&reused, Err(PersistenceError::InvalidInput(m)) if m.contains("request_id")),
            "{reused:?}"
        );
    }

    // Expired proposal is rejected without mutating head_rev.
    let exp_err = store
        .commit_proposal("p1", "prop-1", b"rom-v1", 100)
        .expect_err("expired commit must fail");
    assert_eq!(exp_err, PersistenceError::ProposalExpired);
    assert_eq!(store.get_project("p1").expect("proj").head_rev, 0);

    // Valid commit succeeds, then re-committing or rejecting fails as already consumed.
    let rev1 = store
        .commit_proposal("p1", "prop-1", b"rom-v1", 50)
        .expect("commit before expiry");
    assert_eq!(rev1.rev, 1);

    let recommit = store
        .commit_proposal("p1", "prop-1", b"rom-v2", 51)
        .expect_err("recommit must fail");
    assert_eq!(
        recommit,
        PersistenceError::ProposalAlreadyConsumed {
            status: "committed".into()
        }
    );

    // Rejecting a pending proposal succeeds, then committing it fails as consumed.
    let p2 = store
        .propose(NewProposal {
            id: "prop-2".into(),
            project_id: "p1".into(),
            request_id: "req-2".into(),
            expected_revision: 1,
            patch_json: "{}".into(),
            expires_at: 500,
            replaces: None,
        })
        .expect("propose 2");
    let rejected = store
        .reject_proposal("p1", &p2.id, "user declined")
        .expect("reject");
    assert_eq!(rejected.status, "rejected");
    assert_eq!(rejected.reject_reason.as_deref(), Some("user declined"));

    let commit_rejected = store
        .commit_proposal("p1", &p2.id, b"rom-v2", 100)
        .expect_err("committing rejected proposal must fail");
    assert_eq!(
        commit_rejected,
        PersistenceError::ProposalAlreadyConsumed {
            status: "rejected".into()
        }
    );
    assert_eq!(store.get_project("p1").expect("proj").head_rev, 1);
}

#[test]
fn cas_revision_conflict_rejects_stale_proposal_without_partial_writes() {
    let dir = TempDir::new("cas-conflict");
    let mut store = ProjectStore::open_unchecked(&dir.path).expect("open store");
    store
        .create_project("p1", "CAS Test", b"rom-v0")
        .expect("create");

    let prop_a = store
        .propose(NewProposal {
            id: "prop-a".into(),
            project_id: "p1".into(),
            request_id: "req-a".into(),
            expected_revision: 0,
            patch_json: r#"{"edit":"a"}"#.into(),
            expires_at: 1_000,
            replaces: None,
        })
        .expect("propose a");
    let prop_b = store
        .propose(NewProposal {
            id: "prop-b".into(),
            project_id: "p1".into(),
            request_id: "req-b".into(),
            expected_revision: 0,
            patch_json: r#"{"edit":"b"}"#.into(),
            expires_at: 1_000,
            replaces: None,
        })
        .expect("propose b");

    let rev1 = store
        .commit_proposal("p1", &prop_a.id, b"rom-v1-a", 100)
        .expect("commit a");
    assert_eq!(rev1.rev, 1);

    let blobs_dir = dir.path.join("blobs").join("sha256");
    let blobs_before = fs::read_dir(&blobs_dir).expect("read blobs dir").count();
    let events_before = store.list_events_after("p1", 0).expect("events").len();

    let err = store
        .commit_proposal("p1", &prop_b.id, b"rom-v1-b-should-not-write", 101)
        .expect_err("stale proposal must fail with RevisionConflict");
    assert_eq!(
        err,
        PersistenceError::RevisionConflict {
            expected: 0,
            observed: 1,
        }
    );

    // Zero partial DB rows and zero new blobs written on conflict.
    assert_eq!(store.get_project("p1").expect("proj").head_rev, 1);
    assert_eq!(store.list_revisions("p1").expect("revs").len(), 2);
    assert_eq!(
        store.get_proposal("p1", &prop_b.id).expect("prop b").status,
        "pending"
    );
    assert_eq!(
        store.list_events_after("p1", 0).expect("events").len(),
        events_before
    );
    let blobs_after = fs::read_dir(&blobs_dir).expect("read blobs dir").count();
    assert_eq!(blobs_after, blobs_before);
}

#[test]
fn forward_only_undo_preserves_history_and_reuses_immutable_blob() {
    let dir = TempDir::new("undo");
    let mut store = ProjectStore::open_unchecked(&dir.path).expect("open store");
    let project = store
        .create_project("p1", "Undo Test", b"rom-v0")
        .expect("create");

    let p1 = store
        .propose(NewProposal {
            id: "prop-1".into(),
            project_id: "p1".into(),
            request_id: "req-1".into(),
            expected_revision: 0,
            patch_json: "{}".into(),
            expires_at: 1_000,
            replaces: None,
        })
        .expect("propose 1");
    let rev1 = store
        .commit_proposal("p1", &p1.id, b"rom-v1", 10)
        .expect("commit 1");

    let p2 = store
        .propose(NewProposal {
            id: "prop-2".into(),
            project_id: "p1".into(),
            request_id: "req-2".into(),
            expected_revision: 1,
            patch_json: "{}".into(),
            expires_at: 1_000,
            replaces: None,
        })
        .expect("propose 2");
    let rev2 = store
        .commit_proposal("p1", &p2.id, b"rom-v2", 20)
        .expect("commit 2");
    assert_eq!(rev2.rev, 2);

    // Stale expected_head_rev fails with RevisionConflict.
    let stale_err = store
        .undo_to_revision("p1", 0, 1)
        .expect_err("stale undo must fail");
    assert_eq!(
        stale_err,
        PersistenceError::RevisionConflict {
            expected: 1,
            observed: 2,
        }
    );

    // Undo from rev 2 back to rev 0 creates rev 3 pointing to rev 0's immutable blob.
    let rev3 = store.undo_to_revision("p1", 0, 2).expect("undo to rev 0");
    assert_eq!(rev3.rev, 3);
    assert_eq!(rev3.parent_rev, Some(2));
    assert_eq!(rev3.blob_sha256, project.base_blob_sha256);

    let revs = store.list_revisions("p1").expect("list revisions");
    assert_eq!(revs.len(), 4);
    assert_eq!(revs[0].rev, 0);
    assert_eq!(revs[0].blob_sha256, project.base_blob_sha256);
    assert_eq!(revs[1].rev, 1);
    assert_eq!(revs[1].blob_sha256, rev1.blob_sha256);
    assert_eq!(revs[2].rev, 2);
    assert_eq!(revs[2].blob_sha256, rev2.blob_sha256);
    assert_eq!(revs[3].rev, 3);
    assert_eq!(revs[3].blob_sha256, project.base_blob_sha256);

    assert_eq!(
        store
            .blobs()
            .read_verified(&rev3.blob_sha256)
            .expect("read rev 3 blob"),
        b"rom-v0"
    );
}

#[test]
fn checkpoint_migration_foreign_keys_and_store_roundtrip() {
    schema::migrations()
        .validate()
        .expect("embedded SQLite migrations must validate cleanly");

    let dir = TempDir::new("checkpoints");
    let mut store = ProjectStore::open_unchecked(&dir.path).expect("open store");
    let proj = store
        .create_project("p1", "Checkpoint Test", b"rom-v0")
        .expect("create p1");
    let _other = store
        .create_project("p2", "Other Project", b"rom-other")
        .expect("create p2");

    // Foreign-key enforcement rejects checkpoints pointing to a non-existent (project_id, rev).
    {
        let conn = Connection::open(dir.path.join("cartridge.db")).expect("open raw db");
        conn.execute_batch("PRAGMA foreign_keys=ON;")
            .expect("enable foreign keys");
        let fk_err = conn.execute(
            "INSERT INTO checkpoints (id, project_id, rev, label, kind, created_at) VALUES ('chk-bad', 'p1', 99, 'Invalid', 'manual', 10)",
            [],
        );
        assert!(fk_err.is_err(), "foreign key must reject unknown revision");
    }

    // Empty/whitespace labels and unknown revisions fail closed.
    let blank_err = store
        .pin_checkpoint(
            "p1",
            0,
            "   ",
            crate::persistence::store::CheckpointKind::Manual,
            10,
        )
        .expect_err("whitespace label must fail");
    assert!(matches!(blank_err, PersistenceError::InvalidInput(_)));
    assert_eq!(
        store.pin_checkpoint(
            "p1",
            42,
            "Missing Rev",
            crate::persistence::store::CheckpointKind::Manual,
            10,
        ),
        Err(PersistenceError::NotFound)
    );

    // Commit rev 1 and pin checkpoints on rev 0 and rev 1.
    let prop = store
        .propose(NewProposal {
            id: "prop-1".into(),
            project_id: "p1".into(),
            request_id: "req-1".into(),
            expected_revision: 0,
            patch_json: "{}".into(),
            expires_at: 1_000,
            replaces: None,
        })
        .expect("propose");
    let rev1 = store
        .commit_proposal("p1", &prop.id, b"rom-v1", 20)
        .expect("commit rev 1");

    let c0 = store
        .pin_checkpoint(
            "p1",
            0,
            "  Base Snapshot  ",
            crate::persistence::store::CheckpointKind::Manual,
            30,
        )
        .expect("pin rev 0");
    assert_eq!(c0.label, "Base Snapshot");
    assert_eq!(c0.summary, "base");
    assert_eq!(c0.blob_sha256, proj.base_blob_sha256);

    let c1 = store
        .pin_checkpoint(
            "p1",
            rev1.rev,
            "After Edit",
            crate::persistence::store::CheckpointKind::Auto,
            40,
        )
        .expect("pin rev 1");
    assert_eq!(c1.summary, "proposal:prop-1");

    // Newest-first ordering: rev DESC, created_at DESC, id DESC.
    let page = store
        .list_checkpoints_page("p1", 0, 50, 64 * 1024)
        .expect("list checkpoints");
    assert_eq!(page.total, 2);
    assert!(!page.truncated);
    assert_eq!(page.next_offset, None);
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.items[0].id, c1.id);
    assert_eq!(page.items[1].id, c0.id);

    // Pagination and byte-budget truncation advance cursor without stalling.
    let p_one = store
        .list_checkpoints_page("p1", 0, 1, 64 * 1024)
        .expect("page 1");
    assert_eq!(
        (p_one.items.len(), p_one.truncated, p_one.next_offset),
        (1, true, Some(1))
    );
    assert_eq!(p_one.items[0].id, c1.id);
    let p_two = store
        .list_checkpoints_page("p1", 1, 1, 64 * 1024)
        .expect("page 2");
    assert_eq!(
        (p_two.items.len(), p_two.truncated, p_two.next_offset),
        (1, false, None)
    );
    assert_eq!(p_two.items[0].id, c0.id);
    // Tiny byte budget still emits at least 1 item so cursor never stalls.
    let tiny = store
        .list_checkpoints_page("p1", 0, 50, 1)
        .expect("tiny budget page");
    assert_eq!(
        (tiny.items.len(), tiny.truncated, tiny.next_offset),
        (1, true, Some(1))
    );
    assert!(matches!(
        store.pin_checkpoint(
            "p1",
            0,
            &"x".repeat(257),
            crate::persistence::store::CheckpointKind::Manual,
            41
        ),
        Err(PersistenceError::InvalidInput(why))
            if why == "A checkpoint needs a name of at most 256 characters"
    ));
    assert!(matches!(
        store.list_checkpoints_page("p1", 0, 201, 64 * 1024),
        Err(PersistenceError::InvalidInput(why)) if why == "limit must be 1 to 200"
    ));

    // Rewind to c0 creates forward-only rev 2 without duplicating blobs or mutating history.
    let blobs_dir = dir.path.join("blobs").join("sha256");
    let blobs_before = fs::read_dir(&blobs_dir).expect("blobs dir").count();
    let rev2 = store
        .rewind_to_checkpoint("p1", &c0.id, 50)
        .expect("rewind to c0");
    assert_eq!(rev2.rev, 2);
    assert_eq!(rev2.parent_rev, Some(1));
    assert_eq!(rev2.blob_sha256, proj.base_blob_sha256);
    assert_eq!(rev2.summary, "Rewind to checkpoint: Base Snapshot");
    assert_eq!(
        fs::read_dir(&blobs_dir).expect("blobs dir").count(),
        blobs_before
    );
    assert_eq!(store.list_revisions("p1").expect("revs").len(), 3);

    // Cross-project and unknown checkpoints fail closed with NotFound.
    assert_eq!(
        store.rewind_to_checkpoint("p2", &c0.id, 51),
        Err(PersistenceError::NotFound)
    );
    assert_eq!(
        store.rewind_to_checkpoint("p1", "chk-does-not-exist", 52),
        Err(PersistenceError::NotFound)
    );

    // Corrupting the target blob fails closed without advancing head_rev.
    let blob_path = blobs_dir.join(&proj.base_blob_sha256);
    fs::write(&blob_path, b"corrupted").expect("corrupt blob");
    let corrupt_err = store
        .rewind_to_checkpoint("p1", &c0.id, 53)
        .expect_err("corrupt blob must fail closed");
    assert!(matches!(
        corrupt_err,
        PersistenceError::BlobIntegrityMismatch { .. }
    ));
    assert_eq!(store.get_project("p1").expect("proj").head_rev, 2);
}

#[test]
fn create_project_with_checkpoint_rolls_back_atomically_on_failure() {
    let dir = TempDir::new("atomic-import");
    let mut store = ProjectStore::open_unchecked(&dir.path).expect("open store");

    // Failing checkpoint validation inside the combined transaction rolls back the project row.
    let err = store
        .create_project_with_checkpoint("p-atomic", "Atomic ROM", b"rom-atomic", "   ", 100)
        .expect_err("blank initial checkpoint label must fail");
    assert!(matches!(err, PersistenceError::InvalidInput(_)));
    assert_eq!(
        store.get_project("p-atomic"),
        Err(PersistenceError::NotFound)
    );
    assert!(store.list_revisions("p-atomic").expect("revs").is_empty());

    // Retrying with the same project_id succeeds because nothing was committed on failure.
    let (proj, chk) = store
        .create_project_with_checkpoint(
            "p-atomic",
            "Atomic ROM",
            b"rom-atomic",
            "Initial import",
            101,
        )
        .expect("retry succeeds atomically");
    assert_eq!(proj.id, "p-atomic");
    assert_eq!(chk.label, "Initial import");
    assert_eq!(chk.rev, 0);
}

#[test]
fn multi_project_base_blob_sharing_lifecycle_and_distinct_library() {
    let dir = TempDir::new("multi-proj-library");
    let mut store = ProjectStore::open_unchecked(&dir.path).expect("open store");
    let blobs_dir = dir.path.join("blobs").join("sha256");
    let count_blobs = || {
        fs::read_dir(&blobs_dir)
            .expect("read blobs dir")
            .filter_map(Result::ok)
            .count()
    };

    let (p1, _) = store
        .create_project_with_checkpoint("p1", "Hack One", b"base-rom-a", "Initial import", 100)
        .expect("create p1");
    let base_a = p1.base_blob_sha256.clone();
    assert_eq!(count_blobs(), 1);

    // Creating a second project from the same base blob writes zero extra blobs and pins rev 0.
    let (p2, chk2, verified_bytes) = store
        .create_project_from_base("p2", "Hack Two", &base_a, "Initial import", 200)
        .expect("create p2 from base");
    assert_eq!(p2.base_blob_sha256, base_a);
    assert_eq!(p2.head_rev, 0);
    assert_eq!(chk2.rev, 0);
    assert_eq!(chk2.label, "Initial import");
    assert_eq!(verified_bytes, b"base-rom-a");
    assert_eq!(count_blobs(), 1);
    assert_eq!(store.list_revisions("p2").expect("p2 revs").len(), 1);

    // Fail closed on duplicate id, blank title, bad sha, missing blob.
    assert!(matches!(
        store.create_project_from_base("p2", "Dup", &base_a, "Initial import", 201),
        Err(PersistenceError::InvalidInput(_))
    ));
    assert!(matches!(
        store.create_project_from_base("p3", "   ", &base_a, "Initial import", 201),
        Err(PersistenceError::InvalidInput(_))
    ));
    assert!(matches!(
        store.create_project_from_base("p3", "Bad Sha", "not-hex", "Initial import", 201),
        Err(PersistenceError::InvalidInput(_))
    ));
    assert_eq!(
        store.create_project_from_base("p3", "Missing", &"0".repeat(64), "Initial import", 201),
        Err(PersistenceError::NotFound)
    );

    // Add a second distinct base ROM so library grouping and pagination can be verified.
    let (p3, _) = store
        .create_project_with_checkpoint("p3", "Other ROM", b"base-rom-b", "Initial import", 150)
        .expect("create p3");
    let base_b = p3.base_blob_sha256.clone();
    assert_eq!(count_blobs(), 2);

    // Deterministic paginated project list (created_at DESC, id ASC).
    let (page1, total) = store.list_projects_page(0, 2).expect("page 1");
    assert_eq!(total, 3);
    assert_eq!(
        page1.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        ["p2", "p3"]
    );
    let (page2, _) = store.list_projects_page(2, 2).expect("page 2");
    assert_eq!(
        page2.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        ["p1"]
    );

    // Distinct base ROMs grouped with project_count, newest-used first.
    let (groups, group_total) = store.list_distinct_base_blobs(0, 10).expect("groups");
    assert_eq!(group_total, 2);
    assert_eq!(groups[0].base_blob_sha256, base_a);
    assert_eq!(groups[0].project_count, 2);
    assert_eq!(groups[0].latest_created_at, 200);
    assert_eq!(groups[1].base_blob_sha256, base_b);
    assert_eq!(groups[1].project_count, 1);

    // Rename updates title, records event, and fails closed on empty title or unknown id.
    let renamed = store
        .rename_project("p2", "  Hack Two Renamed  ", 250)
        .expect("rename");
    assert_eq!(renamed.title, "Hack Two Renamed");
    assert_eq!(
        store.get_project("p2").expect("get p2").title,
        "Hack Two Renamed"
    );
    assert!(store
        .list_events_after("p2", 0)
        .expect("events")
        .iter()
        .any(|e| e.kind == "project.renamed"));
    assert!(matches!(
        store.rename_project("p2", "   ", 251),
        Err(PersistenceError::InvalidInput(_))
    ));
    assert_eq!(
        store.rename_project("missing", "Valid", 251),
        Err(PersistenceError::NotFound)
    );

    // Delete cascades project rows while preserving the shared base blob for sibling p1.
    let deleted = store.delete_project("p2").expect("delete p2");
    assert_eq!(deleted.id, "p2");
    assert_eq!(store.get_project("p2"), Err(PersistenceError::NotFound));
    assert!(store.list_revisions("p2").expect("p2 revs").is_empty());
    assert_eq!(count_blobs(), 2);
    assert_eq!(
        store
            .blobs()
            .read_verified(&base_a)
            .expect("shared blob intact"),
        b"base-rom-a"
    );
    assert_eq!(store.get_project("p1").expect("p1 intact").id, "p1");
    assert_eq!(store.delete_project("p2"), Err(PersistenceError::NotFound));
}

#[test]
fn a_replacement_that_cannot_be_stored_leaves_the_old_one_waiting() {
    let dir = TempDir::new("replace-atomic");
    let mut store = ProjectStore::open_unchecked(&dir.path).expect("open");
    store.create_project("p", "Game", b"rom").expect("project");
    let suggestion = |id: &str, replaces: Option<&str>| NewProposal {
        id: id.into(),
        project_id: "p".into(),
        request_id: id.into(),
        expected_revision: 0,
        patch_json: "{}".into(),
        expires_at: 1_000,
        replaces: replaces.map(Into::into),
    };
    let old = store.propose(suggestion("old", None)).expect("old");
    let events = store.list_events_after("p", 0).expect("events");
    // The new one can't be stored once the old one has been rejected.
    let raw = Connection::open(dir.path.join("cartridge.db")).expect("open raw db");
    raw.execute_batch(
        "CREATE TRIGGER full BEFORE INSERT ON proposals
         WHEN (SELECT status FROM proposals WHERE id='old')='rejected'
         BEGIN SELECT RAISE(ABORT, 'no room'); END;",
    )
    .expect("trigger");

    let failed = store.propose(suggestion("new", Some("old")));
    assert!(
        matches!(&failed, Err(PersistenceError::Db(why)) if why.contains("no room")),
        "{failed:?}"
    );
    assert_eq!(store.list_proposals("p").expect("list"), [old]);
    assert_eq!(store.list_events_after("p", 0).expect("events"), events);

    raw.execute_batch("DROP TRIGGER full").expect("drop");
    let new = store.propose(suggestion("new", Some("old")));
    assert_eq!(new.expect("the same request works later").status, "pending");
}
