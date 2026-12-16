# Cartridge — Technical Specification

**Version:** 0.2 • December 15, 2026  
**Status:** Proposed for M0 spike  
**Companion:** [Product Requirements Document](prd.md)

---

## 1. Architecture and core invariant

### 1.1 Single mutation authority
The Rust runtime inside `src-tauri` is the sole authority on project mutations. The React WebView, MCP clients (`agy`, `Claude Code`, `Codex CLI`), and scenario runner all invoke the same typed command registry; no component mutates a ROM directly. A committed revision always points to an immutable, SHA-256 content-addressed artifact in `blobs/sha256/`.

### 1.2 In-process architecture (zero external sidecars)
```mermaid
flowchart TD
    UI[React + TS WebView] -->|Tauri invoke + binary Response| RT[Rust Studio Runtime]
    AGY[agy CLI / App] -->|Loopback Streamable HTTP /mcp| MCP[Rust MCP Gateway]
    CC[Claude Code / Codex CLI] -->|mcp-stdio-shim| MCP
    MCP --> RT
    RT --> CMD[Command Registry + Policy + Approvals]
    CMD --> DB[(rusqlite WAL + SHA-256 Blobs + Pure-Rust BPS)]
    CMD --> ADAPTER[GameAdapter / Gen3 TOML Engine]
    ADAPTER --> PLAT[PlatformAdapter - GBA]
    CMD --> EMU[EmulatorCore trait -> libmgba FFI]
    EMU -->|Native audio via cpal| AUDIO[OS Audio]
    EMU -->|Raw 240x160 RGBA| UI
    RT -->|Ordered StudioEvent stream| UI
```

- **Zero sidecar runtimes:** No `.NET` (`HexManiac.Core`), no Node.js runtime, no external `Flips` binary, and no separate emulator process.
- **External MCP access:** `agy` connects directly to the loopback Streamable HTTP `/mcp` endpoint (bearer-token authenticated). `Claude Code` and `Codex CLI` launch the tiny `mcp-stdio-shim` Rust binary, which proxies stdio JSON-RPC to the running Tauri app.

### 1.3 Technology stack

| Component | Choice | Rationale |
| --- | --- | --- |
| **Desktop shell** | Tauri v2 + React, TypeScript, Vite | Single ~15 MB native binary; Rust backend owns runtime, DB, ROM parsing, and `libmgba` FFI. |
| **UI layout & canvas** | Fixed 3-pane React layout + Canvas 2D | Avoids `Dockview` and `PixiJS` complexity until pane/layer count justifies them. |
| **State** | Runtime `StudioEvent` store + optimistic local state | 0 ms UI responsiveness on edits; ROM materialization happens only on commit/stage. |
| **Persistence** | `rusqlite` (WAL) + `blobs/sha256/` | 4 core tables for MVP (`projects`, `revisions`, `proposals`, `events`). |
| **Binary patching** | Pure-Rust BPS (~150 lines) | Zero external `Flips` binary or license risk; verified against `Flips` SHA-256 test vectors. |
| **Gen 3 ROM engine** | Pure-Rust `Gen3Adapter` + `.toml` profiles | Replaces `HexManiac.Core` (`.NET`), eliminating macOS WPF/GDI+ coupling. |
| **Emulator** | `libmgba` (MPL-2.0) via Rust FFI (`bindgen`) | Wrapped behind `EmulatorCore` trait; native audio via `cpal`; raw binary RGBA frame response to WebView. |
| **MCP** | Rust Streamable HTTP (`/mcp`) + `mcp-stdio-shim` | One endpoint serves `agy`, `Claude Code`, and `Codex CLI` simultaneously. |

---

## 2. Repository layout

```text
cartridge/
  src/                           # React + TypeScript WebView (UI only)
  src-tauri/
    src/
      main.rs                    # Tauri entry, custom frame protocol, lifecycle
      runtime/                   # Single-writer command registry, approvals, StudioEvent bus
      persistence/               # rusqlite WAL (4 tables), SHA-256 blob store, pure-Rust BPS
      sdk/                       # PlatformAdapter, GameAdapter, CapabilityDescriptor, EntitySchema
      adapters/
        gba_platform.rs          # 100% agnostic GBA header probe, hex, diff
        gen3_engine.rs           # Shared Gen 3 engine (LZ77, text, pointers) driven by profiles
      emulator/
        core.rs                  # EmulatorCore trait (swappable if out-of-process ever needed)
        mgba_ffi.rs              # libmgba CMake + bindgen wrapper + cpal audio
      mcp/
        http_server.rs           # Loopback Streamable HTTP (/mcp) + bearer auth
        tools.rs                 # Generated from CommandRegistry
    profiles/
      pokemon-emerald-en-1.0.toml
  crates/
    mcp-stdio-shim/              # Tiny Rust binary for stdio-only MCP clients
  fixtures/                      # Original homebrew GBA test ROMs (no retail binaries)
  docs/                          # PRD, Tech Spec, area/vertical docs, glossary
```

---

## 3. Three-layer game-agnostic interfaces

### 3.1 Layer 1 — `PlatformAdapter` (any GBA ROM)
```rust
pub trait PlatformAdapter: Send + Sync {
    fn id(&self) -> &'static str; // "gba"
    fn probe(&self, rom: &[u8]) -> Result<PlatformProbe, PlatformError>;
    fn capabilities(&self) -> Vec<CapabilityDescriptor>;
    fn inspect_container(&self, rom: &[u8]) -> Result<ContainerView, PlatformError>;
    fn validate_artifact(&self, rom: &[u8]) -> Result<Vec<Diagnostic>, PlatformError>;
}
```

