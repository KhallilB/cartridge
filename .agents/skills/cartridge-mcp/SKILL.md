---
name: cartridge-mcp
description: Operate the Cartridge ROM workbench over MCP safely—read records, suggest changes for the person to approve, load the result into the emulator, and check that it works.
---

# Cartridge MCP Workflow

Use this workflow when piloting **Cartridge** from `agy`, `Claude Code`, or `Codex CLI`.

## Core Loop

1. **See what works first:** Call `project_get` and `project_capabilities` before assuming which records can be changed. If Cartridge doesn't know the game, it has no records: read bytes with `rom_read_region` and suggest changes with `changes_propose`. Don't guess where a game keeps things.
2. **Read before suggesting:** Call `entity_search` and `entity_get` on the latest version, so you have its number for `expected_revision` and the current values.
3. **Preview, then suggest:** Call `change_preview` to see the record before and after; it changes nothing. Send each value as `entity_get` returns it, such as `{"kind":"u8","value":30}`. Then suggest with `entity_propose`, or `entity_batch_propose` for several records, passing `expected_revision`. Use `entity_names` to find a value's number by name. Use `changes_propose` only for byte changes no record edit can make. Then wait for the person to approve it in Cartridge.
4. **When an edit is refused:** Read the reason in the tool result and fix the value. On `REVISION_CONFLICT` the game has changed: read the record again and suggest again from the current version. If a saved change made every record unreadable, suggest going back with `changes_revert_propose`.
5. **Playtest and verify:** Once the person approves, call `emu_reload_latest`, then `emu_step_frames` and `emu_capture_frame`, to see the change in the running game. Stop if the person takes the controls back (`emu.takeover`).

## Which Tool

| What a person can do | Tool |
|---|---|
| See which kinds of record there are | `entity_schemas` |
| See which kinds of record can be created, updated, or deleted, plus reference targets and asset limits | `authoring_capabilities` |
| List the script actions this game supports | `script_verbs` |
| Validate or stage a multi-resource authoring bundle (`dry_run` then `propose`) | `authoring_reconcile` |
| Find a record | `entity_search` |
| Open a record | `entity_get` |
| See the names behind a value's numbers | `entity_names` |
| See a change before and after | `change_preview` |
| Suggest a change to one record | `entity_propose` |
| Suggest changes to several records at once | `entity_batch_propose` |
| Suggest going back to an earlier version | `changes_revert_propose` |
| Name a version to come back to, or suggest going back to one | `checkpoint_pin_propose`, `checkpoint_rewind_propose` |
| List the saved versions, each with a name for what changed in it | `revision_list` |
| List the checkpoints: versions the person labelled, or that Cartridge labelled itself, such as Initial import | `checkpoint_list` |
| See what changed between two versions | `rom_diff` |
| Check on a suggestion | `proposal_get`, or `proposal_list` for all of them |
| Show the person a record, or a square of a map, with a note on why | `agent_focus` |
| Show the person a pane | `ui_navigate` |
| Build a locally approved source workspace and hot-reload the `.gba` | `workspace_build` |
| Approve or reject | No tool. Only the person can, in Cartridge |

A `schema_id` is a kind of record, such as `trainers`. `entity_schemas` lists them. `agent_focus` and `ui_navigate` call the same thing `entity_type`.

`workspace_build` only runs a build profile the person has already approved locally in Cartridge (never arbitrary shell commands). If the build fails, read the returned `diagnostics` (`file`, `line`, `column`, `message`) to fix the source before running it again; on success, Cartridge verifies the `.gba` SHA-256, commits a revision, and reloads the running emulator.

For multi-resource authoring (sprites, scripts, and linked records), call `authoring_capabilities` and `script_verbs` first, then run `authoring_reconcile` with `mode: "dry_run"` to validate `$ref` links and inspect any structured `diagnostics` (`resource_ref`, `field_path`, `constraints`, `suggested_fix`) with zero writes. Once clean, call `authoring_reconcile` with `mode: "propose"`, `request_id`, and `expected_revision` to stage one atomic suggestion for the person to approve in Cartridge.

