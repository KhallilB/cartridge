# Architecture Decision Records (ADRs)

Cartridge records consequential architectural decisions in `docs/adrs/`.

## When to write an ADR

Write or supersede an ADR when a change alters:
- **Process topology or runtime ownership** (e.g., in-process vs. sidecar, mutation authority)
- **Trust or security boundaries** (e.g., MCP auth, approval gates, ROM immutability)
- **Data durability or compatibility** (e.g., SQLite schema, blob storage, `.toml` profile format)
- **Major dependencies** (e.g., `libmgba`, Tauri v2, pure-Rust BPS)

Routine bug fixes, local refactors, and new `.toml` game profiles under an existing contract do **not** need a new ADR.

## Rules & precedence

1. **One commitment per ADR:** Keep each decision focused on one independently changeable choice.
2. **Use `TEMPLATE.md`:** Every ADR must include all required sections (`Status`, `Context`, `Decision`, `Options considered`, `Consequences`, `Soundness boundary`, `Threat model`, `Non-goals`, `Revisit if`, `Adoption`, `Validation`, `Links`).
3. **Never rewrite accepted history:** If a premise fails or a choice changes, write a successor ADR and link both directions (`Supersedes` / `Superseded by`).

## Index

| ID | Title | Status |
| --- | --- | --- |
| [ADR-0001](ADR-0001-tauri-pure-rust-in-process.md) | Tauri v2 + pure-Rust in-process backend over Electron + sidecars | Accepted |
| [ADR-0002](ADR-0002-single-mutation-authority-and-sqlite-blobs.md) | Single runtime mutation authority with 4-table SQLite WAL and SHA-256 blobs | Accepted |
| [ADR-0003](ADR-0003-three-layer-game-agnostic-adapters.md) | Three-layer game-agnostic adapters with declarative Gen 3 TOML profiles | Accepted |
| [ADR-0004](ADR-0004-in-process-libmgba-zero-json-media.md) | In-process `libmgba` behind `EmulatorCore` with zero-JSON media | Accepted |
| [ADR-0005](ADR-0005-external-mcp-clients-over-embedded-llm.md) | External MCP clients (`agy`, Claude Code, Codex CLI) over embedded LLM host | Superseded by ADR-0007 |
| [ADR-0006](ADR-0006-kbui-and-cartridge-cast-layer.md) | Adopt `@kb.ui/*` 0.15 with Cartridge cast layer and bundled Recursive | Accepted |
| [ADR-0007](ADR-0007-in-app-agent-chat-and-onboarding.md) | In-app interactive agent chat and provider onboarding | Accepted |
| [ADR-0008](ADR-0008-named-rewindable-checkpoints.md) | Named rewindable checkpoints on append-only revisions | Accepted |
| [ADR-0009](ADR-0009-battery-save-files.md) | One checksummed battery-save file per project | Accepted |
| [ADR-0010](ADR-0010-agnostic-authoring-ir-and-agent-reconciliation.md) | Game-agnostic authoring contracts, Script IR, asset pipeline, and declarative agent reconciliation | Accepted |
| [ADR-0011](ADR-0011-optional-source-backed-gba-workspaces.md) | Optional source-backed GBA workspaces and sandboxed external build boundary | Accepted |
| [ADR-0012](ADR-0012-profile-declared-fixed-opponent-battle-types.md) | Profiles declare which trainer battle types have a fixed opponent | Accepted |
| [ADR-0013](ADR-0013-player-owned-input-lease.md) | The player owns the game's controls and lends them to agents | Accepted |
| [ADR-0014](ADR-0014-connect-agents-by-editing-their-settings.md) | Connect outside agents by editing their settings file | Accepted |
| [ADR-0015](ADR-0015-play-controller.md) | Show who is playing on a lit controller with its own shader | Accepted |
| [ADR-0016](ADR-0016-profiles-describe-record-outcomes.md) | Profiles describe what a record's values mean and add up to | Accepted |
| [ADR-0017](ADR-0017-adapters-describe-maps-and-map-people-are-editable.md) | Adapters describe maps, and map people are edited as records | Accepted |
| [ADR-0018](ADR-0018-native-iphone-app-with-its-own-emulator.md) | A native iPhone app that runs the game itself | Accepted |
| [ADR-0019](ADR-0019-paired-phone-over-private-networks.md) | A paired phone may connect over private networks and approve changes | Accepted |
| [ADR-0020](ADR-0020-one-device-holds-a-projects-game.md) | One device at a time holds a project's running game | Accepted |
| [ADR-0021](ADR-0021-declared-members-derived-values-and-safe-repointing.md) | Declared members, derived values, three honest states, and safe repointing | Accepted |
| [ADR-0022](ADR-0022-run-the-users-own-agent-programs-in-chat.md) | Run the user's own agent programs as the chat's default agent | Accepted |
