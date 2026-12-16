# Contributing & Waveboard Workflow

Cartridge uses **Waveboard** for task planning, dependency waves, and seam-safe parallel work.

## 1. Quick start

```bash
# See ready tasks you can start right now
waveboard task list --ready

# Inspect a task's full brief, context, and acceptance criteria
waveboard task show CRT-1

# Check graph health (cycles, readiness)
waveboard task check --all
```

## 2. Picking up a ticket

Always work in a dedicated worktree cut from freshly fetched `origin/main`:

```bash
git fetch origin main
git worktree add --no-track -b feat/CRT-1-libmgba-ffi .claude/worktrees/crt-1-libmgba-ffi origin/main
waveboard task pickup CRT-1 --worktree .claude/worktrees/crt-1-libmgba-ffi
```

## 3. Rules to keep the repo healthy

- **Never commit retail ROMs, saves, or patches.** `.gitignore` blocks `*.gba`, `*.sav`, and `*.bps`. All automated tests use original clean-room homebrew fixtures in `fixtures/`.
- **Respect seams in `waveboard.json`:** Do not run two parallel branches that edit the same seam (`command-registry`, `sqlite-schema`, or `web-shell`).
- **Keep PRs small:** Target under 400 production lines per PR and fill out `.github/PULL_REQUEST_TEMPLATE.md` with `Closes: CRT-<id>`.
- **Sign commits:** Use `git commit -S` with SSH signing enabled and no AI attribution trailers.

## 4. Cross-platform FFI & CI notes

- **Initialize submodules in new worktrees:** `third_party/mgba` is a pinned git submodule; run `git submodule update --init --recursive` after cutting a worktree if `third_party/mgba/CMakeLists.txt` is missing.
- **Keep `bindgen >= 0.72`:** `bindgen 0.71` emits opaque bindings for self-referential C structs (`mCore`, `VFile`) under Ubuntu's Clang 18+.
- **Keep LF line endings via `.gitattributes`:** Windows runners default to `core.autocrlf=true`, which fails Biome unless `.gitattributes` enforces `eol=lf`.
- **Preserve Windows static-lib & WASAPI invariants:** Keep the silent `mLogger` installed before `mCoreCreate` (static MSVC strips `.CRT$XCU` log-category constructors, leaving `mLogCategoryName(0) == NULL`) and keep `cpal` on its single persistent `OnceLock` owner thread so Windows WASAPI COM stays alive across stream lifecycles.
