# Backend Code Review Rules (`src-tauri/`)

These rules extend the root `AGENTS.md` and `docs/review-guidelines.md` for all Rust, FFI, audio, SQLite, and Tauri backend changes.

## Code Review Rules

- **No panics on untrusted or runtime input (P1):**
  - **Flag:** `.unwrap()`, `.expect()`, or direct slice indexing (`buf[i]`) in non-test code operating on ROM bytes, files, SQLite rows, TOML profiles, IPC payloads, or MCP requests.
  - **Safe path:** Use `.get(...)`, checked arithmetic (`checked_add`/`checked_sub`), and return typed `Result<T, DomainError>`.
- **`unsafe` & `libmgba` FFI soundness (P0):**
  - **Flag:** Any `unsafe` block/function without a `// SAFETY:` comment stating invariants, any Rust panic that can unwind across `extern "C"`, raw C pointers without RAII `Drop` ownership, or changes that remove the silent `mLogger` before `mCoreCreate` or break the persistent `OnceLock` `cpal` thread.
  - **Safe path:** Encapsulate `unsafe` in minimal RAII wrappers with explicit `// SAFETY:` proofs and `catch_unwind`/abort guards at C callback boundaries.
- **Wait-free real-time audio (P1):**
  - **Flag:** Locks (`Mutex`/`RwLock`), heap allocations (`Vec`, `String`, `Box`), logging, or I/O inside the `cpal` audio callback.
  - **Safe path:** Transfer samples exclusively via the lock-free `rtrb` SPSC ring buffer.
- **SQLite WAL & atomic blobs (P0/P1):**
  - **Flag:** String-interpolated SQL values, missing `PRAGMA foreign_keys = ON` / WAL / `busy_timeout` on new connections, multi-statement writes outside a transaction, storing multi-MB ROMs inline in SQLite rows, or non-atomic in-place blob overwrites.
  - **Safe path:** Use parameterized queries, explicit transactions, and content-addressed SHA-256 blobs written via temp-file + sync + atomic rename.
- **Determinism & allocation discipline (P1):**
  - **Flag:** `HashMap`/`HashSet` iteration feeding serialized wire output, patch generation, or hashes; cloning full 16–32 MB ROM buffers on read paths; or quadratic slice rebuilding in loops.
  - **Safe path:** Use `BTreeMap`/`BTreeSet` for deterministic outputs and borrow `&[u8]` / `Cow<'_, [u8]>` with pre-allocated capacities.
- **Zero-JSON binary IPC (P1):**
  - **Flag:** Serializing emulator frames, audio buffers, or raw ROM chunks as JSON arrays or base64 strings across Tauri IPC.
  - **Safe path:** Stream binary media over binary Tauri channels/protocols.
- **Runtime-owned commits, clocks & event ordering (P1):**
  - **Flag:** Accepting raw ROM bytes, `now`, or `expires_at` timestamps over JSON IPC/MCP, allowing `CallerKind::McpAgent` to invoke `RiskLevel::CommitMutation` commands without local UI approval, omitting `#[serde(deny_unknown_fields)]` on command params, or allocating event sequences with `AtomicU64` outside the lock that sends to the broadcast channel.
  - **Safe path:** Stage typed `sdk::BytePatch`es, enforce `LocalApprovalRequired` in `CommandRegistry::dispatch`, derive proposal expiry and commit timestamps from `ProjectWriter`'s injected `Clock`, publish mutation events inside `ProjectWriter` right after commit (before replying), serialize event sequence + `tx.send` under one `Mutex`, and prove ordering with multi-thread tests.
