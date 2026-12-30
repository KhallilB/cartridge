# ADR-0017: Adapters Describe Maps, and Map People Are Edited as Records

## Status
Accepted (2026-12-22). The project owner approved the [design](../superpowers/specs/2026-12-22-map-flow-design.md) on that date. Adoption says what is built.

## Context
A map shows people as white boxes, maps have numbers for names, and every value on a map is read-only. In the chat there is no way to point at a person or a square. [ADR-0016](ADR-0016-profiles-describe-record-outcomes.md) lets profiles say what a record's values mean, and left editable map events as a separate decision. What stands on a map, and how it is laid out, differs between games, so [ADR-0003](ADR-0003-three-layer-game-agnostic-adapters.md) keeps it out of the runtime, the agent tools and the screens. The premise that could fail: a supported game keeps each person on a map as a fixed-size entry whose place, look and sight can be overwritten without moving anything else.

## Decision
Adapters describe a map as squares and marks linked to records, and people on it are edited in place through the same record edits as everything else.

- The map description is optional in the adapter contract. A game without it shows no map and no Point.
- A person's sprite, place (across and down) and sight become editable. Other values stay read-only. No free space is needed.
- A move and a trainer change can be saved together as one version, or not at all. Only the runtime changes project state.
- A failed name, sprite or movement check turns off that part only. It never fails the profile match or an edit.

Named format and tool changes:

| Where | Change |
| --- | --- |
| Adapter contract | `GameAdapter::map_look`, unsupported by default; `Outcome.place`, `Outcome.linked`, `Outcome.link_problem`, `RecordView.shared` |
| Command and agent tool | New read-only `map_look` |
| Profile, names | `[name_lists.map_areas]` with `pointer_at`; `area_names` on `[tables.maps]` |
| Profile, map events | `sight_types`, `sight_all_ways_types`, `max_sight`, `runtime_sprites_from`, `directions`, `[tables.map_events.place_notes]` |
| Profile, sprites | `[picture_sets.map_people]` with `format = "object_sprites"`, `sprites`, `count`, `palettes`, `palette_count`; `[name_lists.map_people]`; `sprite_picture` and `sprite_names` on `[tables.map_events]` |
| Records | `map_events` is no longer read-only; `linked_trainer_id` and `linked_trainer_schema` become one link, `linked_trainer` |
| `entity_propose`, `entity_batch_propose` | Optional `replaces` |
| `agent_focus` | Optional square |
| Workspace snapshot | Optional `map`: the open map, the pick and the points |

## Options considered
- **The adapter describes the map, you point and the agent answers on it (Chosen):** One map, editor and suggestion serve hand edits and the chat, and no screen needs a game's rules.
- **A small map inside each chat card (Rejected):** Works with the map closed, but is a second map to learn and too small to drag on. The card keeps only a still picture.
- **Agent controls for zoom, panels and selection (Rejected):** Flexible, but the agent spends its turn driving the screen and the camera can fight the person.
- **Screens that read map bytes and know each game's layout (Rejected):** Less contract to design, but it breaks ADR-0003 and agents would see different facts from people.
- **A separate move command (Rejected):** A move and a trainer change would be two saves, with no shared preview or approval.

Where the editor sits is a screen choice, not part of this commitment. The design records it: beside the map with a full window, not a card on the person or full window only.

## Consequences
- Each game's maps must be described before they can be used this way.
- Profiles reject unknown keys, so an older Cartridge can't load a profile that uses the new ones.
- An agent or screen that reads the two old trainer link fields must change.
- Editing in place rules out adding or removing people.
- `map_look` covers at most 128 by 128 squares a call, so a larger map is read in windows.
- A replaced suggestion is stored as rejected, with the newer one's id in its reason. That text must stay readable.
- The runtime closes a replaced suggestion even if the person had adjusted it. If no message told the agent of that, the app keeps it waiting. Approving it then stages what is shown as a new proposal and rejects the newer one. This is kept in memory, so a restart loses the adjustments as it does any others.