To add, move, change or remove people (`map_events`, also `map_npcs`), doors (`map_warps`) and triggers (`map_triggers`), use `authoring_reconcile`. It works only if `authoring_capabilities` lists create and delete for them.

- Someone new needs `map_id` (a link to a map, `{"kind":"entity_ref","value":"0:0"}`), `x` and `y`. Nothing can move to another map later. Give them a `sprite` and a `script`, either an id from `entity_search` or a `$ref` to one in the bundle.
- A door also needs `dest_map` and `dest_warp`, the number of the door it arrives at, from 0. That door must be in the game already or added earlier in the same bundle. Two new doors that lead to each other take two suggestions.
- Don't remove a door and send another door to the same map in one bundle. The numbers after the removed door shift, so `DOOR_NUMBER_UNCLEAR` or `DOOR_STILL_USED` refuses it. Suggest the removal first, and set `dest_warp` in a second suggestion once it is approved. Doors numbered before the removed one are fine.
- A trigger also needs `var` and `script`.
- An id is a place in the map's list. In a bundle it means the record as it was before the bundle, and so does an upsert's `match_key`. Reach something added earlier in the bundle by its `$ref`: `KEY_FITS_ONLY_THIS_BUNDLE` means a key found only that. After a delete is saved, later ids on that map move down by one, so search again.
- Leave `local_id` out for someone new, unless a script names it. It never changes afterwards.
- To move someone in a script, set `actor` in `move_actor` to their id from `entity_search`, such as `"0:0:1"`, or to `{"$ref": "guard"}` for someone in the same bundle. Cartridge writes their `local_id`. `"actors:3"` or `"3"` is a `local_id` already: whoever has it on the map where the script runs.
- If someone new should run a script that moves them, add them without `script`, then set it with an `update` whose `id` is their `$ref`. Two resources can't each `$ref` the other.
- `ACTOR_ON_ANOTHER_MAP` and `ACTOR_MAP_UNKNOWN` warn that the script may move someone else, or nobody. Have a person or trigger on that person's map run it. If you can't, tell the person approving.
- `SHARED_MAP_EVENTS` means two maps use the same list. Pick another map. `DOOR_STILL_USED` names the doors to point elsewhere first.
- Before removing a door, tell the person that scripts which send the player there weren't checked.

A project connected to a pokeemerald, pokeemerald-expansion or pokefirered source folder takes the same calls, with the differences below. No command can connect a folder yet, so don't tell the person how to connect one.

