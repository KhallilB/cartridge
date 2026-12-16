# WebView Code Review Rules (`src/`)

These rules extend the root `AGENTS.md` and `docs/review-guidelines.md` for all React 19 and TypeScript WebView changes.

## Code Review Rules

- **Schema-driven, game-agnostic UI (P1):**
  - **Flag:** Hardcoded game titles, Pokémon/Gen 3 entity names, fixed field layouts, or ROM offsets in React components or hooks.
  - **Safe path:** Render, validate, and group controls purely from `EntitySchema` and `CapabilityDescriptor` returned by the runtime.
- **No direct mutation or broad privileges (P0):**
  - **Flag:** WebView code attempting direct filesystem writes, raw ROM byte edits outside runtime commands, or widening Tauri capability permissions beyond least privilege.
  - **Safe path:** Submit typed edit intents to `src-tauri/src/runtime/` commands and display runtime-confirmed state.
- **State modeling & `useEffect` hygiene (P2):**
  - **Flag:** Mirroring props or derived data into `useState` via `useEffect`, or modeling mutually exclusive states (`idle`/`loading`/`error`/`ready`) with overlapping boolean flags.
  - **Safe path:** Compute derived values during render, use discriminated unions for state machines, and reserve `useEffect` for external subscriptions/IPC lifecycle.
- **High-frequency rendering performance (P1/P2):**
  - **Flag:** Pushing 60 fps emulator frames or large hex dumps through React state or rendering thousands of DOM nodes per byte without virtualization.
  - **Safe path:** Render frames directly to `<canvas>` via refs/binary transport and virtualize large tabular/hex views.
- **Boundary type safety (P2):**
  - **Flag:** `any` types or unchecked `as` casts on Tauri IPC responses.
  - **Safe path:** Validate or narrow IPC payloads at the boundary into explicit TypeScript interfaces matching the Rust wire types.
