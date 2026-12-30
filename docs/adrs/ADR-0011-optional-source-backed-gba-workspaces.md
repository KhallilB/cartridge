# ADR-0011: Optional Source-Backed GBA Workspaces and Sandboxed External Build Boundary

## Status
Accepted (2026-12-29)

## Context
`ADR-0001` enforces zero sidecars for Cartridge's core runtime, and `ADR-0003` explicitly scopes out automatic binary-to-C decompilation. Binary ROM editing with free-space repointing and event-script bytecode (`ADR-0010`) covers most content creation, but cannot cleanly support custom C game mechanics, new battle engines, new move battle animations, expanded structs, or brand-new GBA games without fragile ARM assembly injection. Meanwhile, mature open-source GBA decomp repositories (`pret/pokeemerald`, `rh-hideout/pokeemerald-expansion`, `pret/pokefirered`) and clean-room GBA frameworks (`butano`, `agb`) already provide structured source trees (`map.json`, `scripts.inc`, `.pory`, `.png`/`.pal`, C headers) and native asset/script compilers (`gbagfx`, `Poryscript`, `Porytiles`) that compile to `.gba` artifacts.

## Decision
Add an optional `SourceWorkspaceAdapter` (`Layer 3`) behind `CapabilityKind::SourceBuild` that maps an existing local GBA source repository into Cartridge's standard `EntitySchema` / `AuthoringBundle` / `ProposalDraft` pipeline and invokes an explicit, user-approved external build command in a sandboxed workspace runner to produce a verified `.gba` artifact for `EmulatorService` — while keeping Binary ROM mode 100% zero-sidecar and untouched (`ADR-0001`).

## Options considered
- **Optional `SourceWorkspaceAdapter` with explicit build boundary (Chosen):** Unlocks full C-level total conversions and clean-room GBA games by reusing existing decomp/homebrew toolchains; keeps default binary `.gba` mode zero-sidecar; reuses Cartridge's approval bar, MapCanvas, MCP tools, and `libmgba` playtesting unchanged.
- **Embed a C compiler / `devkitARM` toolchain inside Cartridge (Rejected):** Massive binary bloat, cross-platform licensing/packaging burden, and breaks single-binary maintainability.
- **Build an automatic binary-to-C decompiler inside Cartridge (Rejected):** Unreliable recompilation, multi-year reverse-engineering scope, and duplicates existing community decomps.

## Consequences
- Introduces an explicit, opt-in exception to `ADR-0001`'s zero-sidecar rule *only* for projects opened in Source Workspace mode with a user-configured, allowlisted build profile; Binary ROM projects remain strictly in-process with zero subprocesses.
- Source Workspace projects store file-level patch proposals (unified text diffs + compiled `.gba` artifact SHA-256) rather than raw ROM byte offsets, while still committing through `src-tauri/src/runtime/` as the sole mutation authority.
- Users opting into Source Workspace mode must have the project's native build toolchain (`make` + `devkitARM`/`agbcc` or `cargo` for `agb`) installed locally; missing toolchains fail closed with a clear `SourceBuild` capability diagnostic.

## Soundness boundary
- Guarantees path confinement to the opened workspace root, timeout/cancellation bounds on build subprocesses, and SHA-256 verification of the built `.gba` output before loading into `libmgba`.
- Does not guarantee that arbitrary user C edits compile without errors; compiler diagnostics are captured and returned as structured `AuthoringDiagnostic` entries so the user or agent can fix them.

## Threat model
- Defends against arbitrary shell execution by MCP agents: external build commands come only from explicit, user-approved workspace build profiles (`CommitMutation` / local approval), never from arbitrary shell strings passed by an agent; file writes are confined via canonicalized path checks inside the workspace root.
- Does not sandbox the user's own local compiler toolchain against malicious Makefiles inside an untrusted repository the user explicitly chose to open and approve.

## Non-goals
- Bundling `devkitARM`, `agbcc`, or `make` inside Cartridge's installer.
- Automatic binary-to-decomp migration from an arbitrary `.gba` file.
- Supporting remote/cloud build farms in the initial `SourceWorkspaceAdapter`.

## Revisit if
- External build latency exceeds 10 seconds on incremental edits and breaks interactive playtest iteration, or if `SourceWorkspaceAdapter` requires leaking source-tree assumptions into `src-tauri/src/runtime/` or `src/`.

## Adoption
Owned by `src-tauri/src/runtime/` and `src-tauri/src/adapters/` (`Pending post-MVP: CRT-057, CRT-058`).

## Validation
- **Planned:** Integration tests in `CRT-057` (path confinement, allowlisted build runner, timeout handling, clean-room fixture build → `libmgba` load) and `CRT-058` (`DecompGen3Adapter` parsing and round-tripping clean-room `map.json`/`scripts.inc`/header fixtures).
- **Executed:** None yet (Proposed).

## Links
- [Authoring & Extensibility Architecture](../authoring-and-extensibility-architecture.md)
- [ADR-0001: Tauri v2 + pure-Rust in-process backend](ADR-0001-tauri-pure-rust-in-process.md)
- [ADR-0003: Three-layer game-agnostic adapters](ADR-0003-three-layer-game-agnostic-adapters.md)
- [ADR-0010: Game-agnostic authoring contracts and agent reconciliation](ADR-0010-agnostic-authoring-ir-and-agent-reconciliation.md)
