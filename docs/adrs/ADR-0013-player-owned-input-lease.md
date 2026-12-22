# ADR-0013: The Player Owns the Game's Controls and Lends Them to Agents

## Status
Proposed (2026-12-22).

## Context
Agents can press buttons and step the game the player is playing ([ADR-0004](ADR-0004-in-process-libmgba-zero-json-media.md), [ADR-0007](ADR-0007-in-app-agent-chat-and-onboarding.md)). Until now nothing said whose turn it was, so an agent could act on the player's game at any time. The existing approval gate covers ROM changes, not play. The premise that could fail: one owner at a time is enough, because the player and an agent never need to play together.

## Decision
The emulator has one input owner, the player by default, and an agent may press buttons or step the live game only while the player has handed over the controls. The runtime enforces this on every agent press and before every stepped frame, and refuses with `HUMAN_TAKEOVER`. Only the app's own UI can change the owner. Taking the controls back stops the agent's running script or step and releases its buttons.

Exempt: `emu_run_script`, because it puts the game and its battery save back afterwards. Also unchanged: agents may still pause, change speed, reload and use save states without the controls.

## Options considered
- **One persistent owner, granted by the player (Chosen):** Fails closed, survives between calls, and can be shown on screen as one switch.
- **Stop agents only while the player is pressing something (Rejected):** This is what scripts already do. It leaves the agent free to act again the moment the player pauses to think.
- **Ask the player to approve each press (Rejected):** Too many prompts for real play, so players would stop reading them.

## Consequences
- An agent that plays the live game must handle `HUMAN_TAKEOVER` and wait for the player.
- Every new agent command that acts on the live game must check the owner or be listed here as exempt.
- The owner is not saved. Restarting the app gives the controls back to the player.

## Soundness boundary
Pausing, reloading or loading a save state can still disrupt the player's game without the controls. The lease does not tell agents apart: any connected agent may use it once granted.

## Threat model
Defends the player's live session against an agent acting out of turn or after being stopped. It does not protect ROM bytes, which keep their own approval gate, or defend against code running as the app itself.

## Non-goals
- Player and agent playing at the same time.
- Separate leases for separate agents.

## Revisit if
Agents disrupt play through the exempt commands, or two agents need to be granted the controls separately.

## Adoption
Owned by `src-tauri/src/emulator/service.rs` and `src-tauri/src/runtime/emulator.rs`. Ships with CRT-013.

## Validation
- **Planned:** Try the handover in the desktop app with a real agent and a real controller.
- **Executed:** `cargo test --lib takeover` and `cargo test --lib revoking_the_agent_lease`, covering refused presses and steps, self-granting, handback during a script or step, and cancelled calls.

## Links
- Builds on [ADR-0004](ADR-0004-in-process-libmgba-zero-json-media.md) and [ADR-0007](ADR-0007-in-app-agent-chat-and-onboarding.md).