### 3.2 Layer 2 — Data-driven Gen 3 `.toml` profiles
`Gen3Adapter` loads declarative `.toml` manifests instead of hardcoding game offsets in Rust:
```toml
id = "pokemon-emerald-en-1.0"
game_code = "BPEE"
base_sha256 = "<verified-emerald-sha256>"

[signatures]
trainer_table_ptr_offset = 0x000000
expected_rom_size = 16777216

[tables.trainers]
offset = 0x310030
count = 855
stride = 40
fields = [
  { name = "name", type = "gen3_text", offset = 4, max_len = 12 },
  { name = "party_size", type = "u8", offset = 32, min = 1, max = 6 },
  { name = "party_ptr", type = "gba_ptr", offset = 36 }
]
```

### 3.3 Layer 3 — `GameAdapter` & schema-driven UI/MCP
```rust
pub trait GameAdapter: Send + Sync {
    fn id(&self) -> &str;
    fn identify(&self, rom: &[u8]) -> ProfileMatch; // ExactVerified | SuspectFailClosed
    fn capabilities(&self) -> Vec<CapabilityDescriptor>;
    fn schemas(&self) -> Vec<EntitySchema>;
    fn query_entities(&self, rom: &[u8], query: EntityQuery) -> Result<Vec<Entity>, AdapterError>;
    fn apply_stage(&self, rom: &mut Vec<u8>, ops: &[ChangeOp]) -> Result<StageDiff, AdapterError>;
    fn validate(&self, rom: &[u8]) -> Vec<Diagnostic>;
}
```
React and MCP render inspectors and validate tool calls purely from `EntitySchema` and `CapabilityDescriptor`.

---

## 4. Persistence, transactions, and BPS patching

### 4.1 Minimal SQLite WAL schema (MVP: 4 tables)
- `projects(id, name, platform, base_sha256, profile_id, head_rev, created_at)`
- `revisions(rev, project_id, parent_rev, artifact_sha256, actor, reason, created_at)`
- `proposals(id, project_id, base_rev, ops_json, candidate_sha256, status, request_id, expires_at)`
- `events(seq, project_id, event_type, actor, revision, payload_json, created_at)`

### 4.2 Transaction lifecycle
1. **Propose:** Verify `expected_revision == head_rev` and schema bounds. Copy committed blob in memory, apply `ops`, run `validate()`, compute `candidate_sha256`, store proposal (`status = 'pending'`), emit `proposal.created`.
2. **Approve & Commit:** User clicks **Approve** in trusted UI. Single SQLite transaction checks `head_rev` CAS, writes `blobs/sha256/<hash>` atomically (`write tmp -> fsync -> rename`), inserts `revisions` row, marks proposal `committed`, emits `revision.committed`.
3. **Undo:** Copies bytes from `target_rev`'s immutable blob as a **new forward revision** (`rev + 1`).

### 4.3 Pure-Rust BPS
Implement CRC32 + variable-length integer encoding + `SourceRead` / `TargetRead` / `SourceCopy` / `TargetCopy` in `persistence/bps.rs`. Verify byte-for-byte parity against `Flips` test vectors in `cargo test`.

---

## 5. Embedded `libmgba` & observable "Agent Driving" UX

### 5.1 Zero-JSON media path
- **Trait boundary:** `EmulatorCore` wraps `libmgba` C-ABI calls (`load_rom`, `step_frame`, `set_keys`, `read_frame_rgba`, `save_state`, `load_state`).
- **Video:** Worker writes 240×160 RGBA frames into a double-buffered `Arc<Mutex<[u8; 240*160*4]>>`. The React `<canvas>` reads frames at 60 Hz via Tauri's binary `tauri::ipc::Response` (or custom `cartridge://frame` URI), avoiding JSON serialization overhead.
- **Audio:** `libmgba` samples feed a lock-free ring buffer consumed directly by `cpal` on the Rust audio thread.
- **Hot reload (`Cmd+R`):** `emu_reload_latest` swaps the ROM buffer in `libmgba` and optionally loads a revision-matching save state; mismatched save states are rejected.

### 5.2 Observable `StudioEvent` stream
```typescript
type StudioEvent =
  | { seq: number; type: "agent.focus"; actor: string; entityRef: string }
  | { seq: number; type: "proposal.created"; proposalId: string; diff: FieldDiff[] }
  | { seq: number; type: "revision.committed"; revision: number; artifactSha256: string }
  | { seq: number; type: "emu.input"; actor: string; buttons: string[] }
  | { seq: number; type: "emu.takeover"; reason: "human_input" };
```
- **Follow Agent:** Pans the map/inspector to the entity the agent is touching.
- **Human takeover:** Any click or keydown on the emulator canvas revokes the agent's input lease and emits `emu.takeover`.

---

## 6. MCP interface (`agy`, `Claude Code`, `Codex CLI`)

- **Loopback Streamable HTTP:** `http://127.0.0.1:<port>/mcp` with per-session bearer token (never bound to `0.0.0.0`). Works natively with `agy` (`~/.gemini/config/mcp_config.json`).
- **Stdio shim (`mcp-stdio-shim`):** Tiny Rust binary reading `stdin`/`stdout` JSON-RPC and forwarding to the local authenticated endpoint for `Claude Code` and `Codex CLI`.
- **Workspace skill:** `.agents/skills/cartridge-mcp/SKILL.md` guides agents through the `inspect → propose → wait for approval → reload mGBA → observe` loop.
