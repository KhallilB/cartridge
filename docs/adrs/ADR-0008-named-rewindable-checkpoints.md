# ADR-0008: Named Rewindable Checkpoints on Append-Only Revisions

## Status
Accepted (2026-12-18). Extends [ADR-0002](ADR-0002-single-mutation-authority-and-sqlite-blobs.md).

## Context
[ADR-0002](ADR-0002-single-mutation-authority-and-sqlite-blobs.md) records every committed save or approved agent proposal as an append-only row in `revisions` backed by an immutable SHA-256 ROM blob. As users iterate quickly with an agent, raw revision numbers (`r1`..`r40`) become hard to scan when deciding where to rewind. Users need a way to group work into meaningful, named checkpoints and rewind safely without destroying history.

## Decision
Add a lightweight `checkpoints` table (`id`, `project_id`, `rev`, `label`, `kind`, `created_at`) via an append-only `rusqlite_migration` referencing `revisions(project_id, rev)`. Users can pin any committed revision as a named checkpoint (`kind = 'manual'`), and the runtime auto-pins key milestones (`kind = 'auto'`: initial import, BPS export, major multi-entity agent batches). Rewinding to a checkpoint always copies that checkpoint's immutable `blobs/sha256/` artifact into a new forward revision (`rev + 1`) so history remains strictly append-only and rewinds themselves are undoable.

## Options considered
- **Separate `checkpoints` table referencing `revisions` + forward-only rewind (Chosen):** Keeps `revisions` immutable and simple, supports multiple or auto/manual checkpoints cleanly, and requires zero blob duplication because rewind reuses the existing SHA-256 artifact.
- **Squashing/rewriting older `revisions` rows into checkpoints (Rejected):** Destroys per-step agent auditability and breaks the "nothing is lost" invariant in `docs/design-language.md`.
- **Client-side-only checkpoint labels in `localStorage` (Rejected):** Loses checkpoints across restarts/exports and breaks single-authority durability in SQLite.

## Consequences
- Adds a 5th core SQLite table (`checkpoints`) via an append-only migration in `src-tauri/src/persistence/migrations/` (updating the 4-table count in [ADR-0002](ADR-0002-single-mutation-authority-and-sqlite-blobs.md)).
- Look Inside (`CRT-037`) and in-app chat (`CRT-040`) can group revisions between checkpoints while the Cartridge's side ridges stay bounded to the latest 6 commits.

## Soundness boundary
Checkpoints pin committed revisions only; unsaved local form edits in the inspector are not checkpointed until saved or approved.

## Threat model
Defends against accidental history loss during aggressive agent iteration by guaranteeing every rewind is a forward commit against a verified SHA-256 blob. Does not defend against external deletion of `blobs/sha256/`.

## Non-goals
- Branching/merging DAG histories (history stays linear forward-only).
- Automatic per-keystroke snapshots.
- Exporting checkpoint metadata inside `.bps` patches.

## Revisit if
Projects routinely exceed 500 revisions and need garbage collection of unpinned intermediate blobs while retaining checkpoint-pinned blobs.

## Adoption
Owned by `src-tauri/src/persistence/` and `src-tauri/src/runtime/` (`CRT-038`), surfaced in Look Inside (`CRT-037`) and in-app chat (`CRT-040`).

## Validation
- **Planned:** Persistence and runtime tests in `CRT-038` proving migration `validate()`, manual/auto checkpoint pinning, foreign-key enforcement, and forward-only rewind preserving prior revisions.
- **Executed:** None yet (Pending M2/M3 implementation).

## Links
- Extends [ADR-0002](ADR-0002-single-mutation-authority-and-sqlite-blobs.md)
- [CRT-038](../../.waveboard/tasks/CRT-038.md), [CRT-037](../../.waveboard/tasks/CRT-037.md)
