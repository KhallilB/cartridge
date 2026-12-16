---
name: cartridge-mcp
description: Operate the Cartridge ROM workbench over MCP safely—inspect entities, propose typed edits for local user approval, reload the embedded libmgba emulator, and observe runtime output.
---

# Cartridge MCP Workflow

Use this workflow when piloting **Cartridge** from `agy`, `Claude Code`, or `Codex CLI`.

## Core Loop

1. **Discover capabilities first:** Call `project_get` and `project_capabilities` before assuming which entities or fields are editable. If the loaded ROM is in Layer 1 (`generic`) mode, do not guess game-specific offsets.
2. **Inspect before proposing:** Call `entity_search` / `entity_get` at the current revision so you have the exact `expected_revision` and current field values.
3. **Propose, never force-write:** Call `changes_propose` (or domain `*_propose` tools) with `expected_revision` and a clear `reason`. Wait for the user to approve the inline Before/After diff in the Cartridge UI.
4. **Handle `REVISION_CONFLICT` cleanly:** If the user edited the entity while you were planning, re-read the entity at the new `observed_revision` and submit a fresh proposal.
5. **Playtest and verify:** After approval commits a new revision, call `emu_reload_latest` and `emu_step_frames` / `emu_capture_frame` to observe actual runtime behavior. Respect `emu.takeover` if the human takes the controller back.
