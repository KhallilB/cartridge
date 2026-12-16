# Cartridge

**Cartridge** is a local-first, AI-piloted workbench for retro game ROM modification—packaged as a single **Tauri v2 + Rust** desktop app with an embedded **mGBA** emulator.

You import a ROM you are authorized to use, inspect and edit it in a clean visual workspace, let an AI agent (`agy`, `Claude Code`, or `Codex CLI`) propose changes over MCP while you watch, reload the updated ROM in-memory in milliseconds, and export verified `.bps` patches.

> **Legal & asset policy:** Cartridge does not bundle or distribute proprietary ROMs, BIOS images, or copyrighted game assets. All repository tests use original clean-room homebrew fixtures.

## How it works

1. **Single-binary, zero-sidecar desktop:** Everything runs in-process inside Tauri/Rust (`libmgba` FFI, `rusqlite` WAL, pure-Rust BPS patcher, and binary adapters)—no `.NET`, Node.js, or external emulator windows to install.
2. **Three-layer game-agnostic design:**
   - **Layer 1 (`PlatformAdapter`):** Any `.gba` ROM opens immediately with header/SHA-256 identity, embedded playback, hex/diff views, and `.bps` patching.
   - **Layer 2 (`Gen3Adapter` + `.toml` profiles):** One shared Pokémon Gen 3 binary engine driven by declarative `.toml` profile manifests (starting with English Emerald). Modified/repointed hacks that fail structural signatures fail closed to Layer 1.
   - **Layer 3 (`GameAdapter` + schemas):** The React UI and MCP gateway render forms and validate tools from adapter-emitted schemas, so non-Pokémon GBA games plug in without touching the core shell or database.
3. **Watch the AI drive:** Connect `agy` (Streamable HTTP) or `Claude Code` / `Codex CLI` (`mcp-stdio-shim`) to the running app. Toggle **Follow Agent** to watch it navigate entities, review inline Before/After diffs, watch it playtest in the docked emulator, or press any key to take the controller back immediately.

## Documentation

- [Product Requirements Document](docs/prd.md) — Product thesis, 3-layer compatibility, observable agent UX, and MVP milestones (`M0`–`M3`).
- [Technical Specification](docs/technical-spec.md) — Tauri + Rust architecture, `PlatformAdapter` / `GameAdapter` traits, SQLite schema, `libmgba` zero-JSON media path, and MCP endpoints.
- [Contributing & Waveboard Workflow](docs/contributing.md) — How to pick up tickets, run checks, and work in isolated worktrees.
- [Glossary](docs/glossary.md) — Shared terms across runtime, adapters, and UI.

## Roadmap

Work is tracked locally with **Waveboard** in [`.waveboard/tasks/`](.waveboard/tasks/):
- **M0 (`CRT-1`..`CRT-3`):** `libmgba` Rust FFI spike, pure-Rust BPS round-trip, and first Emerald `.toml` trainer edit + reload.
- **M1 (`CRT-4`..`CRT-7`):** Runtime command registry, 4-table `rusqlite` store, `Gen3Adapter`, and MCP HTTP + `mcp-stdio-shim`.
- **M2 (`CRT-8`..`CRT-11`):** 3-pane React UI, schema inspector, Canvas 2D map viewer, inline approval bar, and `Follow Agent` mode.
- **M3 (`CRT-12`..`CRT-15`):** Embedded emulator controls (`Reload Latest`, save states, human takeover), scenario runner, generic unknown-ROM mode, and macOS/Windows builds.

## Status

Pre-M0 planning and specification. No retail ROMs are committed to this repository.
