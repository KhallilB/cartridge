# ADR-0016: Profiles Describe What a Record's Values Mean and Add Up To

## Status
Accepted (2026-12-22). The project owner approved the [design](../superpowers/specs/2026-12-22-record-outcomes-design.md) on that date.

Its section "Room for the map work" was added after approval. The owner has not reviewed it, and it is not part of what was approved. One rule below comes from it and is marked.

## Context
Records and suggestion cards show raw numbers: a trainer's class is `2`, not "Hiker". Nothing shows what a change will look like. What a number means differs between games, so [ADR-0003](ADR-0003-three-layer-game-agnostic-adapters.md) keeps it out of the runtime, the agent tools and the screens. Today an adapter has no way to pass it on. The premise that could fail: a supported game keeps its names and pictures in fixed tables whose shape can be checked.

## Decision
Profiles declare what a record's values point to and add up to, and adapters return it as a view that screens only draw.

- A value can link to a name, a picture, another record, or some bits of a stored number.
- A record can have an outcome, which is a main subject and its members, and short notes about a change.
- The agent names a change and Cartridge draws it. A read-only preview stages the edits with the code that saves them, applies them to a copy in memory, and reads the records back.
- Every After is read once all the edits are applied. *(From the map section, not yet reviewed.)*
- Name and picture tables have their own shape checks. A failed check turns off that link only.

The profile and suggestion formats gain these parts, all optional:

| Where | Added |
| --- | --- |
| Profile | `name_lists`, `picture_sets` |
| Field | `bits`, `names`, `picture`, `group`, `short_label`, `technical` |
| Table | `outcome`, `notes` |
| Party | `group`, `species_names`, `species_picture` |
| Stored suggestion | `edits`: each record and value, beside the byte patches |

These lists are open. Kinds of link, picture formats and parts of an outcome can be added later.

## Options considered
- **The agent names the change, Cartridge draws it (Chosen):** Now and After both come from the game file, so they can be trusted. The agent can only show layouts Cartridge supports.
- **The agent arranges ready-made parts (Rejected):** More freedom, but more to build, and results vary by model.
- **The agent writes its own page (Rejected):** Could show a result that isn't true, and runs agent-written code in the app.

## Consequences
- Each game's names, pictures and outcomes must be described before its records show them. Until then its values stay plain numbers.
- Profiles reject unknown keys, so an older Cartridge can't load a profile that uses the new ones.
- Emerald's combined music and gender byte becomes read-only and is edited as two values. An agent that still writes the old field is refused. Suggestions already stored can still be approved.
- Stored suggestions are kept for good, so `edits` must stay readable in every later version.

## Soundness boundary
A shape check shows that a table is where the profile says. It does not show that its contents are right, so a renamed class shows its new name. Labels written in a profile can be wrong for a patched game. An outcome shows how a record looks, not how hard a fight is.

## Threat model
Defends against a wrong name or picture, an After that saving would not produce, and an agent showing a result that isn't true. It does not defend against profiles from untrusted sources, as in [ADR-0003](ADR-0003-three-layer-game-agnostic-adapters.md).

## Non-goals
- Making map events editable. That is a separate decision.
- Importing or drawing new art, which [ADR-0010](ADR-0010-agnostic-authoring-ir-and-agent-reconciliation.md) covers.
- Outcomes for records other than trainers in the first version.

## Revisit if
A supported game's names or pictures have no table that can be checked, a game's result can't be shown as a subject and its members even with added parts, or After can't update within 150 ms of a change.

## Adoption
Owned by `src-tauri/src/sdk/`, `src-tauri/src/adapters/gen3/` and `src-tauri/profiles/`. The tickets also change `src-tauri/src/runtime/`, `src-tauri/src/agent/`, `src-tauri/src/mcp/` and `src/`. Built in `CRT-080` to `CRT-089`.

## Validation
- **Checked by tests:** For each editable field, After equals the record read back after saving. A made-up game that isn't Pokémon gets names, a picture and an outcome with no change to the runtime or screens. A damaged table gives raw numbers or no picture.
- **Executed:** The Emerald name and picture tables were checked read-only against an English 1.0 file on 2026-12-22, and every entry had the expected shape. The design lists them. On 2026-12-23, on Emerald in a release build on a busy machine, a preview of one or a hundred trainers took about 70 to 135 ms and a suggestion about 130 to 160 ms, within the 150 ms target for a preview.

## Links
- Extends the profile format and adapter contract in [ADR-0003](ADR-0003-three-layer-game-agnostic-adapters.md).
- Fits [ADR-0010](ADR-0010-agnostic-authoring-ir-and-agent-reconciliation.md), which is still Proposed: links to records use its `EntityRef`.
- Pixels travel as binary, following [ADR-0004](ADR-0004-in-process-libmgba-zero-json-media.md).
- [Design](../superpowers/specs/2026-12-22-record-outcomes-design.md) and [plan](../superpowers/plans/2026-12-22-record-outcomes.md)
- [Adding a game](../adding-a-game.md) says what an adapter gives and what each part shows.
- [CRT-093](../../.waveboard/tasks/CRT-093.md)
