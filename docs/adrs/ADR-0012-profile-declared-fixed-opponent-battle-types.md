# ADR-0012: Profiles Declare Which Trainer Battle Types Have a Fixed Opponent

## Status
Accepted (2026-12-20).

## Context
Map characters link to trainers by reading the trainer ID out of their `trainerbattle` script command. Some battle types ignore that ID and choose the opponent while the game runs. In Emerald, all 64 Battle Pyramid characters carry the placeholder ID 494, so each one linked to a trainer the player never fights there. Battle type numbers differ between Gen 3 games, so the adapter cannot hold them. The premise that could fail: a type number always means the same thing within one game.

## Decision
`[tables.map_events]` gains a required `fixed_opponent_battle_types` list, and a character links to a trainer only when its battle type is in that list. A missing or empty list fails profile loading. A type that is not listed, including an unknown one, leaves the character unlinked.

## Options considered
- **List the types with a fixed opponent (Chosen):** An unknown or forgotten type loses a link instead of showing a wrong one, which matches the fail-closed rule in [ADR-0003](ADR-0003-three-layer-game-agnostic-adapters.md).
- **List the types chosen at run time (Rejected):** Shorter, but a forgotten type would show a wrong trainer.
- **Hardcode the type numbers in the adapter (Rejected):** Breaks the next Gen 3 game and the three-layer split.

## Consequences
- Every profile with `[tables.map_events]` must declare the list, so an older custom profile stops loading until it does.
- Rematch types (5 and 7 in Emerald) stay unlinked, because the game picks the rematch team from the player's progress.

## Soundness boundary
The list does not prove that a listed trainer is the one fought. Scripts that branch before the battle command are still not followed.

## Threat model
Defends against showing a misleading trainer link. Links are read-only, so this does not protect ROM bytes; edits keep their own provenance checks.

## Non-goals
- Resolving Battle Pyramid, Trainer Hill or rematch opponents.
- Decoding full event scripts.

## Revisit if
A supported game needs more than the battle type to tell whether the opponent is fixed, or the script codec replaces this scan.

## Adoption
Owned by `src-tauri/src/adapters/gen3/events.rs` and `src-tauri/profiles/`. Shipped with the Emerald profile.

## Validation
- **Planned:** None outstanding.
- **Executed:** `shipped_profile_links_only_battle_types_with_a_fixed_opponent`, using the shipped Emerald profile and a clean-room ROM.

## Links
- Extends the profile format in [ADR-0003](ADR-0003-three-layer-game-agnostic-adapters.md).
