# ADR-0003: Three-Layer Game-Agnostic Adapters with Declarative Gen 3 TOML Profiles

## Status
Accepted (2026-12-15).

## Context
GBA ROMs are flat compiled binaries with no self-describing schema. Hardcoding Pokémon Emerald offsets into the core runtime or React UI would lock Cartridge to one game, while guessing offsets on modified ROM hacks risks silent binary corruption.

## Decision
Separate Cartridge into Layer 1 (`PlatformAdapter` for any `.gba` ROM), Layer 2 (`Gen3Adapter` driven by declarative `.toml` profiles with fail-closed `[signatures]`), and Layer 3 (`GameAdapter` emitting `EntitySchema` and `CapabilityDescriptor` to drive UI and MCP). No core runtime, DB, or UI module may import game-specific constants.

## Options considered
- **3-layer split + declarative `.toml` Gen 3 profiles (Chosen):** Any `.gba` plays immediately; adding FireRed/Ruby/Sapphire requires only `.toml` files; non-Pokémon games plug in via `GameAdapter`.
- **Hardcoded Emerald structs in core + UI (Rejected):** Fast for 1 game, forces a rewrite for the second title.
- **Heuristic pointer scanning on unknown ROM hacks (Rejected):** High risk of corrupting repointed data; violates fail-closed safety.

## Consequences
- Modified/repointed ROM hacks that fail `[signatures]` downgrade to Layer 1 read-only/play mode rather than exposing semantic writes.
- UI forms must be rendered dynamically from `EntitySchema` rather than hand-crafted per entity.

## Soundness boundary
Structural `[signatures]` verify expected pointer/table invariants at load time, not full gameplay progression correctness after edits.

## Threat model
Defends against corrupting unknown or repointed ROMs via guessed offsets and leaking game-specific assumptions into the platform core. Does not validate arbitrary user-authored `.toml` profiles from untrusted sources.

## Non-goals
- Supporting repointed/expanded binary ROM hacks in MVP without explicit profiles.
- Hardcoding Nintendo DS archive formats in the GBA platform layer.
- Automatic binary-to-decomp source migration.

## Revisit if
A second Gen 3 title (FireRed) or a non-Pokémon GBA game requires primitives that `EntitySchema` and `CapabilityDescriptor` cannot express cleanly.

## Adoption
Owned by `src-tauri/src/sdk/` and `src-tauri/src/adapters/` (`CRT-003`, `CRT-004`, `CRT-006`).

## Validation
- **Planned:** `CRT-003` (Emerald `.toml` + fail-closed signature test) and `CRT-006` (Layer 1 + Layer 2 conformance).
- **Executed:** None yet (pre-M0).

## Links
- [ADR-0001](ADR-0001-tauri-pure-rust-in-process.md)
- [CRT-006](../../.waveboard/tasks/CRT-006.md)
