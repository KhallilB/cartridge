# GBA ROM-Hacking Landscape & Hardware Limit-Pushing Research

This research doc benchmarks the 2025–2026 GBA modding ecosystem, maps the real hardware envelope of the Game Boy Advance, and defines the exact capabilities Cartridge needs to leapfrog both binary and decompilation toolchains while staying game-agnostic (`ADR-0003`) and legally clean (local modification + `.bps` patch export, zero retail ROM distribution).

## 1. Current Ecosystem Benchmark (2025–2026)

Modern Gen 3 GBA development is split into two disconnected worlds:

| Dimension | Hex Maniac Advance (HMA) | Porymap + Poryscript + `pokeemerald-expansion` | Cartridge (Unified Target) |
|---|---|---|---|
| **Target** | Compiled `.gba` binary | Git source repo (`map.json`, `.pory`, C headers) | **Both** behind one `GameAdapter` + `EntitySchema` surface |
| **Setup friction** | Zero (drop `.gba`, edit) | Medium–high (`devkitARM`, `make`, `agbcc`, `poryscript`) | Zero for `.gba`; optional locally-approved build for decomp (`ADR-0011`) |
| **Free-space & growth** | Smart auto-repointing; can fragment on heavy assets | Native linker/git — no manual repointing | Fail-closed `[free_space]` ledger + safe 32 MiB expansion (`CRT-052`, `CRT-061`); native git diffs in Track 2 |
| **Scripting** | Bytecode / XSE-style scripts | High-level `Poryscript` (`if`/`while`/`switch`, auto text wrap) | Game-agnostic `ScriptIr` + Visual Cutscene Director compiling to **either** XSE or Poryscript (`CRT-050`, `CRT-053`, `CRT-062`) |
| **Playtest loop** | External emulator launch + reboot through title screen | `make` + external emulator launch + reboot | **In-process `libmgba`** with zero-reboot state-preserving hot-reload + live WRAM/VRAM/OAM inspector (`CRT-059`, `CRT-060`) |
| **QA & verification** | Manual playtesting | Manual playtesting + C unit tests | **100× headless `libmgba` sweeps** verifying warps, dialogue overflow, VRAM/OAM budgets, softlocks, and battle balance (`CRT-063`) |
| **AI agent workflow** | None (GUI-only) | Raw file edits (fragile across JSON/C/scripts) | Declarative `authoring_reconcile` (`$ref` bundles + dry-run + structured remediation diagnostics + inline Before/After approval) |

### Key Ecosystem Takeaways
1. **Binary vs. Decomp is a false binary for the user.** Users want instant drop-in `.gba` modding *and* a seamless upgrade path to `pokeemerald-expansion` / `pokefirered` when they want custom C mechanics or total conversions — without learning two completely different tools.
2. **Every legacy tool stops at the emulator boundary.** Because HMA and Porymap don't embed an emulator, creators still waste hours rebooting through title screens, manually walking to NPCs, and guessing why a tile flickered or a warp softlocked. Cartridge's in-process `libmgba` (`ADR-0004`) is its single biggest structural advantage.
3. **Blank GBA templates are not the main product.** Users want to enhance and transform rich existing games (or full engines like `pokeemerald-expansion`). Clean-room ROMs belong in CI fixtures (`fixtures/homebrew`) and an optional 10-second demo/generic manifest path (`CRT-065`), not as a blank canvas users are forced to build from zero.

## 2. GBA Hardware Envelope & How Cartridge Pushes Every Limit Safely

All limit-pushing features below produce **100% real-hardware-compatible `.gba` ROMs** (runnable on original GBA hardware, flashcarts, and accurate emulators like mGBA):

