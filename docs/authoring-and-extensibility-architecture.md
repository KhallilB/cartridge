# Game-Agnostic Authoring, Extensibility & Agent Reconciliation Architecture

This document defines how Cartridge grows beyond read/edit of fixed-size Pokémon Emerald records into **creating new characters, NPCs, sprites, maps, event scripts, and full custom GBA games** — while staying game-agnostic (`ADR-0003`), fail-closed, and easy for AI agents to reconcile and verify deterministically.

## 1. The Core Problem

Cartridge's MVP (`CRT-001`–`CRT-047`) proves the core loop on fixed-size binary structs (e.g., Trainer records in Pokémon Emerald): read via `EntitySchema`, propose a `BytePatch`, approve in the UI, commit an append-only revision, and verify in `libmgba`.

Creating *new* game content breaks four assumptions of fixed-size binary editing:

| Limitation | Why fixed-size binary editing hits a wall | What solves it |
|---|---|---|
| **Variable-length growth** | Adding an NPC to a map or lengthening dialogue overflows the original ROM table. | Fail-closed **free-space allocator + pointer repointing** (binary) or **source file edits** (decomp). |
| **Event & cutscene logic** | Raw hex script opcodes are brittle and game-specific for both humans and agents. | Game-agnostic **Script IR (`ScriptProgram`)** + adapter verb registry (`script_verbs`). |
| **Visual assets** | Agents think in PNGs and palettes, not 4bpp tiled BGR555 + LZ77 streams. | Generic **Asset Pipeline (`AssetSpec`)** with deterministic quantization, tiling, and fit diagnostics. |
| **Multi-entity creation** | "Add a rival NPC" touches a sprite, a palette, an event script, a trainer, and a map object list at once. | Declarative **`authoring_reconcile` bundles** with logical refs (`$ref`), atomic staging, and structured remediation diagnostics. |
| **Custom engine mechanics** | New battle systems, custom UI, or brand-new GBA games require C/Rust compilation, not binary patching. | Optional **Source-Backed Workspaces (`SourceWorkspaceAdapter`)** over existing decomp/homebrew trees (`ADR-0011`). |

## 2. Architecture: Two Backends, One Agnostic Surface

Both **Binary ROM Mode** (zero-toolchain `.gba` drop-in) and **Source Workspace Mode** (optional `pokeemerald` / `pokeemerald-expansion` / `pokefirered` / clean-room GBA checkouts) sit behind the same `src-tauri/src/sdk/` contracts. The React UI, `CommandRegistry`, MCP server, approval bar, checkpoints, and `libmgba` emulator never branch on game title or backend storage type.

```mermaid
flowchart TD
    Agent["Agent (In-App Chat / MCP)"] --> Reconcile["authoring_reconcile (Declarative Bundle)"]
    UI["WebView UI (SchemaInspector + MapCanvas)"] --> Reconcile
    Reconcile --> Runtime["Runtime Mutation Authority (src-tauri/src/runtime/)"]
    Runtime --> SDK["Pure SDK Contracts (src-tauri/src/sdk/): EntitySchema CRUD, ScriptIr, AssetSpec, Diagnostics"]

    SDK --> Track1["Track 1: BinaryRomAdapter (Zero-Sidecar .gba)"]
    Track1 --> Alloc["Free-Space Allocator + Safe Repointing"]
    Track1 --> Bytecode["Declarative Opcode Table (ScriptIr <-> XSE)"]
    Track1 --> GbaAsset["GBA 4bpp / BGR555 / LZ77 Codec"]
    Track1 --> Profiles["Declarative TOML Profiles (Emerald, FireRed, Expanded Bases)"]

    SDK --> Track2["Track 2: SourceWorkspaceAdapter (Optional ADR-0011)"]
    Track2 --> Decomp["DecompGen3Adapter (pokeemerald / expansion / pokefirered)"]
    Track2 --> Homebrew["Future Clean-Room Adapter (butano / agb)"]
    Track2 --> Build["Sandboxed Build Runner -> Verified .gba Artifact"]

    Track1 --> Emu["In-Process libmgba + Deterministic Scenario Runner"]
    Build --> Emu
```

## 3. Staying Game-Agnostic Past Pokémon Emerald

Every authoring primitive lives in `src-tauri/src/sdk/` (zero external crate dependencies, zero game constants) or `src-tauri/src/adapters/gba_platform.rs` (hardware-level GBA formats):

