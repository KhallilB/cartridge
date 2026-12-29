# Contributing to Cartridge

## Run the desktop app

Use Git, Node 22 with npm and Rust via rustup. Run these commands from the checkout root. For iPhone development, see the [iOS guide](../ios/README.md).

For native builds install CMake, a C/C++ compiler and libclang. If bindgen can't find libclang, set `LIBCLANG_PATH` to the directory containing the library.

- On macOS install Xcode Command Line Tools and run `brew install cmake llvm`. Set `export LIBCLANG_PATH="$(brew --prefix llvm)/lib"`.
- On Windows install the MSVC desktop C++ tools, WebView2, CMake and LLVM. The [Windows job](../.github/workflows/ci-cross-platform.yml) shows the library path.
- On Ubuntu install the WebKitGTK, GTK, ALSA and other development packages listed in the [Linux job](../.github/workflows/ci-rust.yml).

```sh
git submodule update --init --recursive
npm ci
rustup toolchain install
cargo install tauri-cli --version "^2" --locked
cargo tauri dev
```

Rustup reads [the pinned toolchain](../rust-toolchain.toml). Install the Tauri CLI once. Repeat the submodule and npm steps in each new worktree. Reinstall after a submodule or lockfile change.

[The desktop configuration](../src-tauri/tauri.conf.json) builds the helper and starts Vite on port 1420. Keep the terminal open for Rust errors and use the WebView inspector for frontend errors. Save a source file to reload. Stop with Ctrl-C and run `cargo tauri dev` again after changing the toolchain or build configuration.

### Preview the WebView

For UI work alone, run `npm ci` in a fresh checkout, then `npm run dev`. Open [a made-up game](http://localhost:1420/?game=harbour) and use browser devtools. This preview uses fake data and can't verify native behavior. Stop it with Ctrl-C before starting the desktop app. If port 1420 is busy, leave the other checkout running and use `npm run dev -- --port 1421` for the preview. Change the browser URL to match. The desktop app still needs port 1420.

## Pick up a ticket

Run `waveboard task list --ready` to find tasks whose dependencies are met. That list can include drafts and work already in progress. Inspect the full padded ID with `waveboard task show CRT-001` as a read-only example. Choose an unclaimed **To Do** ticket, check the owner and seam, and stop if another checkout owns it.

For an independent change, set `ticket` to that ID and `slug` to a short unique branch name. Start in the primary checkout on main.

```sh
git status --short --branch
git fetch origin main &&
  git worktree add --no-track -b "khallil/${slug:?}" ".claude/worktrees/$slug" origin/main &&
  cd ".claude/worktrees/$slug" &&
  waveboard task pickup "${ticket:?}" --worktree "$PWD"
```

Confirm pickup before editing. Record each completed criterion with `waveboard task ac` and its evidence. For a stacked change, use its actual parent branch as the base.

## Check and review your change

Use the [verification commands](../AGENTS.md#verification) for the surfaces you touched. On a shared machine use `light` for a focused test and `heavy` for a full suite or build. Confirm each named target ran. A skipped job or a filter matching zero tests leaves that target unverified. Keep the full suite at the delivery boundary.

Run `review-loop-local review-only` against the latest fetched `origin/main` for an independent PR or the current parent for a stacked PR. Follow [the review rules](review-guidelines.md) and the nearest directory guide. Let the review tool prepare dependencies. Check its hydration log and repair missing dependencies in the source checkout if setup fails.

Before pushing, verify the local gate covers the current base and head. Recheck after either changes. Use SSH signing and verify GitHub marks each pushed commit valid. Before merging, check required CI, outstanding threads and the review result for the latest commit.

## Repository rules

- **Never commit retail ROMs, saves, or patches.** `.gitignore` blocks `*.gba`, `*.sav`, and `*.bps`. All automated tests use original clean-room homebrew fixtures in `fixtures/`; see `AGENTS.md` for opt-in real-game tests.
- **Respect seams in `waveboard.json`:** Do not run two parallel branches that edit the same seam (`command-registry`, `sqlite-schema`, or `web-shell`).
- **Keep PRs small:** Target under 400 production lines per PR and fill out `.github/PULL_REQUEST_TEMPLATE.md` with `Closes: CRT-<id>`. When merging a stacked PR with `gh pr merge --delete-branch`, retarget the child PR's base to `main` first so GitHub does not auto-close it.
- **Sync `@kb.ui/*` `0.15` prereleases:** Run `npm run kbui:sync` followed by `npm run lint && npm test && npm run build` whenever `kbui` publishes a new `0.15.0-next.N`.
- **Rust version:** `rust-toolchain.toml` pins one release for your machine and CI. To move up, change its `channel`, run fmt, Clippy and `cargo test --workspace`, and fix new lints in the same PR.
- **Close landed tickets on protected `main`:** When `main` branch protection blocks direct closeout pushes (`GH013`), mark already-merged tickets `Done` via `waveboard task edit <ID> --status Done` inside your active PR branch (or a small chore PR) rather than pushing directly to `main`.
- **Recheck after merging `main`:** Run `cargo fmt --all -- --check`, Clippy and the affected tests again even when Git reports no conflicts; a clean merge can still leave code that fails CI.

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

## CI and releases

Check the [workflow files](../.github/workflows) for exact path filters. Each workflow also covers changes to its own definition.

| Workflow | Pull request | Push to main |
| --- | --- | --- |
| Frontend | Ubuntu checks WebView changes | Same paths plus a production build |
| Rust | Ubuntu checks the native workspace | Same paths |
| iPhone | macOS checks iOS and shared emulator inputs | Same paths |
| Cross-platform | Windows checks native inputs and platform-specific code | Windows and macOS on every push |

You can dispatch the cross-platform workflow for another branch that needs Windows coverage.

- **Check macOS after merging:** GitHub's macOS runners are sometimes never given out, so this workflow doesn't use them before a merge. Run the macOS checks locally first, then check the `main` run. If its macOS job was cancelled with no steps, GitHub had no runner: rerun it, because nothing was tested.
- **Cancel stale PR runs:** All workflows set `cancel-in-progress: ${{ github.ref != 'refs/heads/main' }}` so new pushes cancel superseded PR runs without cancelling `main`.
- **Installers** — A successful frontend build produces web assets. Desktop bundling is disabled in the [Tauri configuration](../src-tauri/tauri.conf.json). CRT-026 tracks installer builds, license notices and offline checks.

## Cross-platform FFI and CI notes

- **Keep `bindgen >= 0.72`:** `bindgen 0.71` emits opaque bindings for self-referential C structs (`mCore`, `VFile`) under Ubuntu's Clang 18+.
- **Keep LF line endings via `.gitattributes`:** Windows runners default to `core.autocrlf=true`, which fails Biome unless `.gitattributes` enforces `eol=lf`.
- **Preserve Windows static-lib & WASAPI invariants:** Keep the silent `mLogger` installed before `mCoreCreate` (static MSVC strips `.CRT$XCU` log-category constructors, leaving `mLogCategoryName(0) == NULL`) and keep `cpal` on its single persistent `OnceLock` owner thread so Windows WASAPI COM stays alive across stream lifecycles.
