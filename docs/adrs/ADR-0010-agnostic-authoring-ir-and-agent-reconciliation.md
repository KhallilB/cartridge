# ADR-0010: Game-Agnostic Authoring Contracts, Script IR, Asset Pipeline, and Declarative Agent Reconciliation

## Status
Accepted (2026-12-29)

## Context
Cartridge's MVP `GameAdapter` (`src-tauri/src/sdk/game.rs`, `ADR-0003`) supports reading and updating existing fixed-size entities via `StagedEdit` and `BytePatch`. Creating brand-new game content — NPCs, characters, sprites, map events, dialogue, and scripted sequences — requires variable-length growth, cross-entity references, binary/source script compilation, and graphics encoding. If those authoring primitives are implemented as ad-hoc Pokémon Emerald commands, Cartridge loses its 3-layer agnosticism and AI agents are forced into brittle multi-step byte-level workflows.

## Decision
Extend `src-tauri/src/sdk/` with game-agnostic authoring contracts — schema-advertised CRUD (`Create`/`Update`/`Delete`), typed `EntityRef` fields, a structured `ScriptIr` AST with adapter-advertised verb tables, hardware-level `AssetSpec` codecs (indexed/RGBA PNG to GBA 4bpp/BGR555/VRAM-safe LZ77 in `gba_codec.rs` / `gba_platform.rs`, using `png` and `quantette` in `src-tauri/Cargo.toml` while keeping `sdk/` pure `serde`+`std`, with `IndexedExact`, `PreservePalette`, and `Quantize` palette modes), and a single declarative `authoring_reconcile` bundle pipeline that resolves `$ref` graphs, validates dry-runs, emits machine-actionable `AuthoringDiagnostic` objects, and stages one atomic `ProposalDraft` through `src-tauri/src/runtime/`.

## Options considered
- **Declarative SDK authoring IR + `authoring_reconcile` (Chosen):** Works identically across binary ROM adapters (`Gen3Adapter`, FireRed, expanded bases) and future source-backed adapters (`ADR-0011`); lets agents submit desired state with `$ref`s and self-correct from structured diagnostics in one turn; preserves single mutation authority and UI approval gates.
- **Imperative per-feature Gen 3 commands (`add_emerald_npc`, `write_xse_hex`) (Rejected):** Hardcodes Gen 3 assumptions into runtime/MCP/UI, violates `ADR-0003`, and forces agents to manually coordinate offsets, pointers, and partial failures across multiple calls.
- **Raw hex/patch-only authoring for advanced edits (Rejected):** Unsafe on repointed data, unreadable in Before/After approval UI, and high failure rate for AI agents.

## Consequences
- `src-tauri/src/sdk/` grows with pure data models (`ScriptProgram`, `AssetSpec`, `AuthoringBundle`, `AuthoringDiagnostic`) while remaining strictly dependency-free (`serde` + `std` only).
- Adapters that opt into creation or script editing must explicitly advertise capabilities (`EntityCreate`, `ScriptEdit`, `AssetImport`, `MapAuthor`) and fail closed with structured diagnostics when a ROM/profile cannot safely allocate or verify pointers.
- `ScriptIr` must carry a `RawOp` escape hatch so unknown game-specific opcodes round-trip losslessly without breaking decompilation or re-encoding.

## Soundness boundary
- Validates structural schemas, `$ref` graphs, palette/tile budgets, free-space bounds, and pointer validity; does not formally prove game-story solvability or softlock freedom (which remains verified via deterministic `libmgba` playtesting in `CRT-014`/`CRT-043`).

## Threat model
- Defends against partial multi-entity mutations, dangling cross-entity pointers, silent ROM data overwrite during repointing, and unvalidated external asset payloads causing OOM or out-of-bounds writes.
- Does not defend against maliciously crafted `.toml` profiles from untrusted sources (same boundary as `ADR-0003`).

## Non-goals
- Automatic binary-to-C decompilation of compiled `.gba` ROMs.
- Runtime ARM/Thumb assembly generation or arbitrary machine-code hook injection by agents.
- Auto-expanding vanilla Gen 3 binary move-particle tables or replacing the battle-animation VM on binary ROMs (brand-new attacks and custom battle mechanics belong in `ADR-0011` source workspaces).
- Allowing MCP agents to bypass `RiskLevel::CommitMutation` local approval gates.

## Revisit if
- A second GBA genre (non-RPG, e.g., platformer or tactics game) cannot express its entity creation, sprite import, or event triggers cleanly via `EntitySchema`, `AssetSpec`, and `ScriptIr`.

## Adoption
Owned by `src-tauri/src/sdk/`, `src-tauri/src/runtime/`, `src-tauri/src/adapters/`, and `src-tauri/src/mcp/` (`Pending post-MVP: CRT-049..CRT-056`).

## Validation
- **Planned:** Unit/conformance tests in `CRT-049`, `CRT-050`, `CRT-051`, `CRT-052`, `CRT-053`, `CRT-054`, `CRT-055` proving fail-closed diagnostics, `$ref` cycle rejection, lossless `RawOp` round-trip, and deterministic 4bpp/BGR555/LZ77 encoding on clean-room fixtures.
- **Executed:** None yet (Proposed).

## Links
- [Authoring & Extensibility Architecture](../authoring-and-extensibility-architecture.md)
- [ADR-0002: Single runtime mutation authority](ADR-0002-single-mutation-authority-and-sqlite-blobs.md)
- [ADR-0003: Three-layer game-agnostic adapters](ADR-0003-three-layer-game-agnostic-adapters.md)
- [ADR-0011: Optional source-backed GBA workspaces](ADR-0011-optional-source-backed-gba-workspaces.md)
