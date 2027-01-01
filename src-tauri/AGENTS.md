# Backend Code Review Rules (`src-tauri/`)

These rules extend the root `AGENTS.md` and `docs/review-guidelines.md` for all Rust, FFI, audio, SQLite, and Tauri backend changes.

**Machine-enforced in CI (do not repeat in prose):** non-test `.unwrap()`/`.expect()` (`lib.rs` Clippy deny), `HashMap`/`HashSet` bans (`clippy.toml` `disallowed-types`), command JSON Schema completeness, unknown-field rejection, and MCP `CommitMutation` blocking (`src-tauri/tests/runtime_contracts.rs`).

## Code Review Rules

- **Checked slicing & arithmetic on untrusted input (P1):**
  - **Flag:** Direct slice indexing (`buf[i]`) or unchecked arithmetic on ROM bytes, files, SQLite rows, TOML profiles, IPC payloads, or MCP requests.
  - **Safe path:** Use `.get(...)`, `checked_add`/`checked_sub`, and typed `Result<T, DomainError>`.
- **Fail-closed adapter provenance & staging (P0/P1):**
  - **Flag:** Accepting descendant ROMs by SHA-256 + in-bounds pointer checks alone (allowing arbitrary in-bounds repointing, pointing at another record's rev-0 table, shared-pointer in-place flag divergence, `size == 0` when `orig.size > 0`, or overlapping repoint spans), emitting `BytePatch`es from `stage_edit` without verifying ROM/base provenance, loading `[[free_space]]` ranges that overlap `[signatures]`, fixed tables, or each other, or allowing edits that modify bytes covered by immutable `[signatures]`.
  - **Safe path:** Verify descendant structural pointers (map event lists included), flags, and slot bounds against the verified rev-0 `BaseProvenance` blob using one shared cross-table free-space span ledger (per ADR-0021: accept only original rev-0 spans with `total_bytes <= orig_total_bytes` and no shared-pointer in-place flag divergence, OR aligned spans wholly inside declared `[[free_space]]`, equal to `fill_byte` in rev-0, and non-overlapping in the shared cross-table ledger), gate `stage_edit` / `stage_edit_with_base` on full provenance verification (`AdapterError::DowngradedToLayer1`), and reject patches overlapping any profile signature before returning them.
- **`unsafe` & `libmgba` FFI soundness (P0):**
  - **Flag:** Any `unsafe` block/function without a `// SAFETY:` comment stating invariants, any Rust panic that can unwind across `extern "C"`, raw C pointers without RAII `Drop` ownership, or changes that remove the silent `mLogger` before `mCoreCreate` or break the persistent `OnceLock` `cpal` thread.
  - **Safe path:** Encapsulate `unsafe` in minimal RAII wrappers with explicit `// SAFETY:` proofs and `catch_unwind`/abort guards at C callback boundaries.
- **Wait-free real-time audio (P1):**
  - **Flag:** Locks (`Mutex`/`RwLock`), heap allocations (`Vec`, `String`, `Box`), logging, or I/O inside the `cpal` audio callback.
  - **Safe path:** Transfer samples exclusively via the lock-free `rtrb` SPSC ring buffer.
- **SQLite WAL, append-only migrations & atomic blobs (P0/P1):**
  - **Flag:** String-interpolated SQL values, missing `PRAGMA foreign_keys = ON` / WAL / `busy_timeout` on new connections, multi-statement writes outside a transaction, editing or reordering already-shipped `migrations/*.sql` files, placing `BEGIN`/`COMMIT` or `PRAGMA user_version` inside migration SQL, omitting `schema::migrations().validate()` tests, storing multi-MB ROMs inline in SQLite rows, or non-atomic in-place blob overwrites.
  - **Safe path:** Use parameterized queries, explicit transactions, append-only numbered migrations validated in unit tests, and content-addressed SHA-256 blobs written via temp-file + sync + atomic rename.
- **Allocation discipline & zero-JSON binary IPC (P1):**
  - **Flag:** Cloning full 16–32 MB ROM buffers on read paths, quadratic slice rebuilding in loops, transporting emulator frames/audio/raw ROM blobs over JSON IPC/MCP, unbounded JSON diff/list responses, materializing full diffs before applying response budgets, or pagination cursors that stall on runs larger than the byte budget.
  - **Safe path:** Borrow `&[u8]` / `Cow<'_, [u8]>`, stream media over binary Tauri channels, materialize staged `sdk::BytePatch`es inside `ProjectWriter`, and stream bounded/paginated diffs in O(1) omitted memory by splitting oversized runs so cursors always advance.
- **Runtime clocks, mutation event ordering & idempotency (P1):**
  - **Flag:** Accepting `now` or `expires_at` from callers, allocating event sequences outside the lock that sends to `broadcast::Sender`, publishing mutation events after leaving the single-writer actor, emitting `proposal.created` on idempotent `request_id` retries, or writing a blob before checking that a caller-supplied id is non-empty and unused.
  - **Safe path:** Derive timestamps/deadlines from `ProjectWriter`'s injected `Clock`, publish mutation events inside `ProjectWriter` only for actual state transitions (before replying), serialize sequence + `tx.send` under one `Mutex`, and prove ordering with multi-thread tests.
- **Tauri exit cleanup & `watch` channel locking (P1/P2):**
  - **Flag:** Relying solely on `Drop` of Tauri managed state to remove session files or stop servers (`Builder::run` exits via `std::process::exit`), or calling `watch_tx.send(watch_tx.borrow()...)` in one expression (self-deadlocks the internal `RwLock`).
  - **Safe path:** Clean up OS resources explicitly on `tauri::RunEvent::Exit` via `Builder::build(...).run(...)`, and mutate watch channels atomically with `watch_tx.send_modify(...)`.
- **Source-workspace build runner & subprocess safety (P0/P1, ADR-0011):**
  - **Flag:** Executing arbitrary shell strings from MCP, skipping canonical workspace path/symlink confinement on `FilePatch`, running concurrent builds against the same canonical workspace, dropping a build future without killing its process group (or spawning a Windows build process without `CREATE_SUSPENDED` + `AssignProcessToJobObject` before resume), or closing stdout/stderr pipes early at the capture limit instead of draining to EOF.
  - **Safe path:** Execute only locally approved `BuildProfile`s from the retained `SourceWorkspaceRegistry`, hold the per-workspace build lock through subprocess execution + artifact SHA-256 verification + revision commit, guard process groups with an RAII `Drop` kill wrapper, and enforce timeout/cancellation through pipe drain.
