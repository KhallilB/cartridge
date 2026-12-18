# ADR-0004: In-Process libmgba Behind EmulatorCore Trait with Zero-JSON Media

## Status
Accepted (2026-12-16) — M0 spike `CRT-001` passed on macOS arm64, Ubuntu, and Windows x64.

## Context
Playtesting needs to feel immediate inside the Cartridge window without launching external emulator windows or paying JSON serialization overhead for 60 fps 240×160 frames and audio samples over Tauri IPC.

## Decision
Link `libmgba` (MPL-2.0) in-process behind a Rust `EmulatorCore` trait, playing audio natively via `cpal` and serving raw 240×160 RGBA buffers to the React `<canvas>` via Tauri binary `Response` (or custom URI protocol). Exempts isolated scenario runs, which instantiate separate `EmulatorCore` sessions with isolated save sandboxes.

## Options considered
- **In-process `libmgba` FFI + `EmulatorCore` trait + binary frames (Chosen):** Zero external windows, millisecond `Reload Latest` ROM swap, and swappable trait boundary.
- **External mGBA subprocess + Lua socket (Rejected):** Simpler build, but breaks the single-window embedded workbench requirement for primary playtesting.
- **JSON-serialized frame/audio arrays over Tauri events (Rejected):** Bottlenecks WebView IPC at 60 fps.

## Consequences
- Requires CMake + `bindgen` native build configuration and MPL-2.0 license compliance review before binary distribution.
- An unhandled segfault in `libmgba` C code terminates the host process unless moved behind `EmulatorCore` out-of-process.

## Soundness boundary
Does not provide cycle-accurate hardware debugging UI or hot-swapping ROMs without resetting incompatible save states.

## Threat model
Defends against unapproved file path loading in the emulator worker and save-state corruption across ROM revisions (mismatched artifact hashes are blocked). Does not sandbox `libmgba` C memory from the host process.

## Non-goals
- Writing a custom GBA CPU/PPU/APU emulator.
- Streaming 60 fps video frames to remote LLMs.
- Carrying incompatible save states across modified ROM revisions.

## Revisit if
`libmgba` FFI proves unstable in-process or cross-compiling CMake on Windows x64 consumes >1 week, in which case `EmulatorCore` swaps to an isolated child worker.

## Adoption
In-process `libmgba` (`MgbaCore`), `EmulatorCore` trait, zero-JSON binary `tauri::ipc::Response`, and `cpal` audio ring buffer landed in `CRT-001` (PR #7); MPL-2.0 notice added in `THIRD_PARTY_LICENSES.md`. The interactive `EmulatorService`, its `emu_*` commands, the binary `emu_frame` command, and revision-pinned save states landed in `CRT-012`.

## Validation
- **Planned:** `CRT-001` (60 fps frame + `cpal` audio on homebrew fixture) and `CRT-012` (revision-pinned save-state rejection).
- **Executed:**
  - `CRT-001` (PR #7): `libmgba` 0.10.5 builds via `cmake` + `bindgen` 0.72 on macOS arm64 (27.2s cold local build), Ubuntu, and Windows x64 CI.
  - `mgba_ffi` unit tests boot `CRT-016` homebrew ROM, step 60 frames to red (`[255, 0, 0, 255]`), inject `GBA_KEY_A` to flip green (`[0, 255, 0, 255]`) in ~80–85 ms (~1.1 ms/frame), drain stereo PCM non-blocking via `rtrb`, and reject invalid/truncated ROMs with `EmulatorError::InvalidRom`.
  - Binary `153,600`-byte RGBA `tauri::ipc::Response` and `<canvas>` `ImageData` path verified (`cargo test --workspace` + `npm test`); persistent `cpal` owner thread verified with headless CI fallback across macOS, Linux, and Windows.
  - `CRT-012`: save states tagged `(artifact_sha256, core_version)` reload only on the same ROM bytes and core build and otherwise fail with `STATE_INCOMPATIBLE`; `emu_reload_latest` boots the head revision in a fresh core and carries the battery save over within a project (`emulator::service`, `runtime::emulator`, and `mgba_ffi` tests).

## Links
- [ADR-0001](ADR-0001-tauri-pure-rust-in-process.md)
- [CRT-001](../../.waveboard/tasks/CRT-001.md)
