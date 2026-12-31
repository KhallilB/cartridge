# ADR-0021: Declared Members, Derived Values, Three Honest States, and Safe Repointing

## Status
Accepted (2026-12-26). Approved for implementation across PR 4, PR 5, and PR 6 per the [editable characters design](../superpowers/specs/2026-12-26-editable-characters-design.md).

## Context
Records with repeating members today rely on hardcoded party logic in `src-tauri/src/adapters/gen3_engine.rs` (`PartyLayout`, `PartyFieldKind`, `parse_party_field_name`). That exposes only two values per member (an identifier and a level), cannot represent ordered lists, scaled numbers, bitfields, or worked-out values, and gives people and agents no honest way to tell apart a value that is editable now, a value the game can store once room is made, and a value the game never stores directly.

At the same time, `verify_table_integrity` refuses any descendant ROM whose member-table pointer, layout flags, or member count differs from rev-0. That fail-closed check prevents silent corruption, but also blocks in-place layout upgrades, adding members, and repointing grown tables into verified free space.

The premise that could fail: a supported game stores each record's members in one of a small set of profile-declared layouts, and any repointed table can fit inside profile-declared free-space ranges that were empty in rev-0 without colliding with game code or other tables.

## Decision
The SDK adds generic contracts for repeating members, new value kinds, worked-out (derived) values, and three honest field availability states; binary adapters declare member layouts and free-space ranges in profiles, and provenance verification accepts only rev-0 addresses or verified non-overlapping allocations inside declared free space.

- **Three honest states (`FieldAvailability`):** Every field on a record is either `stored` (editable now), `can_be_stored` (supported by the game, with a plain reason and optional upgrade action when the current layout lacks room), or `not_stored` (read-only or worked out, with a plain reason). Screens and agents receive the exact same states through `RecordView` (`entity_get` and `change_preview`).
- **Generic SDK only:** `src-tauri/src/sdk/`, `src-tauri/src/runtime/`, `src-tauri/src/mcp/`, and `src/` remain 100% game-agnostic (ADR-0003). Game-specific words, formulas, and binary layouts live strictly in `src-tauri/profiles/*.toml` and `src-tauri/src/adapters/`.
- **Backward compatibility:** Existing field names (such as `party_0_lvl` and `party_0_species`) remain stable and editable after layout upgrades. Previously stored proposals in SQLite remain readable and previewable against their `expected_revision` (pending pre-upgrade proposals become `stale` under optimistic concurrency once a newer revision commits, and remain committable if rewound to their base revision).
- **Shared-word invariant & three-layer limits:** Two values sharing a byte or multi-byte word always merge into one `BytePatch` in `stage_edit`. Bounds and structural rules (such as list length, gapless lists, max list nesting depth of 1, bitset minimums, non-empty `ScaledIntValue` with `deny_unknown_fields`, and monotonic layout-upgrade flags) are checked consistently by the screen, runtime preview/proposal, and adapter save path.
- **Evolved provenance guard (`verify_table_integrity`):** `verify_rom_bytes` checks all repointable tables (member tables in PR 5 and sentinel-terminated learnsets in PR 6) against one shared cross-table free-space span ledger:
  - If `orig.size == 0`, require `current.size == 0 && current.ptr == 0`; if `orig.size > 0`, require `min_count <= current.size <= max_count`.
  - If `current.ptr == orig.ptr` (in-place): require total byte size `<=` rev-0 size, AND if another record shares `orig.ptr` and still has `current.ptr == orig.ptr`, require `current.flags == orig.flags`.
  - If `current.ptr != orig.ptr` (repointed): require alignment, full containment of `[offset .. offset + total_bytes]` (including terminator bytes for sentinel-terminated tables) inside one profile-declared `[[free_space]]` range, every byte equal to `fill_byte` in rev-0 `BaseProvenance`, and zero overlap with any other entry in the cross-table ledger.
  - The lists of people, doors, triggers and signs on each map follow the same rule in the same ledger (CRT-054): the rev-0 address with no more entries than rev-0, or their own aligned span in empty free space. The block that holds their counts and addresses never moves. An agent's byte suggestion can't add to these lists or leave a door that leads nowhere. Undo, checkpoints and patch files aren't held to that.
  - A script in free space is found by reading every script that people, triggers, signs and maps run, wherever it starts. What it keeps there may not overlap a moved table, and that includes the part of a script that runs into or out of free space. If a part there can't be read to its end, or the scripts are too long to check, nothing more can be put in free space. The game still opens, unless a moved table is on what was read or on where a part starts. A part of the original that can't be read is left out. Scripts started only by other game code aren't found.
  - Profile loading rejects any `[[free_space]]` range overlapping `[signatures]`, fixed tables, or another `[[free_space]]` range. Pointing into another record's rev-0 table or outside `[[free_space]]` remains strictly refused (`DowngradedToLayer1`).
