-- Named & auto-pinned rewindable checkpoints (ADR-0008).
-- Managed by rusqlite_migration via PRAGMA user_version; do not add BEGIN/COMMIT here.

CREATE TABLE checkpoints (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    rev INTEGER NOT NULL,
    label TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('manual', 'auto')),
    created_at INTEGER NOT NULL,
    FOREIGN KEY (project_id, rev) REFERENCES revisions(project_id, rev) ON DELETE CASCADE
);

CREATE INDEX idx_checkpoints_project_rev ON checkpoints(project_id, rev DESC);
