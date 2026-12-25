# ADR-0009: One Checksummed Battery-Save File per Project

## Status
Accepted (2026-12-18). Extends [ADR-0002](ADR-0002-single-mutation-authority-and-sqlite-blobs.md) and [ADR-0004](ADR-0004-in-process-libmgba-zero-json-media.md).

## Context
Save states are rejected once ROM bytes change (`CRT-012`), so the in-game battery save is the only way back to the same spot after an edit. It lived in memory only and was lost on app exit or project switch. A battery save is at most 128 KiB, is rewritten in place many times per session, and is player progress rather than project history. This assumes one Cartridge process per app data folder.

## Decision
Keep the latest battery save of each project in its own file, `<app data>/battery-saves/<SHA-256 of project id>.save`, replaced by temp file, sync, and atomic rename. The file holds a format marker, the project id's hash, a SHA-256 of the save, and the save bytes. `persistence/` owns the format, `runtime/` connects it to `EmulatorService` through the `SaveStore` trait, and the emulator module does no file I/O. Save-state slots stay in memory.

The emulator writes before it switches projects, on `RunEvent::Exit`, and from a background thread every two seconds if the bytes changed.

## Options considered
- **One file per project (Chosen):** Keeps only the latest bytes, needs no schema migration, and a damaged save cannot affect the project database.
- **Content-addressed blob referenced from SQLite (Rejected):** Blobs are immutable and have no garbage collection, so every in-game save would leave one behind, and it needs a migration for data that has no history.
- **Let mGBA write its own `.sav` file (Rejected):** Moves file I/O onto the frame thread inside C code, with no checksum or atomic replace.

## Consequences
- A crash can lose up to about two seconds of saving.
- The background copy can catch a game halfway through saving. The next copy corrects it; a crash in between leaves the half-written save, as pulling the power would on hardware.
- Undoing or rewinding a ROM revision does not rewind the battery save.
- A crash during a write can leave a temp file of up to 128 KiB in the folder.
- Switching projects writes and reads save files while the emulator is locked, so a slow disk delays the switch.
- mGBA reports a short save until it has detected the chip size. `MgbaCore` completes it from the installed save, so a stored save never shrinks.
- If the old project's save cannot be written, switching projects fails and the old session keeps running.

## Soundness boundary
Detects damaged, truncated, or misplaced files, not a valid older file restored by an outside tool. It does not check that a save makes sense to an edited ROM.

## Threat model
Defends against partial writes, disk corruption, path tricks in caller-supplied project ids, and one project's save reaching another. Does not defend against a local user editing files in the app data folder.

## Non-goals
- Importing or exporting `.sav` files.
- Several saves per project, or save history.
- Storing save states on disk.

## Revisit if
Users need save history or save export, or two app processes must share one data folder.

## Adoption
Owned by `src-tauri/src/persistence/battery_saves.rs` and `src-tauri/src/emulator/service.rs` (`CRT-048`).

## Validation
- **Planned:** Tests for service restart, A to B to A switching, missing and damaged files, failed reads and writes, and background writes.
- **Executed:**
  - `cargo test` covers all of the planned cases, app exit, a save chip that grows after detection, and save states loaded across that change, with clean-room ROMs.
  - Running the desktop app on macOS: a save made right after a background write reached disk when the app quit, and did not when the process was killed.

## Links
- Extends [ADR-0002](ADR-0002-single-mutation-authority-and-sqlite-blobs.md) and [ADR-0004](ADR-0004-in-process-libmgba-zero-json-media.md)
- [CRT-048](../../.waveboard/tasks/CRT-048.md), [CRT-012](../../.waveboard/tasks/CRT-012.md)
- Amended by [ADR-0020](ADR-0020-one-device-holds-a-projects-game.md): kept copies of a save, and saving them as files.