- **Shared pointers copy on move & atomic batch allocation:** When two records share a rev-0 member pointer, any layout upgrade or resize copies only the edited record into free space and leaves the other record untouched, warning before saving. `stage_each_with_base` threads a single `AllocationSession` seeded with `(base.rom, rom)` across every edit in a batch so multi-record proposals never allocate overlapping spans.

Named contract and format additions (all additive/optional):

| Where | Added |
| --- | --- |
| `sdk/schema.rs` | `EntitySchema.members` (`MemberSchema` with `order_field`, `new_slot_sentinel`), `FieldType::{I32, ScaledInt, Bitset, List}` (max list nesting depth 1), `FieldValue::{I32, ScaledInt, Bitset, List}`, `FieldDisplay::{member_group, link_schema}` |
| `sdk/view.rs` & `sdk/game.rs` | `NameEntry.detail`, `OutcomePiece.summary`, `FieldAvailability`, `EnableStorageAction`, `DerivedValue`, `DerivedListItem`, `ValueOrigin`, `RecordView::{availability, derived}`, default-delegating `GameAdapter::{view_entity_with_base, view_entities_with_base}` |
| Runtime & MCP | `EntityGetResponse::{availability, derived}`, optional `query`/`offset`/`limit` on `entity_names` |
| Profile TOML | Declarative `[tables.<id>.members]` + layout variants (optional `size_field`/`flags_field` with `terminator_u16` for sentinel-terminated tables), `kind` extensions (`i8`, `i16`, `u32`, `i32`, `bool`, `scaled_int`, `bitset`, `list`), `bits` on 8/16/32-bit words, missing-state reasons, `[[free_space]]` ranges, per-table shape checks |
| `src-tauri/AGENTS.md` | Updated provenance guard rule in PR 5 documenting the verified `[free_space]` exemption |

## Options considered
- **Option A — Generic SDK primitives + profile-declared layouts + verified `[free_space]` guard (Chosen):** Keeps the runtime, MCP tools, and WebView completely game-agnostic (proven with two non-RPG/crew clean-room adapters), keeps one mutation authority (`change_preview` -> `entity_propose` -> `proposal_commit`), and preserves P0 fail-closed safety during repointing by cross-checking every repointed span against immutable rev-0 `BaseProvenance`.
- **Option B — Game-specific member editor & separate repoint command (Rejected):** Faster for one game, but violates ADR-0003, creates a second mutation path outside record edits, and makes agents see a different model from screens.
- **Option C — Relax `verify_table_integrity` to trust any in-bounds ROM pointer (Rejected):** Allows silent pointer aliasing across records or overwrites into executable code and unrelated tables, violating the fail-closed provenance boundary.
- **Option D — Expose raw stored integers for scaled fields and let UI/agents convert (Rejected):** Forces agents to invert integer floor-division scaling by hand and risks silently writing a display value (e.g., `31`) into a raw `0..=255` field.

## Consequences
- Profiles reject unknown keys (`#[serde(deny_unknown_fields)]`), so older Cartridge builds cannot load profiles using the new declarative member or `[free_space]` sections.
- Adding a derived value requires adapter logic or declarative profile rules; games without them simply omit `derived` and keep working as before.
- `verify_table_integrity` must track allocated free-space spans across all repointable tables in a ROM during verification, adding a small linear pass over repointed records.
- Repointing into `[free_space]` is append-style per edit; reclaiming abandoned free-space blocks left by prior revisions is deferred until needed.
- Supporting tables (PR 6) each require their own shape check so a damaged table disables only that table instead of downgrading the whole game.