## Soundness boundary
- A square is only open or solid. Grass, water and other ground are not described.
- A shape check does not show that names, sprites or sight directions are right for a patched game.
- A solid square, a doorway or a taken square gives a note and never blocks.
- Squares that start scripts are not shown, so a move onto one is not flagged.
- The app shows a map over 128 squares on a side as art without marks. No supported game has one.
- Saving does not change the running game. It keeps the version it loaded.

## Threat model
Defends against the agent guessing who or where was meant after a pointed message, the agent changing who is picked, a map showing a name, sprite or sight line that could not be verified, and a move that half saves. It does not defend against profiles from untrusted sources, as in [ADR-0003](ADR-0003-three-layer-game-agnostic-adapters.md).

## Non-goals
- Adding or removing people, doors or signs.
- Painting tiles or changing what is solid.
- Importing or drawing sprites.

## Revisit if
A supported game's maps are not a grid of squares, its people are not fixed-size entries that can be overwritten in place, or dragging, switching to full window or following on its largest map misses 95 in 100 frames under 16.7 ms.

## Adoption
Owned by `src-tauri/src/sdk/`, `src-tauri/src/runtime/`, `src-tauri/src/adapters/gen3/`, `src-tauri/profiles/` and `src/map/`. Steps 7a through 17 (CRT-100 through CRT-110, CRT-107.01, and Step 17 of CRT-111) are built and tested on clean-room fixtures: camera and sprites, map editing and dragging, full window and Follow change, replacing suggestions, shared adjustments, agent look and suggestion outlines, map review, kept edits, the chat chip and starters, pointing and areas with "Ask about this", and `workspace_get` map pick/points with agent guidance and clean-room eval tasks. Step 18 (manual desktop checks on a real game, plus CRT-101 desktop width verification and CRT-104 release-build frame measurements) remains pending. It lands in this order, each step waiting on the one before, except that replacing a suggestion (5) waits only on CRT-099:

1. Read a map: `map_look` ([CRT-097](../../.waveboard/tasks/CRT-097.md)), then names in Gen 3 ([CRT-112](../../.waveboard/tasks/CRT-112.md)), then its squares and marks ([CRT-113](../../.waveboard/tasks/CRT-113.md)), then sprites ([CRT-098](../../.waveboard/tasks/CRT-098.md)).
2. Editable map people ([CRT-099](../../.waveboard/tasks/CRT-099.md)), then what a change to one reaches ([CRT-114](../../.waveboard/tasks/CRT-114.md)), then show it in the result ([CRT-120](../../.waveboard/tasks/CRT-120.md)).
3. See the map: names and pick ([CRT-100](../../.waveboard/tasks/CRT-100.md)), then camera and sprites ([CRT-101](../../.waveboard/tasks/CRT-101.md)).
4. Edit by hand: editor ([CRT-102](../../.waveboard/tasks/CRT-102.md)), moving ([CRT-103](../../.waveboard/tasks/CRT-103.md)), full window ([CRT-104](../../.waveboard/tasks/CRT-104.md)).
5. Replace a suggestion ([CRT-105](../../.waveboard/tasks/CRT-105.md)).
6. The agent answers on the map ([CRT-106](../../.waveboard/tasks/CRT-106.md), [CRT-107](../../.waveboard/tasks/CRT-107.md)).
7. Adjust by asking ([CRT-108](../../.waveboard/tasks/CRT-108.md)).
8. The chip and Point ([CRT-109](../../.waveboard/tasks/CRT-109.md), [CRT-110](../../.waveboard/tasks/CRT-110.md)).
9. Outside agents and the check on a real game ([CRT-111](../../.waveboard/tasks/CRT-111.md)).

