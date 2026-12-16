-- Initial 4-table Cartridge schema (ADR-0002).
-- Managed by rusqlite_migration via PRAGMA user_version; do not add BEGIN/COMMIT here.

CREATE TABLE projects (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    base_blob_sha256 TEXT NOT NULL,
    head_rev INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE revisions (
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    rev INTEGER NOT NULL,
    blob_sha256 TEXT NOT NULL,
    parent_rev INTEGER,
    summary TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (project_id, rev)
);

CREATE TABLE proposals (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    request_id TEXT NOT NULL,
    expected_revision INTEGER NOT NULL,
    patch_json TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('pending', 'committed', 'rejected', 'expired')),
    reject_reason TEXT,
    expires_at INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (project_id, request_id)
);

CREATE TABLE events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE INDEX idx_events_project_seq ON events(project_id, seq);
