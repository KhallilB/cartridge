use rusqlite::{Connection, TransactionBehavior};

use crate::persistence::store::{PersistenceError, StoreResult};

const SCHEMA_VERSION: i64 = 1;
const PRAGMAS: &str = "PRAGMA journal_mode=WAL;PRAGMA foreign_keys=ON;PRAGMA synchronous=NORMAL;PRAGMA busy_timeout=5000;";
const V1_SCHEMA: &str = "\
CREATE TABLE IF NOT EXISTS projects (\
  id TEXT PRIMARY KEY, title TEXT NOT NULL, base_blob_sha256 TEXT NOT NULL,\
  head_rev INTEGER NOT NULL, created_at INTEGER NOT NULL);\
CREATE TABLE IF NOT EXISTS revisions (\
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,\
  rev INTEGER NOT NULL, blob_sha256 TEXT NOT NULL, parent_rev INTEGER,\
  summary TEXT NOT NULL, created_at INTEGER NOT NULL, PRIMARY KEY (project_id, rev));\
CREATE TABLE IF NOT EXISTS proposals (\
  id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,\
  request_id TEXT NOT NULL, expected_revision INTEGER NOT NULL, patch_json TEXT NOT NULL,\
  status TEXT NOT NULL CHECK (status IN ('pending','committed','rejected','expired')),\
  reject_reason TEXT, expires_at INTEGER NOT NULL, created_at INTEGER NOT NULL,\
  UNIQUE (project_id, request_id));\
CREATE TABLE IF NOT EXISTS events (\
  seq INTEGER PRIMARY KEY AUTOINCREMENT,\
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,\
  kind TEXT NOT NULL, payload_json TEXT NOT NULL, created_at INTEGER NOT NULL);\
CREATE INDEX IF NOT EXISTS idx_events_project_seq ON events(project_id, seq);";

/// Configure WAL pragmas and run version-guarded DDL migrations.
pub fn initialize(conn: &mut Connection) -> StoreResult<()> {
    conn.execute_batch(PRAGMAS)?;
    let ver: i64 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0))?;
    match ver {
        0 => {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute_batch(V1_SCHEMA)?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            Ok(tx.commit()?)
        }
        SCHEMA_VERSION => Ok(()),
        other => Err(PersistenceError::Db(format!("unsupported version {other}"))),
    }
}
