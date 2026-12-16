# ADR-0001: Tauri v2 + Pure-Rust In-Process Backend Over Electron + Sidecars

## Status
Proposed (2026-12-15) — gated on M0 spikes (`CRT-001`, `CRT-002`, `CRT-003`).

## Context
Cartridge needs a cross-platform desktop workbench (macOS arm64, Windows x64) that edits GBA ROMs, runs `libmgba`, persists revision history, and serves MCP clients. Keeping Node.js, `.NET` (`HexManiac.Core`), and an external emulator as separate sidecars adds IPC hops, cross-platform packaging complexity, and macOS WPF/GDI+ risk. The premise that could fail is that a pure-Rust Gen 3 `.toml` engine and `libmgba` Rust FFI can be built faster in M0 than wrapping `.NET` and Node.

## Decision
Build Cartridge as a single-binary Tauri v2 application with an all-Rust backend (`src-tauri`) and a React/TypeScript WebView (`src/`), with zero `.NET` or Node sidecar processes. Exempts `crates/mcp-stdio-shim`, a tiny Rust binary spawned by stdio-only MCP clients to proxy to the running app.

## Options considered
- **Tauri v2 + pure-Rust backend (Chosen):** Single ~15 MB native binary, direct `rusqlite`/`libmgba` FFI, and no `.NET` or Node runtime bundling.
- **Electron + Node runtime + `.NET` HMA sidecar (Rejected):** Faster TS prototyping, but forces multi-runtime IPC, `.NET` macOS compatibility risk, and heavier installer packaging.
- **Tauri v2 + Node/Python sidecars (Rejected):** Adds a Rust IPC hop while still paying the cost of bundling external runtimes.

## Consequences
- Drops `HexManiac.Core` (`.NET`) reuse; requires implementing Gen 3 binary parsing (`gen3_engine.rs`) and BPS patching (`bps.rs`) in Rust.
- Requires CMake + `bindgen` build setup for `libmgba` on macOS arm64 and Windows x64.

## Soundness boundary
Does not guarantee `libmgba` C-FFI stability against arbitrary malformed ROMs; a C segfault in-process crashes the host unless isolated via `EmulatorCore` out-of-process fallback.

## Threat model
Defends against sidecar version drift, orphaned background daemons, and unauthenticated local sidecar ports. Does not defend against malicious C memory corruption inside `libmgba` itself.

## Non-goals
- Supporting `.NET` or WPF UI plugins.
- Maintaining both Electron and Tauri shells.
- Running a Node.js backend inside the desktop bundle.

## Revisit if
`CRT-001` (`libmgba` FFI) or `CRT-003` (Gen 3 TOML editing) fails to build cleanly on macOS arm64 or Windows x64 within the 3–4 day M0 spike.

## Adoption
Pending M0 (`CRT-001`..`CRT-004`).

## Validation
- **Planned:** `CRT-001` (`libmgba` FFI boot), `CRT-002` (pure-Rust BPS), `CRT-003` (Emerald `.toml` edit), and `cargo check --workspace`.
- **Executed:** None yet (pre-M0).

## Links
- [Technical Specification](../technical-spec.md)
- [ADR-0004](ADR-0004-in-process-libmgba-zero-json-media.md)