1. **Schema-advertised CRUD & References (`CRT-049`):**
   - `EntitySchema` declares `operations: Vec<SchemaOperation>` (`Read`, `Update`, `Create`, `Delete`) and optional `creation_template` defaults.
   - `FieldType::EntityRef { target_schema: String }` replaces raw numeric IDs or pointers in UI/MCP payloads so relationships (NPC → Sprite, NPC → Script, Script → Trainer, Warp → Map) are typed, searchable, and validated before staging.
   - `CapabilityKind` adds `EntityCreate`, `EntityDelete`, `ScriptEdit`, `AssetImport`, `MapAuthor`, and `SourceBuild` — all fail-closed by default when a profile or workspace cannot safely prove invariants.
2. **GBA Hardware Codecs in Layer 1 (`CRT-050`):**
   - 4bpp/8bpp tile packing, 15-bit BGR555 palette conversion, deterministic median-cut quantization, and BIOS LZ77 (`0x10`) compression/decompression are **GBA hardware formats**, not Pokémon formats. They belong in `gba_platform.rs` so any GBA game adapter reuses them.
3. **Declarative Profiles Beyond Emerald (`CRT-055`):**
   - Gen 3 tables, free-space pools (`[free_space]`), script opcode maps, and graphics tables live in `profiles/*.toml`. Adding FireRed, Ruby, Sapphire, or a verified `pokeemerald-expansion` binary base requires a new `.toml` profile and fixtures — zero changes to runtime, UI, or MCP.
4. **Source-Backed Adapters (`CRT-057`, `CRT-058`):**
   - `SourceWorkspaceAdapter` abstracts any source tree that compiles to a `.gba` artifact. `DecompGen3Adapter` is the first implementation (`pokeemerald` / `pokeemerald-expansion` / `pokefirered`), and the same trait supports clean-room GBA engines (`butano` C++ / `agb` Rust) later without changing Cartridge's runtime.

## 4. Designing for Easy Agent Reconciliation & Adaptation

Agents struggle when a tool forces them to orchestrate 8 fragile imperative calls (allocate bytes → write palette → write tiles → register sprite → compile script → update NPC list → fix pointer → hope nothing collided). Cartridge eliminates that friction with **five reconciliation patterns**:

### 4.1 Declarative Authoring Bundles (`authoring_reconcile`, `CRT-051`)
An agent submits one JSON bundle describing the **desired entities, scripts, and assets** with symbolic local references (`$ref`):

```json
{
  "expected_revision": 4,
  "mode": "dry_run",
  "resources": [
    {
      "ref": "sprite.rival",
      "kind": "asset",
      "schema_id": "overworld_sprites",
      "spec": { "format": "png_base64", "width": 16, "height": 32, "quantize": true, "data": "..." }
    },
    {
      "ref": "script.rival_intro",
      "kind": "script",
      "schema_id": "map_scripts",
      "program": {
        "entry": "main",
        "ops": [
          { "op": "lock_player" },
          { "op": "face_player" },
          { "op": "message", "text": "Ready for a rematch?" },
          { "op": "start_trainer_battle", "trainer_ref": "trainers:0x042" },
          { "op": "release_player" },
          { "op": "end" }
        ]
      }
    },
    {
      "ref": "npc.route101_rival",
      "kind": "entity",
      "op": "upsert",
      "schema_id": "map_npcs",
      "match_key": { "map_id": "0:16", "local_id": 9 },
      "fields": {
        "x": 12,
        "y": 8,
        "sprite": { "$ref": "sprite.rival" },
        "script": { "$ref": "script.rival_intro" }
      }
    }
  ]
}
```

- **Names:** On Gen 3, `map_npcs` is another name for `map_events`, the id people are saved under. Values are shortened here; send each as `entity_get` returns it.
- **Topological resolution:** Runtime sorts `$ref` edges (`sprite` & `script` before `npc`), detects cycles, and rejects dangling refs before touching bytes or files.
- **Idempotent `upsert`:** Re-running a refined bundle updates the same logical entity (`match_key`) instead of duplicating NPCs or leaking ROM space. A key is looked up in the game as it was before the bundle. One that fits only what the bundle itself adds or changes is refused; use `$ref` there.
- **Dry-run first (`mode: "dry_run"`):** Returns exact planned allocations/file diffs, capability checks, and diagnostics with zero side effects. Switching to `mode: "propose"` stages one atomic `ProposalDraft` for human approval (`CRT-011`).