## Soundness boundary
- A free-space range check verifies that bytes match `fill_byte` in both rev-0 and the current ROM, but cannot prove that an unverified external ROM hack left that range unused; profiles still require a verified rev-0 `base_sha256`.
- Derived values reflect the engine's documented deterministic rules for vanilla binary logic; custom assembly patches that alter generation formulas are not detected.
- Scaled numbers with raw values above `raw_max` are shown raw without guessing and are never rewritten unless the user explicitly changes them.
- Unusual-but-legal choices (such as a skill outside a species's normal learnset) produce a non-blocking `OutcomeNote`, not a refusal.

## Threat model
Defends against:
- Repointing overwrites into code, signatures, or another record's table (blocked by rev-0 empty-byte verification, non-overlap checks, and signature overlap rejection).
- Silent corruption of shared member buffers when two records share a rev-0 pointer (blocked by copy-on-move and pre-save warnings).
- Silent scale or bitfield corruption when editing packed bytes/words or scaled integers (blocked by single-patch word merging and typed `ScaledIntValue`).
- Agents or screens fabricating editable states for values the ROM cannot store (blocked by `FieldAvailability`).

Outside this defense:
- Profiles loaded from untrusted sources (same boundary as ADR-0003).
- Arbitrary ROM expansion past the GBA 32 MiB address space.

## Non-goals
- Editing player save-file party data (`CRT-135`; mutating battery saves is a different user promise from editing the game).
- Editing wild encounter tables (`CRT-136`).
- Adding new game code or C/assembly hooks to store fields that vanilla binary structs omit (belongs with source-backed workspaces in ADR-0011 / `CRT-058`).

## Revisit if
- A supported game's member layout cannot be expressed with declared variants, lists, bitsets, scaled ints, and derived values.
- Append-style free-space allocation exhausts declared `[free_space]` in normal editing sessions and requires compaction/reclamation.
- Preview latency with derived values and member views exceeds the 150 ms budget established in ADR-0016.

## Adoption
Owned by `src-tauri/src/sdk/`, `src-tauri/src/runtime/`, `src-tauri/src/adapters/gen3*`, `src-tauri/profiles/`, and `src/outcome/` + `src/inspector/`. Delivered across three pull requests:
- **PR 4 (`CRT-121`–`CRT-128`):** Declared members, new value kinds, derived values, three honest states, Gen 3 profile expansion, unified UI, agent tools, and two clean-room proof adapters.
- **PR 5 (`CRT-052`, `CRT-129`–`CRT-131`):** Free-space allocator, in-place layout upgrades, repointing, updated provenance guard, and atomic member add/remove/reorder.
- **PR 6 (`CRT-132`–`CRT-134`):** Supporting tables (facility preset sets, species, moves, items, growable learnsets) and bidirectional cross-record links.

## Validation
- **Planned:**
  - `cargo test --workspace` covering declared members, shared-word patch merging, scaled int math, derived Now/After updates, three-layer limits, free-space non-overlap, provenance guard refusals, and two non-RPG/crew adapters in `src-tauri/tests/adding_a_game.rs`.
  - `npm run typecheck && npm run lint && npm test` covering collapsible member editing, ordered list keyboard/drag reorder, three honest states, derived live updates, cross-record jump with unsaved edits, and 390 px / accessibility checks.
  - Opt-in `#[ignore]`d `CARTRIDGE_EMERALD_ROM` verification tests printing zero retail names or values.
- **Executed:** None yet (design phase).

## Links
- Extends [ADR-0003](ADR-0003-three-layer-game-agnostic-adapters.md), [ADR-0016](ADR-0016-profiles-describe-record-outcomes.md), and [ADR-0017](ADR-0017-adapters-describe-maps-and-map-people-are-editable.md).
- Companion design: [Editable characters design](../superpowers/specs/2026-12-26-editable-characters-design.md).
- Related: [ADR-0006](ADR-0006-kbui-and-cartridge-cast-layer.md), [ADR-0010](ADR-0010-agnostic-authoring-ir-and-agent-reconciliation.md), [ADR-0011](ADR-0011-optional-source-backed-gba-workspaces.md).
- Tickets: `CRT-052`, `CRT-058`, `CRT-121` through `CRT-136`.
