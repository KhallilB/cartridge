# Let Cartridge carry the GBA limits

**Build a planner inside Cartridge that counts every limit, makes the savings that change nothing you can see or hear, and asks you only when something real has to give.** People then say what they want to add, and Cartridge works out where it goes, what it costs and whether it is safe. This can remove most of the worry about ROM space and cartridge layout. It cannot remove every ceiling: some limits are built into the game's code or its save file, and no amount of tidying moves those. The first thing to fix is Cartridge itself. Today it treats any ROM with moved or added data as unknown and turns off full editing, so growth of any kind locks you out. The smallest useful first step is therefore narrow: **let one trainer's team grow, move it to free space, and keep full editing working afterwards**. That one slice proves the safety record, the space finder and the cost line that everything else needs.

**How sure this is.** No ROM was run for this research, and nothing here was tested on a console. Claims come from reading Cartridge's code (commit `b14fc454`), the public Emerald source, hardware documents and other tools' docs. Three labels mark weaker claims: *arithmetic* (worked out from sourced numbers), *inference* (our reasoning) and *reported* (someone else's account, not reproduced). Emerald free-space figures come from an earlier read-only byte count of a clean Emerald file.

## What people should experience

Adding content should feel like one request with one answer: "it fits", "it fits after a choice from you", or "this cannot work, and here is the closest thing that can".

Behind that, the planner does the same steps each time. It converts the new content and counts it. It checks the hard limits. It makes the savings that change nothing. If space is still short, it offers more room before touching quality. Then it finds a home for the data and puts everything into one proposal, with a reason for each change. A proposal is Cartridge's existing "review before it changes the ROM" step.

### A worked example (illustrative, not a real project)

You add a harbor town to Emerald. The limits below are real. The content and its counts are made up.

| You add | What Cartridge says | What happens |
|---|---|---|
| A 60×60 map | "Map memory: 5,550 of 10,240. Fits." *Exact* | Nothing to decide |
| 18 characters | "18 of 64 for the map. The busiest view has 13 of 16 active." First number *exact*, second *estimated* | Nothing to decide |
| A character sprite with 22 colors | "This sprite can use 15 colors. Here is the 15-color version beside yours." | Needs your choice |
| That sprite's ID | "This uses the last free character graphic ID in this game." *Exact* | Allowed, with a clear note |
| One new trainer | "Uses 1 of 9 spare trainer slots." *Exact* | Nothing to decide |
| A song with 7 sampled voices at once | "This game mixes 5 at once. Choose which to keep." | Needs your choice |

Then you try a 128×128 sea route. That needs 20,306 cells of map memory and the game has 10,240 (*arithmetic*). Emerald's loader [gives up without an error](https://github.com/pret/pokeemerald/blob/6794a61d4d2d1efdc5a8002bd0fd05ac2a06f516/src/fieldmap.c#L91) when a map is too big. So Cartridge blocks it and offers a fix: three joined maps, 128 wide and 42 or 43 tall, which need at most 8,151 cells each. You keep the full route and spend two extra map slots.

### How much to show

Show three levels. The default is a plain result and what changed. One click opens the counts and the biggest users of each budget. A third level has exact bytes and addresses, for experts and AI agents.

The strongest lesson from other tools is to tie every cost to an edit. UEFN, Fortnite's creator tool, [replaced its abstract "thermometer" with real memory units](https://dev.epicgames.com/documentation/fortnite/memory-management-in-unreal-editor-for-fortnite). One team had complained they had ["NO GRIP on what impacts our projects the most"](https://forums.unrealengine.com/t/the-memory-thermometer-is-no-longer-serving-its-purpose-in-uefn-its-time-to-retire-it/1275493). Cartridge already has revisions and proposals, so each proposal can carry its own cost line.

## What can grow, and what cannot

**Do not promise "never worry about the ceiling." Promise "Cartridge tells you before you hit one, and handles the ones it can."** The Emerald limits fall into three groups.

| Group | Content | Real limit |
|---|---|---|
| **Grows freely** once Cartridge can move data | Trainer teams (up to 6), text, scripts, maps, tilesets, wild encounter tables, songs | ROM space, plus per-item rules such as map size and 127 maps per group |
| **Grows a little, then needs a small, checked patch** | Items; probably moves up to 511 (not every use was traced); character graphics past the one spare ID | Numbers compiled into the game's code |
| **Needs an engine or save-file change** | New species beyond the existing slots, trainers past the 9 spare, more story flags and variables, bag slots, PC boxes, more than 64 characters on a map or 16 active, bigger maps, more map blocks, new mechanics | Save layout, ID sizes, working memory |

The third group is where hidden damage happens. In unmodified Emerald, a [65th character on a map overwrites story flags](https://github.com/pret/pokeemerald/blob/6794a61d4d2d1efdc5a8002bd0fd05ac2a06f516/src/overworld.c#L469). A trainer numbered 864 [shares its "defeated" flag](https://github.com/pret/pokeemerald/blob/6794a61d4d2d1efdc5a8002bd0fd05ac2a06f516/include/constants/opponents.h#L860) with the flag for having a Pokémon. Neither shows an error. Both land in the player's save.

**ROM space is the easy part.** The largest file a mod should target is 32 MiB, exactly 33,554,432 bytes. One real hack [went over by 1,131 bytes and stopped loading](https://github.com/mgba-emu/mgba/issues/2093) in mGBA on 3DS. Clean Emerald is 16 MiB with 1,847,452 free bytes (1.76 MiB) at the end. Growing the file adds 16 MiB, for about 17.8 MiB of straightforward room (*arithmetic*). Another 1.58 MiB sits in gaps in the middle. Leave those alone until each game profile proves nothing uses them.

**Squeezing existing data is not a big source of space.** Better packing in the game's own format saved only 1.3% of Emerald's compressed graphics in the earlier measurement. Merging repeated tiles and repacking them would cut Emerald's stored tilesets by at most 30%, about 105 KB, which is under 1% of the ROM. Its value is freeing tile slots in video memory. The big compression win, [about 25% smaller than the original format](https://github.com/rh-hideout/pokeemerald-expansion/pull/5627), needs new code inside the game.

**A source build is the honest answer for the third group.** That means editing the game's reconstructed source code and compiling it. It removes the pointer and free-space work, but [still stops at 32 MiB](https://github.com/rh-hideout/pokeemerald-expansion/blob/master/ld_script_modern.ld). pokeemerald-expansion, the popular source base, already [fills about 80% of that](https://github.com/rh-hideout/pokeemerald-expansion/pull/10783). It also keeps the [64-character and 16-active limits](https://github.com/rh-hideout/pokeemerald-expansion/blob/7d5c5cbbeff5059e42638d420d98f2463336fbbf/include/constants/global.h#L121) and the [map-size limit](https://github.com/rh-hideout/pokeemerald-expansion/blob/7d5c5cbbeff5059e42638d420d98f2463336fbbf/include/fieldmap.h#L8). Suggest it when someone needs new behavior, not merely more room. Cartridge cannot turn an existing binary hack into source automatically.

## What Cartridge does alone, what it asks, and what it refuses

**"Automatic" means "no extra question", not "no approval".** Every change still goes through one proposal that a person approves. AI agents already cannot commit (`src-tauri/src/runtime/registry.rs:185-194`), and that should stay.

| Class | Examples | Rule |
|---|---|---|
| **Automatic** | Reusing identical data, merging identical or mirrored tiles, tighter packing in the same format, placing data in known free space | Only when the decoded result is identical. Listed in the proposal in plain words |
| **Automatic within a policy you set once** | Growing the ROM to 32 MiB | Flagged in the proposal, because it affects some cartridges and patch formats |
| **Ask first, with before and after** | Fewer colors, merging similar tiles, lower sound quality, fewer animation frames or voices, engine patches, anything that breaks old saves | Never applied without a specific yes |
| **Never suggested as a saving** | Removing a character, map or song | Only if you ask for it |
| **Blocked** | Over 32 MiB, oversized maps, a 65th character, out-of-range trainers, flags or variables, overlapping data, moving data when a pointer to it is not known for certain | No override in the normal flow. Show the closest version that works |

This split follows proven tools. Butano, a GBA game library, [merges repeated and mirrored tiles by default but makes color reduction a separate choice](https://gvaliente.github.io/butano/import.html).

Tile merging needs one guard. Tiles that animate or get swapped during play must be left out, even if they look identical at rest. The merge also changes map-block data, so both must change in one step.

### Priorities in three words, not sliders

Let people mark content as **Must keep**, **Prefer full quality** (the default) or **May be simplified**. Cartridge uses up the third group's flexibility before it touches the second, and never degrades the first. You can add a floor, such as "at least 12 colors". Cartridge can guess starting marks, for example keeping the player sprite and title screen high, but it must label them "assumed". If everything is "Must keep" and it still does not fit, it says so and stops. An AI agent must not change priorities to make its own proposal fit.

These three levels are a design proposal; no users have tried them. For the matching logic, a simple repeatable method is enough to start. In a synthetic benchmark, with made-up data and only whole-project budgets, it came within 2% of the best possible answer on sets of 30 to 2,000 items. On tiny, tight sets the worst case was 14% off, so those need an exact search. Fitting colors into shared palettes is a different, [provably hard problem](https://arxiv.org/abs/1605.00558v3), so say "no arrangement found" unless impossibility is actually proven.

## Every number says how it is known

| Label | Meaning | Example wording |
|---|---|---|
| **Exact** | Counted from the bytes that will ship | "18 of 64 characters" |
| **Estimated** | Worked out from a model; shown as a range | "38–44 KB before packing" |
| **Measured** | Seen in the emulator, in a named test and revision | "Highest seen: 41 of 64 sprites, harbor walk, revision 31" |
| **Not checked** | No evidence yet | "Real hardware: not checked" |

A measured peak is only the highest value seen, never the maximum possible. When an edit touches that scene, the label returns to "Not checked". One green tick must never cover budgets that nobody checked.

**Passing in the emulator is not proof for a real Game Boy Advance.** Cartridge uses mGBA 0.10.5, which is a good emulator with known gaps:

- **It can draw sprites that hardware drops.** A [reported test case](https://github.com/mgba-emu/mgba/issues/3081) shows an extra sprite in 0.10.2 (*reported*), and the fix is listed for 0.11.0, which was unreleased when checked. The pinned 0.10.5 code still draws the sprite that crosses the limit in full (`third_party/mgba/src/gba/renderers/video-software.c:990-1006`).
- **It can hide a crash.** For modified Pokémon ROMs it switches on a compatibility mode (`third_party/mgba/src/gba/overrides.c:421-428`). That mode tolerates broken compressed data which mGBA's own message says may crash hardware. Cartridge does not turn it off today. Validation runs should.
- **It assumes the right save chip.** It gives those ROMs a 128 KB save and a clock, so a working save there says little about a given flash cartridge.
- **Its timing is close, not exact.** Its author describes it as [cycle-count accurate, not cycle accurate](https://mgba.io/2017/04/30/emulation-accuracy/).

So Cartridge should calculate the sprite-per-line limit itself, using the stricter published model. Only a person running the ROM on a device should set "checked on hardware".

## Where Cartridge stands today

| Status | What |
|---|---|
| **Built** | Read and edit existing trainers and team slots; view maps; proposals, revisions and undo; the emulator with work-memory reads; scripted test runs; the shared error format from CRT-049 (`src-tauri/src/sdk/game.rs:129-139`), not yet used outside the SDK |
| **Draft tickets only** | Free-space finder (052), graphics encoders (066), sprite import (055), character and warp editing (054), map resizing (069), 32 MiB growth and tile merging (061), audio import (064), video-memory snapshot (071), live budget display (060), test sweeps (063), source builds (057, 058) |
| **No ticket at all** | The provenance fix below; one shared budget model; a lasting record of moved data; the priority rules; save-space, working-memory and sprite-per-line budgets; true processor load; cost lines on proposals; cleanup of old 32 MiB copies |

`docs/gba-landscape-and-limit-pushing-research.md` describes several drafts as if they exist. It also claims "100% real-hardware-compatible" output and "2–3×" tile savings with no evidence. The Emerald count does not support the second claim: 26,471 stored tiles reduce to 14,597, about 1.8×, and most of that is blank tiles.

### The first blocker: Cartridge distrusts its own moves

Cartridge runs a **provenance check**: it compares your current ROM with the original to confirm it still understands the layout. The check needs the exact original file size (`src-tauri/src/adapters/gen3_engine.rs:209-215`). It rejects any trainer team that moved or grew (`gen3_engine.rs:1074-1076`), and any map whose pointers, size or character count changed (`src-tauri/src/adapters/gen3/events.rs:65-177`). A pointer is a stored address that says where some data lives. A ROM that fails drops to "Layer 1", which has no trainer or map editing.

The rule is sound, because it stops Cartridge guessing about unknown hacks. The problem is that it cannot tell a stranger's change from its own. Tickets 052, 053, 054, 055, 061, 064 and 069 could each produce a valid change that then locks the project. No ticket covers this.

**The fix is a layout record, not a looser check.** Each time Cartridge moves or adds data, it saves what moved, from where, to where, how big it is and which pointers changed. The new rule becomes: the ROM must match the original *except* for moves in the record, and each recorded move must check out byte for byte.

- Only Cartridge's single writer can create a record, in the same save as the revision. Raw byte patches cannot supply one.
- Each revision keeps its own record, so undo and checkpoints restore the right one.
- Added space must be either recorded or still blank.
- A ROM from another tool has no record, so it stays in Layer 1 as it does today.

This changes a top-priority safety rule in `src-tauri/AGENTS.md:12-14` and `docs/review-guidelines.md:41`, so it needs a written decision and both files updated.

## Build order

**Start with step 1, and do not begin the optimizer until step 3 works.** Nothing can grow yet, so an optimizer would have nothing to optimize.

| Step | Deliver | Depends on | Proof it works |
|---|---|---|---|
| **0. Decide** | Decision records A and B below; settle ADR-0010, which is still only proposed; fix the tickets below | None | Owner approval |
| **1. Grow one trainer team** | Layout record; free-space finder; Emerald's end-of-ROM space declared; one cost line on the proposal | 052 (its own dependencies are done), plus **new tickets** for the record and the Emerald ranges | Team grows, ROM keeps full editing, a second edit works, undo works. The same change *without* a record is still rejected. A tampered record is rejected |
| **2. Shared budget report** | One model for all countable limits, used by people and agents; cost and biggest users on every proposal | Step 1; **new ticket** | Tests just below, at and just above each limit. Raw patches cannot slip past the blocks |
| **3. Grow maps and the ROM** | Map resizing, then 32 MiB growth, then characters and warps | 069, the growth half of 061, then 054 (after 050, 066, 051, 053) | Oversized maps and a 65th character are refused. Exact file size checked. Grown ROM keeps full editing |
| **4. Import art and sound, with safe savings** | Encoders, sprite import, tile merging, audio | 066, 055, the merging half of 061, 064; decision record C | Every sprite frame and map block decodes to identical pixels before and after |
| **5. Measure in play** | Video-memory and sprite readings, live display, sweeps | The snapshot half of 071, then 060 and 063 | Test ROMs with known counts; our sprite-line result compared with a stricter emulator |
| **6. Priorities and trade-offs** | The three priority words, before-and-after choices | Steps 2, 4 and 5 | Same input gives the same plan; results compared with an exact solver; real users try it |
| **7. Source-build path** | Guided move for engine-level needs | 057, 058, ADR-0011 | A sample source project builds and loads |

Trainer teams are the best first slice because Cartridge already edits them and knows the one pointer involved. It already refuses growth with "cannot grow … without repointing" (`gen3_engine.rs:603-611`). The added data is tiny: going from 4 to 6 Pokémon with custom moves makes a 96-byte block. Each new slot must be filled with a valid Pokémon before approval. The snapshot half of 071 can run alongside steps 1 to 3.

### Ticket mistakes to fix first

| Ticket | Problem | Change |
|---|---|---|
| 069:49 | Allows maps up to 128×128, which Emerald cannot load | Use (width + 15) × (height + 14) ≤ 10,240, from the profile |
| 060:20, 28 | Shows sprites out of 128 and warns at 112. Emerald's sprite system [stops at 64](https://github.com/pret/pokeemerald/blob/6794a61d4d2d1efdc5a8002bd0fd05ac2a06f516/src/sprite.c) in normal play, so the warning would not fire | Use the active scene's limit. The slot machine is a known exception at 128 |
| 060 | Shows free ROM space without depending on 052 | Add the dependency |
| 063:51 | Reports over-budget sprites with no engine limit defined | Take limits from the shared model |
| 064:48 | Defaults to 8 sampled voices; [Emerald sets 5](https://github.com/pret/pokeemerald/blob/6794a61d4d2d1efdc5a8002bd0fd05ac2a06f516/src/m4a.c) | Read it from the profile |
| 054:50 | Checks 64 characters per map but not 16 active. Allows local IDs 1–255, though [127 and 255 are reserved, and 236–240 are used by Berry Blender](https://github.com/pret/pokeemerald/blob/6794a61d4d2d1efdc5a8002bd0fd05ac2a06f516/include/constants/event_objects.h#L302) | Add the active check and reserve those IDs |
| 052:19 vs 052:48 | One line allows any blank-looking run as free space; another allows declared ranges only | Keep declared ranges only |
| 052, 068 | Only FireRed gets declared free space, so Emerald would always fail | Add Emerald's ranges in step 1 |
| 061 | Bundles growth, tile merging and lighting; growth waits on encoders it does not need. Fill byte is also inconsistent (:19 vs :53) | Split it; use 0xFF |
| 071:47, 53 | State-keeping reload conflicts with ADR-0004:22 and :30. "Frame step duration" measures your computer, not the GBA. Counting non-blank tiles is not video memory in use | Split off the snapshot; rename or drop those readings |

One trap sits in the current profile too. It lists 16 palettes per map view, which is right for decoding. The game loads only [13 for maps](https://github.com/pret/pokeemerald/blob/6794a61d4d2d1efdc5a8002bd0fd05ac2a06f516/include/fieldmap.h#L4), so the budget must use 13.

### New decision records

- **ADR A, layout record:** what makes a changed ROM trusted. Needed before step 1.
- **ADR B, limits in game profiles:** how each game declares its limits and free space, with a source for each. Needed before step 1, because profiles reject unknown fields (`gen3_engine.rs:31-40`).
- **ADR C, consent rules:** what is automatic, asked or blocked. Needed before step 4.

The research notes suggested two records. Three fits the repo rule of one decision per record (`docs/adrs/README.md:17`).

### Notes for engineers

- Put hardware limits in the Layer 1 platform code and game limits in the profile. Keep the ledger and the gate in `src-tauri/src/runtime/`. The gate must sit in the writer, because `changes_propose` accepts raw bytes without any adapter check (`registry.rs:275-334`).
- Extend `AuthoringDiagnostic` with numeric used, limit, unit, scope and basis fields, plus typed fixes. Report all failures at once.
- `apply_patches` cannot lengthen a ROM (`writer.rs:1065-1087`). Growth should follow the existing `ReplaceRom` path, extended so it can carry a record.
- Proposals expire after 300 seconds (`writer.rs:168`). That is tight for long plans, and over-budget work in progress has nowhere to live. Decide on a draft store before step 6.
- New capability names must ship in Rust and TypeScript together, because the UI rejects unknown ones (`src/ipc/contracts.ts:40-48`).
- Each commit stores a full ROM copy with no cleanup yet (ADR-0002:24-25). Growing to 32 MiB doubles that cost.
- Export BPS or UPS patches, not IPS. [IPS uses 3-byte offsets](https://github.com/marcrobledo/RomPatcher.js/blob/master/rom-patcher-js/modules/RomPatcher.format.ips.js), so it cannot reach past 16 MB.

## What could still be wrong

| Risk or unproven point | Status | What would settle it, or change the plan |
|---|---|---|
| The layout record is enough to trust a moved ROM | Inference | Step 1's tampering tests. If they fail, keep growth to source builds |
| The end of Emerald's ROM is safe to use | Byte count of one clean file; not run | A grown ROM played through by you, then on a device |
| Adding fields at the very end of a save block keeps old saves working | Inference from the save code | A real old save loaded in a changed build |
| Editing a map where a player saved can mix old and new characters | Inference from the load code | Save there, update the ROM, continue. Until then, warn |
| A simple planner copes with many linked maps | Benchmark did not cover this | Real projects. If it often fails, trial a solver with a step limit |
| Processor load can be shown | Not available in the current build | A separate spike. Until then, show "Not checked" |
| Which limit people hit first | Likely order only; no survey found | Usage from real projects |
| Three priority words are enough | Untested | User trials. If people want finer control, add weights inside a group |

Two choices would also reorder this plan. If most of your users want new species, mechanics or bigger saves, move step 7 forward, because binary editing will not get them there. If your users mainly play on physical cartridges, get a hardware test routine in place before step 3, and offer a "keep the last 512 KiB free" option. Some [save patches for reproduction cartridges](https://github.com/metroid-maniac/gba-auto-batteryless-patcher/blob/main/patcher.c) need that space.

## Conclusion

The knowledge to budget a mod is mostly available and countable. What is missing is trust: Cartridge needs a way to recognize its own work before it can do more of it. That makes the layout record more valuable than any compression trick.

**The decision for you is whether to approve ADR A and the trainer-team slice as the next piece of work.** If yes, fix the draft tickets in the same pass, before anyone builds to the wrong limits.
