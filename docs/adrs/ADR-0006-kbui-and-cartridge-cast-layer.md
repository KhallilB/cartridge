# ADR-0006: Adopt `@kb.ui/*` 0.15 with Cartridge Cast Layer and Bundled Recursive

## Status
Accepted (2026-12-17)

## Context
Cartridge's WebView needs a coherent, accessible UI foundation before feature panes (`CRT-009` Entity Inspector, `CRT-010` Map Viewer, `CRT-011` Proposal Review, `CRT-023` Hex/Diff, `CRT-025` EmulatorPane, `CRT-028` Controls, `CRT-030` Resizable Panes) are built. Hand-rolling bespoke primitives duplicates focus management, dialog trapping, keyboard navigation, and surface styling already solved in `kbui`, while adopting `kbui` with only a colour swap loses Cartridge's core visual model ("you can see into it; colour means decided"). Cartridge is developed and released in lockstep with `@kb.ui/*` `0.15` (cutting-edge resin surfaces, floating glass overlays, and panel handles).

Premise that could fail: `@kb.ui/*` `0.15` ships breaking surface or token changes faster than Cartridge can track, or WebGL2 cast shaders degrade frame pacing alongside the 60 fps emulator canvas on lower-end Windows/macOS GPUs.

## Decision
Cartridge adopts `@kb.ui/tokens`, `@kb.ui/css`, and `@kb.ui/react` (`0.15`) as its sole component library for standard controls, paired with a small Cartridge cast layer (two WebGL2 shaders with flat solid-colour fallback, ~40 lines of spring physics matching kbui's four springs, OKLCH eight-scheme colour rules, and offline-bundled Recursive under SIL OFL 1.1) as specified in [docs/design-language.md](../design-language.md).

Enforcement:
- `src/AGENTS.md` and `docs/review-guidelines.md` block rebuilding standard `kbui` controls (`Button`, `Input`, `Select`, `Switch`, `Tabs`, `Dialog`, `Panel`/`Handle`) in `src/` and enforce the six "Where to hold back" rules.
- `CRT-029` adds the `@kb.ui/*` `0.15` packages and Recursive OFL license entry in `THIRD_PARTY_LICENSES.md` before `CRT-009`, `010`, `011`, `023`, and `033`–`037` land.
- Exemption: `src-tauri/` and `crates/` remain unaffected; the `<canvas>` emulator viewport stays raw canvas rendering per ADR-0004.

## Options considered
- **Option A (Chosen): `@kb.ui/*` 0.15 + small Cartridge cast layer.** Reuses kbui's accessible controls, focus management, 10° light, and four springs while reserving two small WebGL2 shaders and OKLCH schemes for Cartridge-specific objects (cast values, cartridge, dock, core sample).
- **Option B (Rejected): `@kb.ui/*` with colour theme overrides only.** Lowest maintenance, but loses the clear-glass vs filled-colour approval model and project cartridge metaphor.
- **Option C (Rejected): Custom Cartridge primitive library (`src/ui/primitives.tsx`).** Maximum visual freedom, but forces Cartridge to build and maintain accessible dialogs, selects, switches, tabs, and split-panel handles already provided by kbui.

## Consequences
- Adds frontend runtime dependencies (`@kb.ui/tokens`, `@kb.ui/css`, `@kb.ui/react` `0.15`) and bundles Recursive font files offline (~OFL 1.1 attribution required in `THIRD_PARTY_LICENSES.md`).
- Requires maintaining two small WebGL2 shaders (castings and dock) plus a flat solid-colour fallback and ~40 lines of spring physics with zero external shader or animation library dependencies.
- Ties `CRT-029` and downstream UI milestones to `@kb.ui/*` `0.15` pre-release/release cadence.

## Soundness boundary
This decision does not verify Windows WebView2 WebGL2 shader performance, screen-reader announcement wording for custom cast states, or 60 fps frame pacing when castings run simultaneously beside the live `libmgba` emulator canvas. Each must be verified in `CRT-033`, `CRT-034`, and `CRT-036`.

## Threat model
Defends against UI accessibility regressions (broken focus traps, unlabeled controls), visual drift across independent PRs, and accidental network font fetches (Recursive is bundled offline). Does not defend against untrusted ROM art or shader driver bugs; game art stays local per ADR-0003 and WebGL failure must fall back to flat solid colour.

## Non-goals
- Adding third-party WebGL frameworks (Three.js) or external spring animation libraries.
- Committing retail game art or ROM assets to test scheme extraction (`CRT-035` uses clean-room fixtures only).
- Replacing `kbui` standard controls with custom shader-rendered widgets.

## Revisit if
- `@kb.ui/*` `0.15` slips past Cartridge's M2 UI window without an installable pre-release or workspace link.
- Cast shaders cause measurable frame drops below 60 fps alongside the live emulator on macOS or Windows WebView2 and cannot be bounded without disabling shaders by default.

## Adoption
- Owner: Frontend / WebView lane (`src/`).
- Evidence: Pending M2 (`CRT-029`, `CRT-033`–`CRT-035`) and M3 (`CRT-036`–`CRT-037`).

## Validation
- **Planned:** `npm run typecheck`, `npm run lint`, `npm test`, `npm run build` in `CRT-029`; WebGL2 + flat-fallback tests in `CRT-033`; contrast and keyboard-navigation checks per `docs/design-language.md` ("Before it ships").
- **Executed:** `python3 ~/.gemini/config/skills/adr-writer/scripts/adr_template.py docs/adrs/ADR-0006-kbui-and-cartridge-cast-layer.md` → `passed=1 failed=0` (2026-12-17).

## Links
- Canonical specification: [docs/design-language.md](../design-language.md)
- Amended by [ADR-0015](ADR-0015-play-controller.md), which adds a third shader and a second meaning for clear glass.
- Related ADRs: [ADR-0001](ADR-0001-tauri-pure-rust-in-process.md), [ADR-0003](ADR-0003-three-layer-game-agnostic-adapters.md), [ADR-0004](ADR-0004-in-process-libmgba-zero-json-media.md)
- Tracking tickets: `CRT-029`, `CRT-033`, `CRT-034`, `CRT-035`, `CRT-036`, `CRT-037`
