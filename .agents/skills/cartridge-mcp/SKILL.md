---
name: cartridge-mcp
description: Operate the Cartridge ROM workbench over MCP safely—inspect entities, propose typed edits for local user approval, reload the embedded libmgba emulator, and observe runtime output.
---

# Cartridge MCP Workflow

Use this workflow when piloting **Cartridge** from `agy`, `Claude Code`, or `Codex CLI`.

## Core Loop

1. **Discover capabilities first:** Call `project_get` and `project_capabilities` before assuming which entities or fields are editable. If the loaded ROM is in Layer 1 (`generic`) mode, do not guess game-specific offsets.
2. **Inspect before proposing:** Call `entity_search` / `entity_get` at the current revision so you have the exact `expected_revision` and current field values.
3. **Preview, then suggest:** Call `change_preview` to see the record before and after; it changes nothing. Send each value as `entity_get` returns it, such as `{"kind":"u8","value":30}`. Then suggest with `entity_propose`, or `entity_batch_propose` for several records, passing `expected_revision`. Use `entity_names` to find a value's number by name. Use `changes_propose` only for byte changes no record edit can make. Then wait for the person to approve it in Cartridge.
4. **When an edit is refused:** Read the reason in the tool result and fix the value. On `REVISION_CONFLICT` the game has changed: read the record again and suggest again from the current version.
5. **Playtest and verify:** After approval commits a new revision, call `emu_reload_latest` and `emu_step_frames` / `emu_capture_frame` to observe actual runtime behavior. Respect `emu.takeover` if the human takes the controller back.

## Which Tool

| What a person can do | Tool |
|---|---|
| Find a record | `entity_search` |
| Open a record | `entity_get` |
| See the names behind a value's numbers | `entity_names` |
| See a change before and after | `change_preview` |
| Suggest a change to one record | `entity_propose` |
| Suggest changes to several records at once | `entity_batch_propose` |
| Check on a suggestion | `proposal_get`, or `proposal_list` for all of them |
| Show the person a record, with a note on why | `agent_focus` |
| Show the person a pane | `ui_navigate` |
| Approve or reject | No tool. Only the person can, in Cartridge |

`agent_focus` and `ui_navigate` move the screen only while the person has Follow agent on, in a wide window. They never move it while the person has unsaved edits or is using the keyboard in the side panel. A text box they left the cursor in counts, even while they are in another window. If the person edits a suggestion before approving it, `proposal_get` shows yours as rejected with the reason "Approved with edits"; the edited one is a separate suggestion in `proposal_list`.
