# Cartridge — Agent & Contributor Guide

Cartridge is a single-binary Tauri v2 + pure-Rust desktop workbench with a React/TypeScript WebView. Read `docs/adrs/README.md` and `docs/contributing.md` before making structural changes.

## Engineering Boundaries

- **Runtime is the sole mutation authority:** Only `src-tauri/src/runtime/` commits revisions or mutates project state. The React WebView and MCP clients never write ROM bytes directly.
- **3-layer agnosticism:**
  - `src-tauri/src/adapters/gba_platform.rs` handles generic GBA operations (`PlatformAdapter`).
  - `src-tauri/src/adapters/gen3_engine.rs` handles Pokémon Gen 3 via declarative `.toml` profiles (`profiles/*.toml`), never hardcoded title checks in core runtime or UI.
  - `src/` (React UI) and `src-tauri/src/mcp/` render and validate purely from `EntitySchema` and `CapabilityDescriptor`.
- **Fail closed:** Never guess binary offsets on unverified or repointed ROMs; downgrade to Layer 1 generic mode.
- **Zero sidecars:** Keep `libmgba` (behind `EmulatorCore`), `rusqlite`, BPS patching, and ROM adapters in-process in Rust.
- **ADR precedence:** Any consequential change to process topology, trust boundaries, SQLite/profile schemas, or major dependencies requires an ADR in `docs/adrs/` following `docs/adrs/README.md` and `docs/adrs/TEMPLATE.md`.
- **No retail ROMs in git:** Never commit `.gba`, `.sav`, `.bps`, or copyrighted game assets. All automated tests use original clean-room homebrew fixtures.

## Verification

```bash
# Docs & ADR structure
python3 scripts/check-adrs.py docs/adrs/

# Rust backend (once Cargo.toml exists)
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test

# WebView frontend (once package.json exists)
npm run typecheck
npm run lint
npm test

# Waveboard graph health
waveboard task check --all --allow-blocked-drafts
```

## Commits & Workflow

- Use **Conventional Commits** (`feat(scope): ...`, `fix(scope): ...`, `docs(scope): ...`) with **SSH-signed commits** (`git commit -S`). Never add AI attribution trailers.
- Track tasks in `.waveboard/tasks/` via `waveboard task pickup` / `waveboard task ac` and work in isolated worktrees cut from `origin/main`.
- Keep PRs small, single-owner, and linked via `Closes: CRT-<id>` in `.github/PULL_REQUEST_TEMPLATE.md`.
