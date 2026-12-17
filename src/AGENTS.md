# WebView Code Review Rules (`src/`)

These rules extend the root `AGENTS.md` and `docs/review-guidelines.md` for all React 19 and TypeScript WebView changes.

**Machine-enforced in CI (do not repeat in prose):** `strict` + `noUncheckedIndexedAccess` + `verbatimModuleSyntax` (`tsconfig.json`), and `noExplicitAny`, `noNonNullAssertion` (non-test), `useExhaustiveDependencies`, `noUnusedImports`, `noDangerouslySetInnerHtml` (`biome.json`).

## Code Review Rules

- **Schema-driven, game-agnostic UI (P1):**
  - **Flag:** Hardcoded game titles, Pokémon/Gen 3 entity names, fixed field layouts, or ROM offsets in React components or hooks.
  - **Safe path:** Render, validate, and group controls purely from `EntitySchema` and `CapabilityDescriptor` returned by the runtime.
- **Single mutation authority & Tauri IPC lifecycle (P0/P1):**
  - **Flag:** Direct filesystem writes, raw ROM byte edits outside `command_invoke`, unparsed `invoke` responses (`as Foo` without boundary narrowing), `listen("studio-event")` subscriptions without unmount cleanup, `seq` deduplication, or post-registration snapshot catch-up, clearing `streamError` on snapshot reads alone, obsolete-epoch `finally` cleanup clearing newer in-flight guards, or defaulting desktop Tauri launches to preview-only fixture IDs.
  - **Safe path:** Route all mutations through typed `command_invoke` wrappers, normalize `ErrorPayload { code, message }`, refresh on contiguous state-changing events as well as `seq` gaps, guard async `finally` cleanup by connection `epoch`, trigger a coalesced refresh once async `listen()` registers, and keep desktop launches in an explicit `idle` state until a real project opens.
- **State modeling & `useEffect` hygiene (P2):**
  - **Flag:** Mirroring props or derived data into `useState` via `useEffect`, passing fresh inline `[]`/`{}` fallbacks into `useEffect` dependency arrays (causes idle render loops), modeling mutually exclusive states (`idle`/`loading`/`error`/`ready`) with overlapping boolean flags, or dumping unrelated concerns into one mega-context.
  - **Safe path:** Compute derived values during render, use module-level stable empty constants (`EMPTY_SCHEMAS`), use discriminated unions for finite states, keep feature state local, and reserve `useEffect` strictly for external Tauri/DOM subscriptions.
- **High-frequency rendering performance (P1/P2):**
  - **Flag:** Pushing 60 fps emulator frames or large hex dumps through React state or rendering thousands of DOM nodes per byte without virtualization.
  - **Safe path:** Render frames directly to `<canvas>` via refs and binary Tauri `Response`, and virtualize large tabular/hex views.
- **Keyboard-first accessibility (P1/P2):**
  - **Flag:** Click-only `div`/`span` controls, missing labels on inspector inputs, broken `Cmd+K` focus return, modal dialogs that let `Tab`/`Shift+Tab` escape to background elements, arrow-navigated lists that do not scroll active items into view, or status conveyed by color alone.
  - **Safe path:** Use semantic HTML (`button`, `input`, `label`, `dialog`), trap `Tab`/`Shift+Tab` inside open modals, restore prior focus on close, call `scrollIntoView({ block: "nearest" })` on arrow-selected items, preserve visible focus indicators, and verify keyboard navigation across all 3 workbench panes.
