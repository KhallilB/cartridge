# Cartridge — Product Requirements Document

**Version:** 0.2 • December 15, 2026  
**Status:** Proposed for M0 feasibility spike  
**Companion:** [Technical Specification](technical-spec.md)

---

## 1. What Cartridge is

**Cartridge** is a local-first, AI-piloted workbench for retro game ROM modification packaged as a **single-binary desktop app (Tauri v2 + pure-Rust backend)**. You import a ROM you are authorized to use, inspect and edit it in a clean visual workspace, let an external AI agent (`agy`, `Claude Code`, or `Codex CLI`) propose changes over MCP while you watch, reload the updated ROM in-memory inside the embedded emulator, and export verified `.bps` patches.

The app is the workbench. The AI agent is a user of that workbench—not a replacement for it. Both you and the agent act through the same Rust command API. You can watch the agent work in **Follow Agent** mode, approve or reject inline Before/After diffs, and press any key in the emulator to take control back immediately.

### Core loop
1. Open a `.gba` ROM or existing Cartridge project.
2. Inspect an entity in the schema-driven editor (0 ms optimistic UI preview).
3. Edit manually or ask `agy`, `Claude Code`, or `Codex CLI` to propose a change.
4. Review the inline Before/After diff and click **Approve**.
5. Cartridge validates the change against the profile rules and atomically writes a new immutable revision.
6. Click **Reload Latest** (`Cmd+R`) to hot-swap the ROM in-memory in the embedded `libmgba` pane.
7. Playtest, step frames, or run a reproducible scenario.
8. Undo (as a new forward revision) or export a verified `.bps` patch.

---

## 2. Goals and non-goals

| Goal | Outcome |
| --- | --- |
| **Single-binary, zero-sidecar desktop** | Everything runs in-process inside Tauri/Rust (`libmgba`, `rusqlite`, BPS, ROM adapters)—no `.NET`, Node.js, or external emulator windows to install. |
| **External MCP agents first** | `agy`, `Claude Code`, and `Codex CLI` connect over MCP to inspect entities, propose diffs, and run emulator tests on the live workspace. |
| **Human in control** | Every mutation has attribution, inline Before/After preview, local approval, instant controller takeover, and forward-only undo. |
| **Immediate playtesting** | Validated revisions reload in-memory in the docked emulator with revision-pinned save states and stale-revision indicators. |
| **Incremental compatibility** | Any GBA ROM gets generic play, hex, diff, and BPS patching; semantic editors activate only for verified profile/signature matches. |
| **Offline & local-first** | Editing, patching, validation, and playtesting work with zero network access or AI account. |

**Non-goals for MVP:**
- Embedded in-app LLM chat / BYO-key provider host (external MCP clients are the MVP agent surface).
- Reusing `HexManiac.Core` (`.NET`) or spawning Node/external emulator child processes.
- Custom `Dockview` layout engine or `PixiJS` renderer (fixed 3-pane React layout + Canvas 2D in MVP).
- Universal decompilation, AI-generated full games/assets, Nintendo DS support, arbitrary binary code injection, or distributing proprietary ROMs/BIOS.

---

## 3. Three-layer game-agnostic compatibility

### Layer 1 — Game-agnostic GBA platform (any `.gba` ROM)
Every valid `.gba` ROM opens in generic mode out of the box:
- 192-byte cartridge header inspection (`title`, `game_code`, `maker_code`, `rom_version`, checksum) + full SHA-256 identity.
- Embedded `libmgba` playback, pause/step, controller input, screenshots, save states, and bounded WRAM/ROM reads.
- Read-only hex inspection, binary diff, and pure-Rust `.bps` patch import/export.

### Layer 2 — Data-driven Pokémon Gen 3 profiles
One shared `Gen3Adapter` in Rust reads declarative `.toml` profile manifests (`base_sha256`, `game_code`, structural `[signatures]`, table offsets/strides, and field schemas).
- **MVP target:** One verified clean English Emerald profile (`pokemon-emerald-en-1.0.toml`).
- **Fail-closed safety:** Both SHA-256 (or Cartridge-descendant provenance) and structural `[signatures]` must pass. Repointed or modified hacks that fail signature checks automatically downgrade to Layer 1 generic mode—no guessed offsets.
- **Expansion:** FireRed, Ruby, and Sapphire are added by writing new `.toml` profiles against the shared `Gen3Adapter`.

### Layer 3 — Schema-driven UI and MCP (`GameAdapter`)
The Rust runtime, SQLite store, MCP gateway, and React UI never hardcode Pokémon concepts. Adapters emit `CapabilityDescriptor`s and `EntitySchema`s; React renders forms and tables from schemas, and MCP advertises only supported tools. Non-Pokémon GBA games plug into the same shell via a new Rust `GameAdapter`.

### Source projects (post-MVP)
Later milestones add authorized decomp/homebrew source projects (`pokeemerald-expansion` + `devkitARM` + ELF symbols). Cartridge never promises automatic binary-to-source conversion.

---

## 4. User interface & observable "Agent Driving" UX

