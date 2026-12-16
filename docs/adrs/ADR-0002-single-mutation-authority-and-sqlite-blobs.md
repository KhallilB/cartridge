# ADR-0002: Single Mutation Authority with 4-Table SQLite WAL and Immutable Blobs

## Status
Accepted (2026-12-15).

## Context
Both the React WebView and external MCP agents (`agy`, `Claude Code`, `Codex CLI`) inspect and mutate the same ROM project. Allowing UI components or MCP handlers to write ROM files independently risks silent overwrites, corrupted base ROMs, and lost undo history.

## Decision
Route all project mutations through a single-writer Rust `CommandRegistry` backed by a 4-table `rusqlite` WAL database (`projects`, `revisions`, `proposals`, `events`) and immutable content-addressed `blobs/sha256/` artifacts. Exempts transient local React form/brush state prior to staging a proposal.

## Options considered
- **Single Rust CommandRegistry + 4-table SQLite WAL + SHA-256 blobs (Chosen):** Guarantees atomic commits, CAS `expected_revision` conflict detection, immutable base ROMs, and minimal MVP schema surface.
- **Direct file edits with Git-backed binary commits (Rejected):** Git handles 32 MB binary diffs poorly and lacks structured proposal/approval state.
- **12-table normalized entity index in SQLite for MVP (Rejected):** Premature indexing complexity before query latency justifies derived tables.

## Consequences
- Every edit materializes a 32 MB content-addressed blob on commit (mitigated by SHA-256 deduplication and explicit future GC).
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
32 MB blob materialization exceeds 2 s on reference hardware or derived entity queries exceed 150 ms p95, requiring delta-compressed storage or an index table.

## Adoption
Enforced in `src-tauri/src/runtime/` and `src-tauri/src/persistence/` (`CRT-005`, `CRT-007`).

## Validation
- **Planned:** Fault-injection tests and CAS `REVISION_CONFLICT` unit tests in `CRT-005`.
- **Executed:** None yet (pre-M0).

## Links
- [Technical Specification](../technical-spec.md)
- [CRT-005](../../.waveboard/tasks/CRT-005.md)