| Hardware Subsystem | Real GBA Limit | Traditional Bottleneck | How Cartridge Pushes the Limit |
|---|---|---|---|
| **ROM Address Space** | 32 MiB (`0x0800_0000`–`0x09FF_FFFF`) | Vanilla Gen 3 ROMs are 16 MiB; tiny free-space gaps fragment quickly | **Safe 32 MiB expansion** (`CRT-061`) unlocks 16 MiB of contiguous, ledger-tracked free space with automatic pointer validation |
| **VRAM** | 96 KB (shared across BG tiles, tilemaps, OBJ tiles) | Naive tileset imports waste slots on repeated/mirrored 8×8 tiles | **Automated 8×8 tile deduplication** with H/V flip canonicalization (`CRT-061`) packs 2–3× more visual variety into the same VRAM budget |
| **Sprites & OAM** | 128 hardware sprites (1 KB OAM at `0x0700_0000`), 32 affine matrices, per-scanline sprite pixel limit | Silent sprite dropout/flicker when scenes get busy | **Live OAM/VRAM Hardware Budget HUD** (`CRT-060`) warns in real time before a scene exceeds OAM or scanline limits |
| **Color & Lighting** | 15-bit BGR555 (512 bytes BG + 512 bytes OBJ palette RAM), `BLDCNT`/`BLDALPHA` alpha blending | Hand-authoring day/night/weather/cave palettes is tedious and inconsistent | **Automated BGR555 palette quantization & lighting ramps** (`CRT-050`, `CRT-061`) generate coherent dusk/night/weather/blend palettes deterministically |
| **WRAM & CPU** | 32 KB fast IWRAM (32-bit), 256 KB EWRAM (16-bit), 16.78 MHz ARM7TDMI | Blind debugging of flags, vars, script state, and frame drops | **Live WRAM/VRAM/OAM Inspector Overlay** (`CRT-059`, `CRT-060`) exposes live flags, NPC script pointers, collision/warp overlays, and frame CPU pressure at 60 fps |
| **Audio (`m4a` / `mp2k`)** | 4 GB legacy channels + 2 DMA DirectSound PCM channels mixed in software on CPU | Audio hacking requires disconnected legacy tools (`Sappy`, `mid2agb`) and risks CPU stalls | **Layer 1 `m4a`/`mp2k` inspector & MIDI/WAV importer** (`CRT-064`) with voice-count CPU budget checks and schema-driven scene music binding |
| **Save Storage** | Flash 128 KB (or SRAM/EEPROM per header) | Save corruption across revisions | Revision-pinned save states (`CRT-012`) + persistent battery saves (`CRT-048`) + state-preserving hot-reload (`CRT-059`) |

## 3. Four "Unfair Advantage" Workflows Enabled by In-Process `libmgba` + Agents

1. **Zero-Reboot Live Hot-Reload (`CRT-059`):** Edit an NPC, cutscene, sprite, or map while standing right next to it in the docked emulator. On approval, Cartridge restores the pre-interaction save state, hot-swaps the patched ROM into `libmgba`, and lets you test immediately in <200ms without rebooting through the title screen.
2. **Live Hardware Inspector & Budget HUD (`CRT-060`):** Toggle Godot/Unity-style live overlays directly over the 60 fps emulator canvas (warp tiles, collision grid, NPC local IDs + script pointers, OAM bounding boxes) alongside live meters for OAM slots (`x/128`), VRAM tile usage, CPU frame budget, and free ROM space.
3. **Visual Scene & Cutscene Director (`CRT-062`):** Author cutscenes by placing NPC movement waypoints, camera pans, weather changes, music cues, and dialogue directly on `MapCanvas` — or ask the agent in plain English — compiling to `ScriptIr` (`CRT-050`) and playing back immediately in `libmgba`.
4. **100× Headless Playtest QA Sweeps (`CRT-063`):** Run fast headless `libmgba` batches that deterministically visit warps, interact with new NPCs, detect text-box overflow, assert flag/WRAM transitions, verify OAM/VRAM ceilings, and simulate battle balance — returning structured `AuthoringDiagnostic` reports to both humans and agents.

## 4. Ticket Coverage Matrix (`CRT-049`–`CRT-070`)

| Track | Tickets | Outcome |
|---|---|---|
| **Shared SDK & Agent Reconciliation** | `CRT-049`, `CRT-050`, `CRT-066`, `CRT-051` | Game-agnostic CRUD, `EntityRef`, `ScriptIr`, GBA 4bpp/BGR555/LZ77 `AssetSpec` codecs, and declarative `$ref` `authoring_reconcile` with self-correcting diagnostics |
| **Track 1 — Binary ROM Authoring** | `CRT-052`, `CRT-053`, `CRT-054`, `CRT-069`, `CRT-055`, `CRT-068`, `CRT-056`, `CRT-067` | Free-space allocator + repointing, Gen 3 script compiler, map NPC/warp/trigger CRUD, map tile/collision layout authoring, 4bpp sprite import, FireRed & expanded-base profiles, `SchemaInspector` CRUD/`EntityRef`, and `MapCanvas` placement + Sprite/Script drawers |
| **Track 2 — Source/Decomp Workspaces** | `CRT-057`, `CRT-058`, `CRT-070` | Sandboxed `SourceWorkspaceAdapter` (`ADR-0011`), `DecompGen3Adapter` (`pokeemerald`, `pokeemerald-expansion`, `pokefirered`), and Source Workspace onboarding + Build Approval UI |
| **Track 3 — Next-Gen GBA Studio & Limit-Pushing** | `CRT-059`, `CRT-060`, `CRT-061`, `CRT-062`, `CRT-063`, `CRT-064`, `CRT-065` | Zero-reboot hot-reload + live memory bridge, hardware inspector & budget HUD, 32 MiB expansion + tile dedup + lighting ramps, visual cutscene director, 100× headless QA sweeps, `m4a`/`mp2k` audio authoring, and generic `cartridge.workspace.toml` adapter |
