# ADR-0002: Single Mutation Authority with 4-Table SQLite WAL and Immutable Blobs

## Status
Accepted (2026-12-15).

## Context
Both the React WebView and external MCP agents (`agy`, `Claude Code`, `Codex CLI`) inspect and mutate the same ROM project. Allowing UI components or MCP handlers to write ROM files independently risks silent overwrites, corrupted base ROMs, and lost undo history.

## Decision
Route all project mutations through a single-writer Rust `CommandRegistry` backed by a 4-table `rusqlite` WAL database (`projects`, `revisions`, `proposals`, `events`), embedded append-only SQL migrations via `rusqlite_migration` (`PRAGMA user_version`), and immutable content-addressed `blobs/sha256/` artifacts. Exempts transient local React form/brush state prior to staging a proposal.

## Options considered
- **Single Rust CommandRegistry + 4-table `rusqlite` WAL + `rusqlite_migration` + SHA-256 blobs (Chosen):** Guarantees atomic `BEGIN IMMEDIATE` commits, CAS `expected_revision` conflict detection, immutable base ROMs, validated versioned SQL migrations, and zero ORM or async-pool overhead.
- **ORM / async SQL layer (`diesel`, `sea-orm`, or `sqlx`) (Rejected for MVP):** Adds heavy proc-macro compile times or async connection pools that fight SQLite's synchronous single-writer queue (`CRT-007`) and buys little over 4 tables with explicit row mappers.
- **Direct file edits with Git-backed binary commits (Rejected):** Git handles 32 MB binary diffs poorly and lacks structured proposal/approval state.
- **12-table normalized entity index in SQLite for MVP (Rejected):** Premature indexing complexity before query latency justifies derived tables.

## Schema evolution & ORM considerations
- **Migrations are append-only:** Add new numbered files under `src-tauri/src/persistence/migrations/` (never edit or reorder shipped migrations), omit `BEGIN`/`COMMIT` and `PRAGMA user_version` inside SQL files, and keep `schema::migrations().validate()` in unit tests so broken SQL or foreign-key violations fail in CI.
- **Keep SQLite pragmas per connection:** Apply `journal_mode=WAL`, `foreign_keys=ON`, `synchronous=NORMAL`, and `busy_timeout=5000` before running `to_latest(conn)`.
- **Stay raw-SQL while the schema stays small:** Hand-written parameterized SQL gives exact control over `TransactionBehavior::Immediate` and CAS conflict errors without hiding queries behind an ORM abstraction.

## Consequences
- Every edit materializes a 32 MB content-addressed blob on commit (mitigated by SHA-256 deduplication and explicit future GC).
- Future GC must keep every blob named by a project base, a revision, or a pending `replace_rom` proposal; the last is named only inside `proposals.patch_json` (`CRT-019`).
- Concurrent human and agent edits serialize via `REVISION_CONFLICT` rather than auto-merging.

## Soundness boundary
Protects against concurrent/partial writes inside Cartridge, not against external tools mutating files inside `blobs/sha256/` behind the app's back.

## Threat model
Defends against silent base-ROM corruption, stale agent proposals overwriting newer human edits, and partial-write crashes. Does not defend against OS-level disk corruption.

## Non-goals
- Multi-user real-time CRDT merging on binary ROMs.
- Derived SQLite full-text/graph index tables in MVP.
- Storing unencrypted AI provider API keys in SQLite.

## Revisit if
- 32 MB blob materialization exceeds 2 s on reference hardware or derived entity queries exceed 150 ms p95, requiring delta-compressed storage or an index table.
- **ORM integration trigger:** Revisit adopting `diesel` or `sea-orm` only if Cartridge drops the 4-table cap and grows past ~15 relational tables with dynamic multi-table joins/filters where hand-written `rusqlite` row mappers become a recurring maintenance bug source, or if persistence moves off embedded single-writer SQLite to a multi-writer client-server database.

## Adoption
Enforced in `src-tauri/src/runtime/` and `src-tauri/src/persistence/` (`CRT-005`, `CRT-007`).

## Validation
- **Planned:** Fault-injection tests and CAS `REVISION_CONFLICT` unit tests in `CRT-005`.
- **Executed:** `CRT-005` unit suite (`cargo test --manifest-path src-tauri/Cargo.toml persistence::`) proves WAL/4-table reopen, `rusqlite_migration` `validate()` + future-version fail-closed check, atomic SHA-256 blob dedup/integrity/traversal rejection, proposal idempotency/expiry, CAS `RevisionConflict` zero-partial-write, and forward-only undo.

## Links
- [CRT-005](../../.waveboard/tasks/CRT-005.md)