### 4.2 Structured Remediation Diagnostics (`CRT-049`, `CRT-051`)
Every validation or codec failure returns a machine-actionable `AuthoringDiagnostic`:
- `code` (e.g. `PALETTE_COLOR_LIMIT_EXCEEDED`, `FREE_SPACE_EXHAUSTED`, `UNKNOWN_SCRIPT_VERB`, `ENTITY_REF_MISSING`, `UNSUPPORTED_CAPABILITY`)
- `resource_ref` + `field_path` (exact JSON pointer)
- `message` (plain English)
- `constraints` (actual vs allowed bounds)
- `suggested_fix` (concrete parameter change or fallback, e.g. `"Set quantize: true to reduce 21 colors to 15 + transparent"` or `"Switch to SourceWorkspace mode for custom C mechanics"`)

This lets an agent self-correct in 1 turn instead of blind trial-and-error.

### 4.3 Typed Script IR + Verb Discovery (`CRT-050`, `CRT-053`)
Instead of memorizing game-specific bytecode hex, agents call `script_verbs(project_id)` to discover every verb supported by the active adapter (parameters, types, constraints, and whether it maps to Gen 3 XSE or Poryscript). An explicit `RawOp { opcode, args }` escape hatch preserves round-trip fidelity for rare or unrecognized commands without crashing or dropping bytes.

### 4.4 Hardware-Aware Asset Import (`CRT-050`, `CRT-055`)
Agents pass standard PNGs + intent (`slot_kind`, `quantize`, `transparent_index`). Cartridge handles GBA 4bpp 8×8 tile slicing, BGR555 palette packing, and LZ77 compression deterministically — and previews the decoded RGBA result in the approval bar before commit.

### 4.5 Closed-Loop Verification (`CRT-014`, `CRT-043`, `CRT-057`)
After approval commits a revision (or compiles a decomp build), the agent runs `emu_run_script` (`CRT-043`) in `libmgba` to walk the player to `(12, 8)`, press A, assert the dialogue/WRAM flag/battle state, and confirm zero hangs — closing the create → reconcile → approve → playtest loop end to end.

## 5. Decomposition & Ticket Map (`horizon: later`)

All 22 tickets are scoped under ~340 non-test lines (single-lane, atomic PRs), grouped into **Shared SDK**, **Track 1 (Binary Authoring)**, **Track 2 (Source/Decomp Workspaces)**, and **Track 3 (Next-Gen GBA Studio & Limit-Pushing)**:

| ID | Track | Lane | Scope | Depends On |
|---|---|---|---|---|
| **CRT-049** | Shared | Runtime | `sdk/` entity CRUD, `EntityRef`, authoring capabilities, and structured `AuthoringDiagnostic` | `CRT-004`, `CRT-018` |
| **CRT-050** | Shared | Runtime | Pure-SDK `ScriptIr` AST, label validator, and adapter verb registry (`sdk/script.rs`) | `CRT-049` |
| **CRT-066** | Shared | Adapters | Pure-SDK `AssetSpec` & Layer 1 GBA 4bpp/BGR555/quantizer/LZ77 hardware codecs | `CRT-006`, `CRT-049` |
| **CRT-051** | Shared | MCP | Declarative `authoring_reconcile` bundle engine (`$ref` resolution, dry-run, atomic staging, diagnostics) | `CRT-042`, `CRT-049`, `CRT-050`, `CRT-066` |
| **CRT-052** | Track 1 | Adapters | Fail-closed GBA ROM free-space allocator, region ledger, and safe pointer repointing | `CRT-018`, `CRT-049` |
| **CRT-053** | Track 1 | Adapters | Gen 3 event-script bytecode disassembler & `ScriptIr` → XSE compiler via declarative opcode tables | `CRT-022`, `CRT-050`, `CRT-052` |
| **CRT-054** | Track 1 | Adapters | Gen 3 map NPC, warp, and trigger create/update/delete mutations with automatic repointing | `CRT-022`, `CRT-051`, `CRT-052`, `CRT-053` |
| **CRT-069** | Track 1 | Adapters | Map layout metatile & collision grid authoring mutations (in-place & repointed resize) | `CRT-022`, `CRT-052` |
| **CRT-055** | Track 1 | Adapters | Gen 3 4bpp overworld/trainer sprite & palette import with repointing and RGBA preview | `CRT-052`, `CRT-066` |
| **CRT-068** | Track 1 | Adapters | Non-Emerald FireRed & expanded-base Gen 3 TOML profiles (`extends` inheritance + multi-profile tests) | `CRT-018`, `CRT-052` |
| **CRT-056** | Track 1 | UI | `SchemaInspector` Entity Create/Delete actions, `EntityRef` searchable picker, and inline diagnostics | `CRT-009`, `CRT-011`, `CRT-051` |
| **CRT-067** | Track 1 | UI | `MapCanvas` interactive event placement + Sprite quantized preview & `ScriptIr` block drawers | `CRT-010`, `CRT-054`, `CRT-056` |
| **CRT-057** | Track 2 | Runtime | `SourceWorkspaceAdapter` trait, sandboxed external build runner, and `.gba` hot-reload into `EmulatorService` | `CRT-012`, `CRT-041`, `CRT-049` |
| **CRT-058** | Track 2 | Adapters | `DecompGen3Adapter` (`pokeemerald` / `pokeemerald-expansion` / `pokefirered` JSON maps, Poryscript, C headers) | `CRT-050`, `CRT-051`, `CRT-057` |
| **CRT-070** | Track 2 | UI | Source Workspace onboarding, Build Profile Approval modal (`ADR-0011`), and compiler diagnostics UI | `CRT-044`, `CRT-057` |
| **CRT-071** | Track 3 | Emulator | Zero-reboot state-preserving ROM hot-reload & live WRAM/VRAM/OAM/Palette snapshot bridge | `CRT-012` |
| **CRT-060** | Track 3 | UI | Live Hardware Inspector Overlay (warps/collision/NPC pointers) & Real-Time GBA Budget HUD (OAM/VRAM/CPU/ROM) | `CRT-025`, `CRT-071` |
| **CRT-061** | Track 3 | Adapters | Safe 32 MiB GBA ROM expansion, automated 8×8 tile deduplication (H/V flip), and BGR555 lighting/palette ramps | `CRT-052`, `CRT-066` |
| **CRT-062** | Track 3 | UI | Visual Scene & Cutscene Director on `MapCanvas` (waypoints, camera, weather, SFX, dialogue → `ScriptIr`) | `CRT-051`, `CRT-071`, `CRT-067` |
| **CRT-063** | Track 3 | Emulator | 100× Headless Playtest QA & Automated Softlock, Warp, Dialogue-Overflow, and Battle-Balance Sweep Runner | `CRT-014`, `CRT-043`, `CRT-071` |
| **CRT-064** | Track 3 | Adapters | GBA Audio & Soundbank (`m4a`/`mp2k`) inspector, MIDI/WAV importer with CPU voice-budget checks, and scene music binding | `CRT-052`, `CRT-066` |
| **CRT-065** | Track 3 | Adapters | Generic `ManifestWorkspaceAdapter` (`cartridge.workspace.toml`) for any clean-room or custom GBA repo | `CRT-051`, `CRT-057` |

See [GBA Landscape & Limit-Pushing Research](gba-landscape-and-limit-pushing-research.md) for the ecosystem benchmark (HexManiacAdvance, Porymap, Poryscript, `pokeemerald-expansion`) and GBA hardware-limit analysis behind Track 3.

## 6. Recommended Execution Order
1. **Finish current MVP wave first** (`CRT-022`, `CRT-014`/`CRT-043`, `CRT-039`, `CRT-046` → `CRT-026`). Note: `CRT-071` (zero-reboot hot-reload + live memory bridge) is already unblocked by `CRT-012` and can start anytime.
2. **Shared SDK fan-out:** Complete `CRT-049`, then run **`CRT-050` + `CRT-066` + `CRT-052`** in parallel, followed by `CRT-051` (`authoring_reconcile`).
3. **Track 1 (Binary Authoring) + Track 3 Hardware:** Run **`CRT-053` + `CRT-055` + `CRT-068` + `CRT-069` + `CRT-061` + `CRT-064`** in parallel across disjoint adapter modules, then `CRT-054`, `CRT-056` → `CRT-067` → `CRT-062`.
4. **Track 2 (Decomp / Source Workspaces):** Approve `ADR-0011`, then `CRT-057` → **`CRT-058` + `CRT-065` + `CRT-070`** in parallel.
5. **Live HUD & Automated QA:** `CRT-060` (after `CRT-025` + `CRT-071`) and `CRT-063` (after `CRT-014` + `CRT-043` + `CRT-071`).