- `authoring_reconcile` works only with `mode: "dry_run"`. It writes nothing and returns `file_changes`: each file's path and a diff the person can apply with `git apply`. `mode: "propose"` is refused, because Cartridge can't save to a source folder yet. Say so, and don't call the change saved.
- A diff can be too long to show in full. Then `truncated` is true and a `DIFF_TRUNCATED` warning names the file. Applying it would make only part of the change, so say it is cut and use a smaller change.
- A new picture's or move's name must be free in all of the folder's C code, assembly and makefiles.
- `BUILD_RULES_NOT_CHECKED` means Cartridge couldn't tell how the picture it copied is built, or whether a rule for the new one is already there. Without the right rule the new picture is cut up wrongly. Tell the person what the warning says to check.
- A new picture's own file isn't in the diffs, only its path, size and hash. The person has to save that file themselves, or the folder won't build.
- Use the folder's own names, such as `OBJ_EVENT_GFX_...`, `FLAG_...` and `MOVE_...`, not numbers. A wrong name comes back as `UNKNOWN_DECOMP_SYMBOL` with the closest match.
- `authoring_capabilities` lists each kind of record's `fields`, and `script_verbs` marks what this folder can't do with `available: false`. No call lists or reads the folder's records.
- A record's id is its map's name and its place in the list, such as `MAP_...:0`. `local_id` is a name in scripts here, not a number, and it can be changed while no script uses it.
- A `match_key` that fits several records is refused with `AMBIGUOUS_MATCH`. Add a field that only one of them has.
- Often only the last person on a map can be removed (`LOCAL_IDS_WOULD_CHANGE`). Hide anyone else with `flag_id`.
- Write map script steps by name, as `{"op": "message", ...}`. Write move animation steps as `{"op": "verb", "name": "delay", ...}`, apart from `end`, `return`, `jump` and `call`.
- A script changes only when every script file the game includes can be read. A part of it that another script or C code uses isn't replaced, and a new label must be free in all of them. A `SHARED_SCRIPT` warning names the other maps that run it. `SCRIPT_USED_BY_OFFSET` names a file that uses a place inside the script, which the change may move.
- In `move_actor`, `actor` can also be a name such as `LOCALID_...`. A number is a place in the map's list of people, counted from 1. An id from another map is refused with `ACTOR_NOT_FOUND`, not warned about.
- It covers maps, people (`map_events`), doors, triggers, signs, trainers, map scripts, people's pictures, moves and move animations (`battle_anims`). Trainers can be changed but not added, and their parties can only be read.
- A move, or a trainer, is refused when a later entry in its list may be the same one, or when that can't be told. An animation changes only when every file its main file includes can be read. `MOVE_NUMBER_UNKNOWN` names what may already have the new move's number, in a header, a list or an assembly file, so ask the person to check each name. A move's value is refused for the same macro reasons as a trainer's.
- For a new move with its own look, put a `battle_anims` script and a `moves` create in one bundle, with `animation: {"$ref": "..."}`.
- Before a door or person is removed, every script and assembly file the game is built from is checked for uses. If a map script is missing or can't be read, the removal is refused.
- `SCRIPT_USE_NOT_CHECKED` names commands that may use the door or person in a way Cartridge can't follow, such as a macro it couldn't write out in full. Ask the person to look at them before approving.
- `MACROS_NOT_FOLLOWED` means the project's macros took too much work, so the check stopped before the end. Any use may have been missed. Tell the person to search for uses and to build before going on.
- C code can use doors and people by number, and so can script lines of plain numbers. Every removal comes with `C_CODE_NOT_CHECKED`, and sometimes `SCRIPT_PERSON_UNKNOWN`, for a script that picks someone through a variable. Tell the person approving what wasn't checked, and name the files in the warning.
- `NAME_MAY_BE_JOINED` names a file that puts names together out of parts, so it could use an old name or already have a new one. `C_SEARCH_INCOMPLETE` means not every file could be searched. Tell the person to search for the name it gives.
- A trainer's value is refused when a macro in the list may set it again, or when Cartridge can't find what a name in it stands for. The message gives the line and the reason. A name a makefile sets with `-D` counts as found, even when its value isn't known. Have the person check that line by hand.
- `entity_search` and `entity_get` still read the built game, not the folder.
- Pass on any warning, such as `SHARED_ANIMATION`, `SHARED_PALETTE_SLOT` or `NAME_DEPENDS_ON_BUILD`. It says what else would change or what to check.

`agent_focus` shows a map, or someone on one, on the map, and anything else in Records. For a square, name the map and give `x` and `y` together. If the map has no such square, only the map is shown. It never changes who the person picked, so while someone is picked it opens no other map. The open map then only points to it.

`agent_focus` and `ui_navigate` move the screen only while the person has Follow agent on, in a wide window. A map that is already open also follows in a narrow one. They never move it while the person has unsaved edits, has moved the open map by hand or is using the keyboard in the side panel. With the pointer over the map panel, or over the chat while the map fills the window, a record, a pane or another map waits until the pointer leaves. A move of the open map waits only while the pointer is on the map itself. Following goes on once they close the map, press Back to agent or send a message. A text box they left the cursor in counts, even while they are in another window. If the person edits a suggestion before approving it, `proposal_get` shows yours as rejected with the reason "Approved with edits"; the edited one is a separate suggestion in `proposal_list`.
