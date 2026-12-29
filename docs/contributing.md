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

- **Never commit retail ROMs, saves, or patches.** `.gitignore` blocks `*.gba`, `*.sav`, and `*.bps`. All automated tests use original clean-room homebrew fixtures in `fixtures/`; see `AGENTS.md` for opt-in real-game tests.
- **Respect seams in `waveboard.json`:** Do not run two parallel branches that edit the same seam (`command-registry`, `sqlite-schema`, or `web-shell`).
- **Keep PRs small:** Target under 400 production lines per PR and fill out `.github/PULL_REQUEST_TEMPLATE.md` with `Closes: CRT-<id>`. When merging a stacked PR with `gh pr merge --delete-branch`, retarget the child PR's base to `main` first so GitHub does not auto-close it.
- **Sync `@kb.ui/*` `0.15` prereleases:** Run `npm run kbui:sync` followed by `npm run typecheck && npm run lint && npm test && npm run build` whenever `kbui` publishes a new `0.15.0-next.N`.
- **Run local review before pushing:** Before opening a PR, run a local review pass (`review-loop-local review-only` against `origin/main..HEAD`) checking your diff against `docs/review-guidelines.md` and the touched directory's `AGENTS.md` (`src-tauri/AGENTS.md` or `src/AGENTS.md`). Focus on adversarial inputs (untrusted IPC/MCP fields, caller trust boundaries, clocks), worst-case 32 MiB streaming memory and pagination progress on read/diff endpoints, concurrency ordering, frontend async/effect/modal-focus edge cases, and fail-closed paths so issues are caught locally instead of across remote review rounds. For frontend probes inside ephemeral `review-loop` worktrees that lack `node_modules`, symlink the active worktree's `node_modules` into a temp dir so the ephemeral worktree stays clean.
- **Rust version:** `rust-toolchain.toml` pins one release for your machine and CI. To move up, change its `channel`, run fmt, Clippy and `cargo test --workspace`, and fix new lints in the same PR.
- **Close landed tickets on protected `main`:** When `main` branch protection blocks direct closeout pushes (`GH013`), mark already-merged tickets `Done` via `waveboard task edit <ID> --status Done` inside your active PR branch (or a small chore PR) rather than pushing directly to `main`.
- **Recheck after merging `main`:** Run `cargo fmt --all -- --check`, Clippy and the affected tests again even when Git reports no conflicts; a clean merge can still leave code that fails CI.
- **Sign commits:** Use `git commit -S` with SSH signing enabled and no AI attribution trailers.

### Adding a game
See [Adding a game](adding-a-game.md) for what an adapter gives, what each part shows, and the smallest working example.

### Evolving guardrails & documentation
Keep our rules sharp as Cartridge grows by pushing every review lesson as far left as possible:
1. **Automate first:** When a bug or review finding is mechanical (panics, disallowed types, schema/approval contracts), enforce it in types, Clippy rules (`src-tauri/src/lib.rs`, `clippy.toml`), or behavioral contract tests (`src-tauri/tests/runtime_contracts.rs`) rather than prose alone.
2. **Promote, then prune `AGENTS.md`:** Add new judgment rules and caveats to the touched directory's `AGENTS.md` (`src-tauri/AGENTS.md` or `src/AGENTS.md`), and trim bullets once Clippy or a fitness test enforces them so each file stays short and high-signal.
3. **Record the "why" durably:** Put cross-layer patterns and rationale in `docs/review-guidelines.md`, structural boundary changes in `docs/adrs/`, and recurring workflow friction in Waveboard `log_retro` at wave closeout.

### Skill & agent orchestration by lane
Pair each lane with its focused standards before writing code:
- **Every behavior change:** `domain-driven-tdd` (Red -> minimal Green -> Refactor).
- **Backend (`src-tauri/`):** `src-tauri/AGENTS.md` + `docs/review-guidelines.md` (`sqlite-skill` / `schema-evolution` for persistence changes).
- **WebView (`src/`):** `docs/design-language.md` (ADR-0006) + `src/AGENTS.md` + `staff-engineer-frontend` (`kbui-contributing` when coordinating `@kb.ui/*` `0.15` changes).
- **Structural or schema changes:** `architecture-decision-gate` -> `adr-writer` before editing code.
- **Pre-PR & review rounds:** `review-loop-local review-only` before opening a PR; `receiving-code-review` + `gh-address-comments` when addressing Codex findings.

## 4. CI & release policy

PR CI stays fast by running Ubuntu-only checks by default. Windows also runs on PRs with native FFI changes, and the full macOS/Windows matrix runs on `main`:

| Workflow | Runners | Runs on PR when… | Runs on `main` |
| --- | --- | --- | --- |
| `ci-ios.yml` | `macos-latest` | `ios/**`, `third_party/**`, `fixtures/{shared,homebrew,play_test}/**`, `src-tauri/src/emulator/**`, the moment probe, and what builds the emulator | Same paths |
| `ci-frontend.yml` | `ubuntu-latest` | `src/**`, `fixtures/shared/**`, `scripts/**`, `index.html`, `package*.json`, `tsconfig.json`, `vite.config.ts`, `biome.json` | Yes (+ `npm run build`) |
| `ci-rust.yml` | `ubuntu-latest` | `Cargo.*`, `rust-toolchain.toml`, `src-tauri/**`, `crates/**`, `profiles/**`, `fixtures/**`, `third_party/**` | Yes |
| `ci-cross-platform.yml` | `windows-latest` before merging; `macos-latest`, `windows-latest` on `main` | Native/FFI paths only: `third_party/**`, `rust-toolchain.toml`, `src-tauri/build.rs`, `src-tauri/wrapper.h`, `src-tauri/src/emulator/**`, the workflow itself. Start it by hand (`workflow_dispatch`) for other PRs that need Windows | Always |

- **Keep PRs lightweight:** Never widen `ci-cross-platform.yml` to run on all PRs; macOS runners queue frequently and Windows MSVC builds take ~3–5 minutes.
- **Check macOS after merging:** GitHub's macOS runners are sometimes never given out, so this workflow doesn't use them before a merge. Run the macOS checks locally first, then check the `main` run. If its macOS job was cancelled with no steps, GitHub had no runner: rerun it, because nothing was tested.
- **Cancel stale PR runs:** All workflows set `cancel-in-progress: ${{ github.ref != 'refs/heads/main' }}` so new pushes cancel superseded PR runs without cancelling `main`.
- **Releases & bundling:** Full desktop bundles (macOS arm64 `.dmg` and Windows x64 installer, including `THIRD_PARTY_LICENSES.md` and `third_party/mgba/LICENSE`) run on `main` / release tags rather than PRs (tracked in `CRT-015`).

## 5. Cross-platform FFI & CI notes

- **Initialize submodules in new worktrees:** `third_party/mgba` is a pinned git submodule; run `git submodule update --init --recursive` after cutting a worktree if `third_party/mgba/CMakeLists.txt` is missing.
- **Keep `bindgen >= 0.72`:** `bindgen 0.71` emits opaque bindings for self-referential C structs (`mCore`, `VFile`) under Ubuntu's Clang 18+.
- **Keep LF line endings via `.gitattributes`:** Windows runners default to `core.autocrlf=true`, which fails Biome unless `.gitattributes` enforces `eol=lf`.
- **Preserve Windows static-lib & WASAPI invariants:** Keep the silent `mLogger` installed before `mCoreCreate` (static MSVC strips `.CRT$XCU` log-category constructors, leaving `mLogCategoryName(0) == NULL`) and keep `cpal` on its single persistent `OnceLock` owner thread so Windows WASAPI COM stays alive across stream lifecycles.