## Validation
- **Planned:** Moving someone changes only their place bytes and the game still matches its profile. A move with a refused trainer change saves nothing. A made-up game that isn't Pokémon gets marks, moving, Point and suggestions with no change to screens or runtime, and one without maps shows neither the map nor Point. Frame times are measured in a release build.
- **Executed:** `cargo test -p cartridge --lib` covers CRT-097 with its `runtime::map_look` tests, CRT-112 with `gen3::map_names` and `gen3::names`, CRT-113 with `gen3::map_look`, CRT-098 with `gen3::pictures` and `gen3::map_look`, and CRT-099 and CRT-114 with `gen3::map_people`, all on made-up games. `cargo test -p cartridge --test adding_a_game` moves a person in a made-up game that isn't Pokémon, with no runtime change made for it. `npx vitest run src/map` covers CRT-100, CRT-101, CRT-102 and CRT-103 on made-up maps, sprites and people. With `src/shell` and `src/chat` it covers the full window of CRT-104: filling the window and back, turning back halfway, and what stays as it was. With `src/ui` it covers Follow change: what it frames and dims, that it waits for a drag, the copy that flies to the editor, the Fill after a save, the walk back after Discard, and all of that at once with reduced motion. With `src/state` and `src/approvals` it covers what the agent looks at in CRT-106: following and pausing, the arrow, the ring, and the link from the chat. It also covers what the agent suggests: who is outlined and where, with your own values too, and when an outline leaves. `npx vitest run src/chat src/App` covers the chip of CRT-109: who it shows and sends, your changes and those on a suggestion, on its card or under review, the check before a message goes, leaving it out, and the starters. With `src/map` it covers pointing in CRT-110: the numbers in the text and on the map, what is sent for a person, a square and an area on one map or two, keyboard pointing and area stretching, pre-send refreshing and stale-point warnings, bidirectional marker lighting, "Ask about this", sending that fails, pointing without the built-in agent, and that nobody is picked or moved meanwhile. `cargo test -p cartridge agent_focus` covers its optional square. `cargo test -p cartridge --lib replace_tests` covers CRT-105. `npx vitest run src/map/NewerSuggestion.test.tsx src/approvals/adjustments.test.tsx` covers CRT-107.01 and CRT-108: shared adjustments, set-aside changes, `lostOnApprove`, held adjusted suggestions, and sliding or switching to a newer one. `cargo test -p cartridge --test mcp_workspace --test runtime_contracts --test mcp_http`, `cargo test -p agent-eval`, and `npx vitest run src/App.test.tsx` cover Step 17 of CRT-111: `workspace_get` and `workspace_state_sync` map pick and up to nine points, older snapshots without `map`, agent guidance for points/picked people/replacing, clean-room eval tasks T15–T17 on a made-up practice map, and sending map state from the app without syncing during a drag. Frames haven't been measured in a release build, and Step 18 hasn't been checked on a real game or in the desktop app yet. The design records a read-only check of a real game file on 2026-12-22, which found that map names, sprites, sight directions, doors and signs can be read with a check for each. It was not rerun for this record.

## Links
- Extends the adapter contract and profile format in [ADR-0003](ADR-0003-three-layer-game-agnostic-adapters.md).
- Extends [ADR-0016](ADR-0016-profiles-describe-record-outcomes.md), and takes up the map events it left out.
- [Design](../superpowers/specs/2026-12-22-map-flow-design.md), [first plan](../superpowers/plans/2026-12-22-map-flow.md), and [remaining plan](../superpowers/plans/2026-12-25-map-flow-remaining.md)
- [CRT-096](../../.waveboard/tasks/CRT-096.md)
- [CRT-054](../../.waveboard/tasks/CRT-054.md) adds, changes and removes people, doors and triggers in games whose profile declares free space, by the rules in [ADR-0010](ADR-0010-agnostic-authoring-ir-and-agent-reconciliation.md) and [ADR-0021](ADR-0021-declared-members-derived-values-and-safe-repointing.md). There, someone's elevation, movement, battle type, flag, sprite link and script link are editable too, and `map_id` is a link to the map instead of text. People stay `map_events`, `map_npcs` is another name for it, and `map_warps`, `map_triggers`, `map_scripts` and the sprites are new kinds of record. The optional profile keys are `last_movement_type`, `special_warp_maps` and `special_warp_ids`. Signs still can't be added.
- Related draft: [CRT-069](../../.waveboard/tasks/CRT-069.md) edits tiles and collision.
