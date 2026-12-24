# Cartridge Engineering & Code Review Guidelines

This document defines the architectural, Rust, FFI, persistence, and frontend review standards enforced on every Cartridge pull request (both human reviews and automated Codex reviews).

Do not use code reviews to repeat what CI already checks (`cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `tsc --noEmit`, `biome check`). Focus on invariants, boundaries, failure modes, soundness, and performance.

## Severity Rubric

| Level | Meaning | Merge action |
| --- | --- | --- |
| **P0** | Security/trust boundary breach, `unsafe` UB, data loss/corruption, retail ROM leak, or violation of an accepted ADR without a superseding ADR | **Block merge** |
| **P1** | Correctness bug, fail-open binary parsing, boundary leakage across layers, audio/UI thread blocking, or avoidable O(N^2)/multi-MB copy regression | **Block merge** |
| **P2** | API ergonomics, weak typing (`String`/primitive obsession), missing edge-case test, or maintainability drag | **Fix or track before merge** |
| **P3** | Minor clarity improvement or optional simplification | **Non-blocking** |

---

## 1. Architecture & Separation of Concerns

**Foundations:**
- David L. Parnas (1972), *"On the Criteria To Be Used in Decomposing Systems into Modules"*, Communications of the ACM 15(12):1053–1058 — decompose modules around design decisions likely to change (emulator backend, game format, storage engine), not execution steps.
- Alistair Cockburn (2005), *Hexagonal Architecture (Ports & Adapters)* — keep domain contracts (`src-tauri/src/sdk/`) independent of frameworks, I/O, and concrete adapters.
- Cartridge ADRs: [ADR-0001](adrs/ADR-0001-tauri-pure-rust-in-process.md), [ADR-0002](adrs/ADR-0002-single-mutation-authority-and-sqlite-blobs.md), [ADR-0003](adrs/ADR-0003-three-layer-game-agnostic-adapters.md), [ADR-0004](adrs/ADR-0004-in-process-libmgba-zero-json-media.md), [ADR-0005](adrs/ADR-0005-external-mcp-clients-over-embedded-llm.md), [ADR-0006](adrs/ADR-0006-kbui-and-cartridge-cast-layer.md).

**Review checks:**
- **Single mutation authority (P0):** Only `src-tauri/src/runtime/` may commit revisions, mutate project state, or write ROM/blob files. Reject any direct mutation from Tauri commands, MCP handlers, adapters, or the WebView.
- **Pure SDK contracts (P1):** `src-tauri/src/sdk/` must never depend on `tauri`, `rusqlite`, `libmgba`, `cpal`, or game-specific adapters. Adapters depend inward on `sdk/`, never sideways on each other.
- **3-layer agnosticism (P1):** Never hardcode game titles, ROM offsets, or Gen 3 assumptions in `runtime/`, `mcp/`, or `src/`. Layer 1 (`gba_platform.rs`) handles generic GBA; Layer 2 (`gen3_engine.rs`) reads declarative `profiles/*.toml`; Layer 3 (`src/`, `mcp/`) consumes `EntitySchema` and `CapabilityDescriptor`.
- **Zero sidecars (P0):** Reject spawning external binaries, Python/Node helpers, or network services for emulation, patching, or storage unless a superseding ADR approves it.
- **ADR gate (P0):** Changes to process topology, trust boundaries, SQLite/profile schemas, or major dependencies require a new or superseding ADR in `docs/adrs/`.

---

## 2. Trust Boundaries & Fail-Closed Design

**Foundations:**
- Jerome H. Saltzer & Michael D. Schroeder (1975), *"The Protection of Information in Computer Systems"*, Proceedings of the IEEE 63(9):1278–1308 — Fail-Safe Defaults, Least Privilege, and Complete Mediation.
- Alexis King (2019), *"Parse, Don't Validate"* (https://lexi-lambda.github.io/blog/2019/11/05/parse-dont-validate/) — convert untrusted bytes and strings into validated domain types once at the boundary so invalid states are unrepresentable downstream.

**Review checks:**
- **Fail closed on unknown/repointed ROMs (P0):** If a ROM fingerprint, header, pointer table, or TOML profile check fails, downgrade cleanly to Layer 1 generic mode. Never guess offsets, clamp silently, or write partial edits. For committed descendants, verify structural pointers, layout flags, and in-place slot bounds against the immutable rev-0 `BaseProvenance` blob (in-bounds pointers alone do not prove layout integrity), gate `stage_edit` on full ROM provenance before emitting `BytePatch`es, and reject staged edits that overlap immutable `[signatures]`.
- **Parse at the boundary (P1):** Validate ROM offsets, bounds, BPS varints/CRCs, TOML profiles, IPC payloads, and MCP tool inputs into typed domain structs before passing them deeper. Use `#[serde(deny_unknown_fields)]` on external command params so unexpected fields fail closed, and reject functions that accept raw `usize`/`u32` offsets or untyped `serde_json::Value` inside core domain logic.
- **Runtime-derived commits, never caller ROM blobs (P1):** External commands (`changes_commit`) pass typed IDs (`project_id`, `proposal_id`) and staged `sdk::BytePatch` intents, never raw ROM bytes over JSON. Materialize patches against the verified head blob inside the single-writer runtime so callers cannot overwrite the head with unrelated bytes or send multi-MB JSON arrays.
- **Runtime-owned clocks (P1):** Never accept `now` or expiry timestamps from IPC or MCP callers. Keep time inside the runtime (`ProjectWriter` with an injected `Clock` for deterministic tests) so callers cannot bypass `PROPOSAL_EXPIRED` or forge revision timestamps.
- **MCP mediation (P0):** External MCP clients may inspect and propose typed edits, never bypass user approval or write raw ROM bytes directly. Keep MCP bindings localhost-only.
- **No retail ROMs or copyrighted assets (P0):** Reject `.gba`, `.sav`, `.bps`, or extracted game assets in git. Tests use clean-room fixtures in `fixtures/`; see `AGENTS.md` for opt-in real-game tests.

---

## 3. Rust Best Practices (`src-tauri/`, `crates/`)

**Foundations:**
- *Rust API Guidelines* (https://rust-lang.github.io/api-guidelines/) — type safety, predictability, flexibility, and future-proofing.
- *The Rust Performance Book* (https://nnethercote.github.io/perf-book/) — allocation discipline, borrowing, and data-oriented layout.

**Review checks:**
- **No panics on untrusted or runtime input (P1):** Reject unchecked slice indexing (`rom[offset]`) or unchecked arithmetic in non-test code where input comes from ROMs, files, SQLite, IPC, or MCP (non-test `.unwrap()`/`.expect()` is already denied by Clippy in CI). Use `.get(...)`, `checked_add`/`checked_sub`, and typed `Result<T, DomainError>`.
- **Typed domain errors (P2):** Return structured error enums with actionable context rather than `Result<_, String>` or opaque `Box<dyn Error>` across module boundaries.
- **Make invalid states unrepresentable (P1/P2):** Prefer newtypes (`RomOffset`, `BlobHash`, `RevisionId`) and enums over boolean flags or stringly-typed discriminators.
- **Deterministic serialization & hash outputs (P1):** Keep wire JSON/TOML serialization, patch generation, and SHA-256 hashing deterministic (`HashMap`/`HashSet` are already disallowed in CI via `clippy.toml`; still review custom ordering and parallel aggregation).
- **Serialize sequence allocation & mutation publication with delivery (P1):** Never increment an `AtomicU64` sequence and call `broadcast::Sender::send` outside the same critical section; preemption between the two delivers events out of order (`2, 1`). Guard sequence allocation and non-blocking enqueue under one `Mutex` (`EventBus`), and publish SQLite mutation events inside the single-writer actor right after commit and before replying to callers so concurrent mutations never publish out of commit order.
- **Allocation & copy discipline on binary buffers (P1):** ROM buffers are 16–32 MB. Borrow slices (`&[u8]`) or `Cow<'_, [u8]>` instead of cloning full ROMs per read; pre-allocate `Vec::with_capacity` when output size is known; avoid quadratic slice rebuilding inside loops. For JSON read/diff commands, enforce hard hunk and byte ceilings *while streaming* (O(1) memory for omitted hunks, never materializing a full 32 MB diff before truncating), and split oversized runs into bounded fragments so pagination cursors (`start_offset` / `next_offset`) always make forward progress.
- **Narrow visibility & pragmatic naming (P2):** Default to private or `pub(crate)`. Keep trait surfaces minimal and object-safe when dynamic dispatch (`Box<dyn EmulatorCore>`) is required, and prefer short, direct domain names (`Clock`, `apply_patches`, `BusState`) over abstract boilerplate.

---

## 4. `unsafe`, C FFI (`libmgba`), & Real-Time Audio

**Foundations:**
- *The Rustonomicon* (https://doc.rust-lang.org/nomicon/) — aliasing, lifetimes, drop order, and FFI unwinding rules.
- Ross Bencina (2011), *"Real-time audio programming 101: time waits for nothing"* (http://www.rossbencina.com/code/real-time-audio-programming-101-time-waits-for-nothing) — zero blocking, zero heap allocation, and zero locks on audio callbacks.

**Review checks:**
- **Mandatory `// SAFETY:` comments (P0):** Every `unsafe` block and `unsafe fn` must document the exact preconditions that make it sound and why the caller/context upholds them. Reject undocumented `unsafe`.
- **No panics across `extern "C"` (P0):** Never allow a Rust panic to unwind across an FFI boundary (UB). Catch panics (`std::panic::catch_unwind`) or abort in C callbacks.
- **RAII ownership & pointer lifetimes (P0):** Wrap raw C handles (`mCore`, `VFile`, buffers) in owning Rust structs with `Drop` so cleanup runs on every error path. Never return borrowed slices pointing into freed or mutable C buffers.
- **Preserve cross-platform FFI invariants (P0):** Keep the silent `mLogger` installed before `mCoreCreate` (Windows MSVC static builds strip `.CRT$XCU`) and keep `cpal` on its single persistent `OnceLock` owner thread (Windows WASAPI COM apartment lifetime).
- **Wait-free audio callback (P1):** The `cpal` audio callback must only read from the lock-free `rtrb` SPSC ring buffer. Reject `Mutex`/`RwLock`, `Vec` allocation, logging, or filesystem/IPC calls on the audio thread.

---

## 5. Persistence, SQLite WAL & Binary Integrity

**Foundations:**
- SQLite Write-Ahead Logging & Atomic Commit (https://www.sqlite.org/wal.html, https://www.sqlite.org/atomiccommit.html).
- Content-Addressed Storage (SHA-256 immutable blobs + atomic temp-file rename).

**Review checks:**
- **Connection pragmas, transactions & append-only migrations (P1):** Every SQLite connection must enable `PRAGMA foreign_keys = ON`, `PRAGMA journal_mode = WAL`, and a non-zero `busy_timeout`, and run multi-statement mutations inside an explicit transaction. Keep `src-tauri/src/persistence/migrations/*.sql` strictly append-only (never edit or reorder shipped migrations, omit `BEGIN`/`COMMIT` and `PRAGMA user_version` in SQL files, and keep `schema::migrations().validate()` in unit tests per ADR-0002).
- **Parameterized SQL only (P0):** Reject string-formatted SQL values (`format!("... {val} ...")`). Always bind parameters.
- **Atomic blob writes (P0):** Write immutable SHA-256 blobs to a temp file in the same directory, flush/sync, then atomically rename into place. Never overwrite an existing blob in place or store multi-MB ROMs inline in SQLite rows.
- **Strict binary checksums (P1):** Verify CRC32/SHA-256 on BPS patch application and blob reads; fail closed on mismatch.

---

## 6. Tauri v2 & React 19 / TypeScript WebView (`src/`)

**Foundations:**
- Tauri v2 Security & IPC Architecture (https://v2.tauri.app/security/) — least-privilege capabilities, typed commands, binary IPC.
- React Documentation, *"You Might Not Need an Effect"* (https://react.dev/learn/you-might-not-need-an-effect) — derive state during render, keep effects for external synchronization only.

**Review checks:**
- **Zero-JSON media transport (P1):** Never serialize emulator video frames, audio buffers, or raw ROM chunks as JSON arrays or base64 strings over Tauri IPC. Use binary channels/protocols.
- **Least-privilege Tauri capabilities (P0):** Keep WebView capabilities minimal. Never grant broad filesystem, shell, or arbitrary command execution to the WebView.
- **Design language & `@kb.ui/*` 0.15 discipline (P1/P2):** Enforce [docs/design-language.md](design-language.md) and [ADR-0006](adrs/ADR-0006-kbui-and-cartridge-cast-layer.md). Reject hand-rolled replacements for `kbui` controls, clear glass used outside agent suggestions, tinted stone, missing flat WebGL fallbacks, or external shader/spring dependencies.
- **Schema-driven UI (P1):** Components render and validate from `EntitySchema` and `CapabilityDescriptor`. Reject hardcoded Pokémon/Gen 3 entity names, field layouts, or ROM offsets in `src/`.
- **State modeling & effects (P2):** Model async/editor states with discriminated unions rather than bags of booleans (`isLoading`, `isError`, `hasData`). Derive values during render instead of syncing state in `useEffect`, and never pass fresh inline `[]`/`{}` fallbacks into effect dependency arrays (use module-level stable empty constants to avoid idle render loops).
- **Event stream & desktop lifecycle safety (P1):** Refresh project state on contiguous state-changing events (`revision.committed`, `proposal.created`, `proposal.rejected`, `project.opened`) as well as `seq` gaps, trigger a coalesced snapshot refresh once async Tauri `listen()` registration resolves so commits during startup are never missed, guard `finally` cleanup against obsolete connection epochs, preserve `streamError` until reconnection actually re-attaches the listener, and keep desktop Tauri launches in an explicit `idle` state rather than requesting preview-only fixture IDs.
- **Modal keyboard containment (P2):** Every modal `<dialog>` must trap `Tab`/`Shift+Tab` within its focusable controls, restore prior focus on close, and scroll arrow-navigated items into view (`scrollIntoView({ block: "nearest" })`).
- **Rendering performance (P2):** Keep high-frequency emulator/hex-view surfaces decoupled from React tree re-renders (use canvas/refs/virtualized rows, not per-byte React nodes).
- **Strict TypeScript at IPC boundaries (P2):** Reject unsafe `as` casts at IPC boundaries and unvalidated external payloads (`any` and non-test non-null assertions are already enforced by Biome/TypeScript in CI).

---

## 7. Testing & Change Discipline

- **Behavior proof (P1):** Every behavior change or bug fix must include a focused test that fails without the fix and passes with it. Prove concurrency invariants (ordered event buses, single-writer CAS races) with multi-threaded concurrent tests (`#[tokio::test(flavor = "multi_thread")]`), not only sequential calls.
- **Keep CI fast (P2):** Do not widen `ci-cross-platform.yml` triggers unnecessarily; keep pure-Rust SDK/domain code decoupled from `src-tauri/src/emulator/**` so routine PRs stay on Ubuntu CI.
- **Small, single-owner PRs (P2):** Keep changes scoped to one ticket/seam (`waveboard.json`) and under ~400 production lines where practical.