### Fixed 3-pane workspace (MVP)
1. **Left — Explorer:** Searchable entity list (`Cmd+K`), active profile/capabilities, and revision timeline.
2. **Center — Schema Inspector & Canvas 2D Map:** 0 ms optimistic local edits, NPC → Trainer → Script cross-links, and inline Before/After diff cards (`Approve` / `Reject`) directly on affected fields.
3. **Right — Docked Emulator (`libmgba`) & Activity Strip:** Always-visible 240×160 crisp nearest-neighbor GBA viewport, `Reload Latest` (`Cmd+R`), revision badge (`Running rev #7` vs `rev #8 ready`), 2x/4x fast-forward, frame-step, and revision-pinned save states.

### Watching the AI drive
- **Follow Agent toggle (no fake mouse cursors):** Streams `StudioEvent`s (`agent.focus`, `proposal.created`, `revision.committed`, `emu.input`) so the UI pans to and pulses the active entity/field as the agent works.
- **Live emulator playtesting + instant takeover:** When the agent steps frames or injects inputs, you watch the docked emulator with a live button overlay. Clicking the emulator or pressing a key immediately revokes the agent's input lease (`Human took control`).
- **Stop / Revert anytime:** `Stop Agent` (`Esc`) halts pending tool calls; committed revisions remain cleanly revertible.

---

## 5. Functional requirements (MVP P0)

| ID | Requirement | Acceptance criterion | Phase |
| --- | --- | --- | --- |
| **FR-01** | Read-only base import | Input ROM SHA-256 identical before/after import, edits, and export | M0–1 |
| **FR-02** | Profile & signature gate | Verified Emerald `.toml` enables edits; unknown/repointed ROMs fail closed to Layer 1 | M1 |
| **FR-03** | Durable project state | Restart restores base reference, profile lock, revision journal, and latest artifact | M1 |
| **FR-04** | Shared UI + MCP command path | UI and MCP mutate through the same Rust command registry and validator | M1 |
| **FR-05** | Schema-driven inspector | Read/edit supported trainer/entity fields with optimistic preview and bounds checks | M2 |
| **FR-06** | Map reader & cross-links | Canvas 2D renders decoded map; clicking event highlights linked trainer; agent edits appear live | M2 |
| **FR-07** | Inline preview & approval | Proposals show Before/After values, affected entities, and require local approval | M2 |
| **FR-08** | Atomic transactions & recovery | Failed/stale writes leave committed head intact; kill/reopen recovers cleanly | M1 |
| **FR-09** | Forward-only history | Every commit records actor, request, revision, and revert-as-new-revision | M1 |
| **FR-10** | Embedded `libmgba` playback | In-process emulator runs in-window with `cpal` audio, raw RGBA frames, and `Reload Latest` | M0/M3 |
| **FR-11** | Runtime controls & save states | Pause, frame-step, input, screenshot, and artifact-bound save/load work; mismatched states blocked | M3 |
| **FR-12** | Pure-Rust BPS round-trip | Exported `.bps` applied to exact base reproduces target SHA-256; wrong base rejected | M0/M3 |
| **FR-13** | External MCP (`agy`, Claude, Codex) | Streamable HTTP (`/mcp`) and `mcp-stdio-shim` connect all three clients to the live runtime | M1–2 |
| **FR-14** | Stale conflict & takeover | Human edit between propose/commit returns `REVISION_CONFLICT`; keypress revokes agent input lease | M2–3 |
| **FR-15** | Deterministic scenario runner | Clean-room homebrew scenario runs with input/frame budget and pass/fail evidence | M3 |
| **FR-16** | Cross-platform offline build | Installable macOS arm64 and Windows x64 Tauri builds work completely offline | M3 |

---

## 6. MVP roadmap

| Milestone | Target effort | Exit gate |
| --- | --- | --- |
| **M0 — Feasibility spike** | 3–4 days | `libmgba` FFI boots homebrew `.gba` inside Tauri WebView; pure-Rust BPS matches `Flips` SHA-256; `emerald-en` `.toml` edits one trainer in staged copy and reloads in `libmgba`. |
| **M1 — Rust runtime & MCP** | 2–3 weeks | `rusqlite` 4-table store, SHA-256 blob store, command registry, `Gen3Adapter` + `.toml` loader, loopback Streamable HTTP MCP + `mcp-stdio-shim`. |
| **M2 — Studio UI & Agent UX** | 2–3 weeks | Fixed 3-pane React shell, schema inspector, Canvas 2D map viewer, inline Before/After approval bar, `Follow Agent` mode, undo/compare. |
| **M3 — Embedded playtest & alpha** | 2–3 weeks | Docked `libmgba` controls (`Reload Latest`, save states, human takeover), scenario runner, generic unknown-ROM mode, macOS arm64 + Windows x64 offline builds. |
| **M4+ — Post-MVP** | Iterative | More Gen 3 `.toml` profiles (FireRed/Ruby/Sapphire), deeper map/script/asset editors, non-Pokémon GBA adapter, `pokeemerald` source mode, DS exploration. |
