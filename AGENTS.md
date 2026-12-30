# Cartridge — Agent & Contributor Guide

Cartridge is a single-binary Tauri v2 + pure-Rust desktop workbench with a React/TypeScript WebView. Read `docs/adrs/README.md`, `docs/contributing.md`, and (for UI work) `docs/design-language.md` before making structural or visual changes.

## Engineering Boundaries

- **Runtime is the sole mutation authority:** Only `src-tauri/src/runtime/` commits revisions or mutates project state. The React WebView and MCP clients never write ROM bytes directly.
- **3-layer agnosticism:**
  - `src-tauri/src/adapters/gba_platform.rs` handles generic GBA operations (`PlatformAdapter`).
  - `src-tauri/src/adapters/gen3_engine.rs` handles Pokémon Gen 3 via declarative `.toml` profiles (`profiles/*.toml`), never hardcoded title checks in core runtime or UI.
  - `src/` (React UI) and `src-tauri/src/mcp/` render and validate purely from `EntitySchema` and `CapabilityDescriptor`.
- **Fail closed:** Never guess binary offsets on unverified or repointed ROMs; downgrade to Layer 1 generic mode.
- **Zero sidecars:** Keep `libmgba` (behind `EmulatorCore`), `rusqlite`, BPS patching, and ROM adapters in-process in Rust. Binary ROM mode stays 100% zero-sidecar. The two explicit ADR-approved exceptions are `src-tauri/src/agent/cli/` (starting the user's own agent programs, ADR-0022) and `src-tauri/src/runtime/source_workspace.rs` (running locally approved workspace build profiles in opt-in Source Workspace mode, ADR-0011).
- **Canonical design language (ADR-0006):** All WebView UI (`src/`) builds on `@kb.ui/*` `0.15` plus Cartridge's cast layer per `docs/design-language.md` ("you can see into it; colour means decided"). Never rebuild standard `kbui` controls or violate the six "Where to hold back" rules.
- **ADR precedence:** Any consequential change to process topology, trust boundaries, SQLite/profile schemas, or major dependencies requires an ADR in `docs/adrs/` following `docs/adrs/README.md` and `docs/adrs/TEMPLATE.md`.
- **No retail ROMs in git:** Never commit `.gba`, `.sav`, `.bps`, or copyrighted game assets. All automated tests use original clean-room homebrew fixtures.
  - A real-game test is allowed only as an opt-in extra: `#[ignore]`d, path from an env var such as `CARTRIDGE_EMERALD_ROM`, never run in CI, with a made-up game covering the same behavior on every build.
  - Never copy values, names, or text from a real game into tests, commit messages, pull requests, or docs.

## Verification

Follow the [setup and review guide](docs/contributing.md) for prerequisites, shared CPU limits and review scope.

```bash
# Rust backend (in fresh worktrees, init third_party/mgba first)
git submodule update --init --recursive
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# WebView frontend
npm run typecheck
npm run lint
npm test

# Desktop app (package.json has `dev` only, not `tauri:dev`)
cargo tauri dev

# Waveboard graph health
waveboard task check --all --allow-blocked-drafts
```

## Commits & Workflow

- Use **Conventional Commits** (`feat(scope): ...`, `fix(scope): ...`, `docs(scope): ...`) with **SSH-signed commits** (`git commit -S`). Never add AI attribution trailers.
- Track tasks in `.waveboard/tasks/` via `waveboard task pickup` / `waveboard task ac` in `.claude/worktrees/`. Check ownership before pickup and review against the actual parent for stacked PRs.
- Keep PRs small, single-owner, and linked via `Closes: CRT-<id>` in `.github/PULL_REQUEST_TEMPLATE.md`.

## Code Review Rules

Follow the full research-backed standard in `docs/review-guidelines.md` plus directory-scoped rules in `src-tauri/AGENTS.md` and `src/AGENTS.md`. Do not repeat checks already enforced by `rustfmt`, `clippy`, `biome`, or `tsc`.

- **Single mutation authority (P0):**
  - **Flag:** Any code outside `src-tauri/src/runtime/` that writes ROM bytes, mutates project state, or commits revisions (including Tauri commands, MCP handlers, adapters, or WebView code).
  - **Safe path:** Route all state mutations through typed requests into `src-tauri/src/runtime/`.
- **3-layer agnosticism & pure SDK (P1):**
  - **Flag:** Hardcoded game titles, ROM offsets, or Gen 3 assumptions in `src-tauri/src/runtime/`, `src-tauri/src/mcp/`, or `src/`; or imports of `tauri`, `rusqlite`, `libmgba`, `cpal`, or adapters inside `src-tauri/src/sdk/`.
  - **Safe path:** Keep `sdk/` dependency-free; express Gen 3 layouts in `profiles/*.toml` and drive UI/MCP purely from `EntitySchema` and `CapabilityDescriptor`.
- **Fail-closed parsing (P0/P1):**
  - **Flag:** Guessing binary offsets, silent clamping, or continuing in Layer 2 mode when a ROM header, fingerprint, pointer table, or TOML profile check fails; or passing raw unvalidated offsets/JSON deep into domain logic.
  - **Safe path:** Parse and validate at the boundary into typed domain structs, and downgrade cleanly to Layer 1 generic mode on any verification mismatch.
- **Zero sidecars & ADR gate (P0):**
  - **Flag:** Spawning external processes/sidecars outside `src-tauri/src/agent/cli/` (ADR-0022) or `src-tauri/src/runtime/source_workspace.rs` (ADR-0011, locally approved build profiles only), changing process topology, trust boundaries, SQLite/profile schemas, or adding major dependencies without a corresponding ADR in `docs/adrs/`.
  - **Safe path:** Keep emulation, patching, and storage in-process in Rust; record structural changes in a new or superseding ADR first.
- **Clean-room assets & tests (P0/P1):**
  - **Flag:** Any `.gba`, `.sav`, `.bps`, or copyrighted game asset in the diff, or behavior changes/bug fixes without tests.
  - **Safe path:** Test against clean-room fixtures in `fixtures/` with targeted unit/integration tests that prove the behavior.
