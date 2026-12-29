# Cartridge

**Cartridge** is a local-first, AI-piloted workbench for retro game ROM modification—packaged as a single **Tauri v2 + Rust** desktop app with an embedded **mGBA** emulator.

You open a ROM you are authorized to use, ask the built-in agent for a change, check its suggestion as a before and after, and approve it. Then load the new version into the game beside the chat, and export your work as a verified `.bps` patch.

> **Legal & asset policy:** Cartridge does not bundle or distribute proprietary ROMs, BIOS images, or copyrighted game assets. All repository tests use original clean-room homebrew fixtures.

## Product direction

**The conversation is the workspace.** You ask, decide and go back in one place, and everything else supports that.

- **Agent chat in the centre.** Suggestions, approvals and saved versions appear in the conversation.
- **One side panel for tools.** Records, map, bytes, changes and checkpoints open when you need them.
- **The game beside it.** The emulator stays docked, so each approved change can be played straight away.
- **You decide.** The agent suggests; nothing changes the game until you approve it. Every version can be restored.
- **It works without an agent.** Browsing, editing, playing and exporting need no account or key.

New screens should fit this shape before adding another pane or window. The reasons are in [ADR-0007](docs/adrs/ADR-0007-in-app-agent-chat-and-onboarding.md), and the look and wording are in the [design language](docs/design-language.md).

## How it works

1. **Single-binary, zero-sidecar desktop:** Everything runs in-process inside Tauri/Rust (`libmgba` FFI, `rusqlite` WAL, pure-Rust BPS patcher, and binary adapters)—no `.NET`, Node.js, or external emulator windows to install.
2. **Three-layer game-agnostic design:**
   - **Layer 1 (`PlatformAdapter`):** Any `.gba` ROM opens immediately with header/SHA-256 identity, embedded playback, hex/diff views, and `.bps` patching.
   - **Layer 2 (`Gen3Adapter` + `.toml` profiles):** One shared Pokémon Gen 3 binary engine driven by declarative `.toml` profile manifests (starting with English Emerald). Modified/repointed hacks that fail structural signatures fail closed to Layer 1.
   - **Layer 3 (`GameAdapter` + schemas):** The React UI and MCP gateway render forms and validate tools from adapter-emitted schemas, so non-Pokémon GBA games plug in without touching the core shell or database.
3. **Bring your own agent:** Add an Anthropic, OpenAI or Gemini key, or use a local OpenAI-compatible server. Keys stay in the OS keychain. You can also connect an agent you already run (`Claude Code`, `Codex CLI` and `agy` all connect through `mcp-stdio-shim`). Turn on **Follow agent** to see what it opens, watch it play in the emulator, or press any game key to take the controls back.

## Documentation

- [Architecture Decision Records](docs/adrs/README.md) — Core architectural choices (Tauri + Rust, 3-layer adapters, embedded `libmgba`, MCP).
- [Contributing & Waveboard Workflow](docs/contributing.md) — How to pick up tickets, run checks, and work in isolated worktrees.
- [Third-Party Licenses](THIRD_PARTY_LICENSES.md) — MPL-2.0 notice for embedded `libmgba` (`third_party/mgba`).

## Roadmap

Work is tracked with **Waveboard** in [`.waveboard/tasks/`](.waveboard/tasks/).

- **Done:** the emulator, patching, storage and Pokémon Gen 3 editing; the agent connection for outside tools; the built-in agent, project library, checkpoints and controller setup.
- **Next, finish the first release:** the unknown-game path from start to finish (`CRT-015`), macOS and Windows builds (`CRT-026`), motion and frame-rate checks (`CRT-031`), the version stack (`CRT-037`), the input icon (`CRT-046`) and an end-to-end walkthrough (`CRT-032`).
- **Later, author more than values:** scripts, maps, sprites, music and source-code projects (`CRT-050` to `CRT-058` and `CRT-060` to `CRT-071`).

## Status

In development, with no release yet. No retail ROMs are committed to this repository.
