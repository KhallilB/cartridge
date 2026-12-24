# ADR-0015: Show Who Is Playing on a Lit Controller With Its Own Shader

## Status
Accepted (2026-12-22).

## Context
[ADR-0013](ADR-0013-player-owned-input-lease.md) lets the player lend the game's controls to an agent, but the screen showed this as a switch plus a row of labels over the game. The labels left out Select, L and R, used the project's colour for the agent, and never showed the player's own presses. [ADR-0006](ADR-0006-kbui-and-cartridge-cast-layer.md) limits Cartridge to two shaders, and its design language says clear glass means a suggestion. The premise that could fail: one lit object can run beside the live game without costing it frames.

## Decision
The emulator pane shows one lit controller, joined to the cartridge's dock, as the only picture of who has the controls and which buttons are held. This adds a third shader to the two ADR-0006 allows, and widens clear glass to also mean "the agent has the controls". Everything else in ADR-0006 still holds.

The controller uses the shared WebGL2 context and the four existing springs. It draws only while something moves. It falls back to a flat drawing without WebGL or with forced colours. It shows only presses that were really sent, and it never changes who may press: ADR-0013's rules are untouched.

## Options considered
- **A lit controller with its own shader (Chosen):** The player and the agent share one object, so a handover is something you see happen. Costs a third shader.
- **Keep the switch and labels, and fix the gaps (Rejected):** Cheapest. The state would still be spread over three places, and small labels over the game cover it.
- **Draw the controller with plain CSS or SVG (Rejected):** No new shader, but clear and coloured resin, the crossing line and the light in the traces would be separate imitations beside the real cartridge.

## Consequences
- A third shader to maintain, about 260 lines, plus a flat version that must show the same states.
- The controller takes more height in the pane than the old deck did.
- Other uses of clear glass must stay about the agent, or the meaning breaks.

## Soundness boundary
This does not make every agent press visible. Scripts run by `emu_run_script` report nothing while they run, and stepped frames report late. It does not verify frame rate on Windows.

## Threat model
Defends against a player not noticing that an agent holds the controls. The lease itself is enforced by the runtime, not by this picture.

## Non-goals
- Letting the built-in agent press buttons.
- Showing what the agent reads or suggests. CRT-079 adds that at the cartridge, with this shader and the design language's existing moments.
- Remapping buttons by clicking the picture.

## Revisit if
The live game drops below 60 fps while the controller moves on a supported machine, or players misread clear keys as disabled.

## Adoption
Owned by `src/emulator/controller/`. Ships with CRT-078.

## Validation
- **Planned:** Try it in the desktop app with a real agent and a real gamepad. Check Windows.
- **Executed:** `npx vitest run src/emulator`. On one Mac in WKWebView at pane size: 62 to 64 fps through handovers and fast presses, and no draws at rest.

## Links
- Amends [ADR-0006](ADR-0006-kbui-and-cartridge-cast-layer.md): the shader count and the meaning of clear glass.
- Builds on [ADR-0013](ADR-0013-player-owned-input-lease.md).
- Specification: [docs/design-language.md](../design-language.md)
