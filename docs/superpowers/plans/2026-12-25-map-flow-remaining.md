# Map Flow: The Remaining Work

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan step by step. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Finish the map flow: see people on a map, change and move them by hand, and do the same by pointing and asking in the chat.

**This plan replaces Tasks 7 to 18** of [the first plan](2026-12-22-map-flow.md). Tasks 1 to 6 there are built. Its Global Constraints still hold and aren't repeated here. The [design](../specs/2026-12-22-map-flow-design.md) stays the authority on what people see, and [ADR-0017](../../adrs/ADR-0017-adapters-describe-maps-and-map-people-are-editable.md) on formats and tools.

**Why a second plan:** the first was written before the map list, the outcomes card and Follow agent took their present shape. Read against the code of 2026-12-25 (`main` at `eb2e5c5`, plus the four finished pull requests in section 1), it has 24 mismatches. Ten would have shipped a bug. Section 2 lists them all with what this plan does about each.

**Contents:** 1 Where things stand · 2 What didn't line up · 3 Decisions · 4 Order · 5 Shared parts · 6 The work · 7 Every promise and where it is kept · 8 Checks · 9 Risks · 10 Other documents to change

---

## 1. Where things stand

| Part | Ticket | State |
| --- | --- | --- |
| Decision, `map_look`, names, marks, sprites, editable people, notes and sharing | CRT-096 to 099, 112 to 114 | In `main` |
| Show where a changed person ends up | CRT-120 | In `main` |
| Map chooser, list, names, shared pick, one view per version, doors | CRT-100 | In `main` |
| One camera, sprites, sight lines, editor, drag, full window, Follow change (Steps 7a–10b) | CRT-101 to 104 | Built and tested; manual desktop width check (CRT-101 AC-004) and release-build frame measurement (CRT-104 AC-004) pending |
| Replace a suggestion, shared adjustments, agent look/outlines, map review, kept edits (Steps 11–14) | CRT-105, CRT-107.01, CRT-106 to 108 | Built and tested |
| Chat chip, unsaved changes, starters, pointing, areas, Ask about this (Steps 15a–16b) | CRT-109, CRT-110 | Built and tested |
| Outside agents `workspace_get` map state, agent guidance, clean-room eval tasks (Step 17) | CRT-111 (AC-001 to AC-003) | Built and tested |
| Manual real-game check in the desktop app (Step 18) | CRT-111 (AC-004, AC-005) | Pending Khallil's real-game check |

**What works today:** you choose a map by name, pan and zoom with one camera, see sprites and sight lines, edit and drag people beside the map or in full window, see where the agent looks and what it suggests, review and adjust suggestions on the map without losing your own changes, point at people/squares/areas for the chat or outside agents, and outside agents receive the open map, pick, points, and guidance.

**What remains:** Khallil's manual desktop checks on a real game (Step 18, plus CRT-101 AC-004 and CRT-104 AC-004 release-build frame times).

---

## 2. What didn't line up

Checked by reading the code. "First plan" means its Tasks 7 to 18.

### Would have shipped a bug

| # | First plan | What the code does | This plan |
| --- | --- | --- | --- |
| 1 | Your adjustments are copied "when a send succeeds", to tell later whether you changed the old suggestion after asking | `sendMessage` finishes when the agent's whole turn ends, not when the message leaves. A change made while the agent works would count as made before, and the newer suggestion would silently replace it | Copy them when Send is pressed. Put the old copy back if the send fails (step 14) |
| 2 | An adjustment is a list of record edits | A card also stores "put this back to what the game has", as an empty value. A list can't say that, so an undone value would come back | Store the card's own form (13a) |
| 3 | While reviewing on the map, the chat card and Records fold to one line without Approve | The map panel can be closed or switched away. The suggestion could then be approved nowhere | A review ends when the map panel is no longer showing. Your adjustments stay (13b) |
| 4 | The editor takes the list's place once someone is picked | The finished list picks as the arrow keys move. The first press would remove the list being used | Arrows only move along the list. Enter or a click picks (8b) |
| 5 | Arrow keys move the picked person | On the map, arrow keys now step from mark to mark | Tab steps between marks from 7b on, which frees the arrows for moving in 9a |
| 6 | A double click on empty ground fills the window | The first click of the two clears the pick, so the window would fill with nobody picked. With unsaved changes it would also ask a question | A click on empty ground does nothing. Escape or "On this map" clears the pick (7a) |
| 7 | Every waiting suggestion is outlined | Your own Save is stored as a waiting suggestion for a moment. An agent-style outline would flash at each save | Leave out the ones you staged yourself (12b) |
| 8 | Follow agent opens the map for a person on it | The app store changes the open record as soon as the agent's focus arrives, before anything can tell that the record is on a map | First find where the record is, then open the map or Records, not both (12a) |
| 9 | Saving offers "Load this version" in the save message | Messages disappear after two seconds | The offer stays in the editor's footer until used or out of date (8b) |
| 10 | F fills the window | Shortcuts here all use Cmd or Ctrl. A plain F could be a key in the game | F does nothing in the game, a text box, a list or a dialog, and only works while the map is showing (10a) |

### Would have cost time or been built twice

| # | First plan | What the code does | This plan |
| --- | --- | --- | --- |
| 11 | The map editor gets its own review with Approve | `ProposalCard` already owns expiry, waiting for After, approving with edits and keyboard focus | The review shows that same card in the editor's place (13b) |
| 12 | Uses `trackUnsaved` and an `unsavedEdits` flag | Neither exists. `useUnsavedEdits` knows two places, the record and the chat | Add the map as a third place (8a) |
| 13 | Saving goes through `SchemaInspector`'s path | That path saves one record | Share the card's path, which already saves one or several (8a) |
| 14 | Before and After are simply reread for a new version | `usePreview` goes back to loading for each new version, so the editor would blink out | Keep the last answer on screen until the new one is in, as Records does (8a) |
| 15 | A quiet ring marks what the agent "is reading" | The start of a tool call doesn't say which record. Only the finished call does, and only for the built-in agent | Ring what it last read or looked at, until the turn ends (12a) |
| 16 | A card folds after three people | It folds after three records, and a trainer on a map is two | Group records into people first (13c) |
| 17 | Sprites are kept by number | Pictures belong to a named set, and `usePictures` already loads and keeps them | Use `usePictures` per set (7b) |
| 18 | A mark without a record is known by its kind and square | Two doors on one square can lead apart, so the key now holds the name and target too | Always call `markKey` |
| 19 | The camera lives only in the stage | The map closes whenever its tab is left, which would lose your view | Remember where the camera came to rest (7a) |
| 20 | Unsaved values are shown to you as `trainer_class=12` | Other attachments show words, with ids hidden in brackets | Words outside the brackets, exact values inside (15b) |

### Out of date

| # | First plan or design | Now |
| --- | --- | --- |
| 21 | "Nothing in the app listens to `ui_navigate`" | The app follows it. It must obey the same rules as `agent_focus` on the map (12a) |
| 22 | Add `map_look` and `change_preview` to the chat's wording | Already there |
| 23 | Replacing suggestions waits for full window (CRT-105 depends on CRT-104) | It doesn't touch the map. It can start now |
| 24 | Tasks 7 to 18 in 11 tickets, about 3,300 lines | Task 6 was estimated at 400 lines and came to 636. The remaining work is mostly the same kind, so plan for about 6,000 lines in 20 pull requests |

---

## 3. Decisions

The design didn't settle these. Khallil approved all eight on 2026-12-25.

| | Decision | Why, and what else was possible |
| --- | --- | --- |
| **A** | **Escape goes back one step at a time:** drag, pointing, review, full window, pick, panel | The design fixes only drag, then full window. Clearing the pick comes after leaving full window, so the design's order holds |
| **B** | **The editor has "Open record"** | Script address, linked record number and event count left the map with the new list. The person's own record still has the script address and the rest. Putting raw values back beside the map would undo what the design asked for |
| **C** | **A suggestion that changes only a trainer stays an ordinary card**, with no picture and no "Show on map" | Such a suggestion doesn't say who on which map it is about. Searching every map for the trainer would be slow, and could find several people |
| **D** | **"Follow change" with nothing changed fits the picked person and their sight line.** With nobody picked, it is off | The alternative is a button that does nothing |
| **E** | **"Load this version" leaves full window** | The game is behind the map there, so you wouldn't see it start |
| **F** | **While you review a suggestion, the agent can't switch your map** | The design lists unsaved changes, dragging and pointing. A review is the same kind of moment |
| **G** | **Full window covers the chat, map and game area.** The top bar and the narrow tool rail stay | The rail is the way out for someone who doesn't know F. Compare with the prototype before building 10a |
| **H** | **A half-typed number that can't be read isn't carried from the card to the map** | It isn't a value yet. The card keeps it and shows it again when the review closes |

---

## 4. Order

The table's **Needs** column says what must be in first. Everything by hand also needs the four finished pull requests.

- **Start now, side by side:** 11 and 13a. Both start from `main` and touch no map file. 13a also fixes something people can hit today: adjust a suggestion in Records, leave that record, and after a warning the adjustment is gone. The chat never knew about it either.
- **Hold step 11's pull request until step 14 is ready**, then merge them one after the other. Khallil decided this on 2026-12-25. Once 11 is in, any connected agent can replace a suggestion you have adjusted, and only 14 offers your changes back. Nothing before 14 needs 11.
- **The longest chain** is 7a to 14, thirteen pull requests, and then 17. Finish 7a to 10b first. That is the whole by-hand half, and it is useful alone.
- **15a to 16b** can go beside 12 to 14 once 9a is in. Two builders at most: `mapStore.ts`, `MapStage.tsx` and `App.tsx` are touched by nearly every step.

| Step | Pull request | Ticket | Needs | Lines |
| --- | --- | --- | --- | --- |
| 11 | A newer suggestion can replace a waiting one | CRT-105 | nothing | 240 |
| 13a | A suggestion keeps your changes when its card closes | new | nothing | 200 |
| 7a | One camera, with pan and zoom | CRT-101, part 1 | CRT-100 | 350 |
| 7b | Sprites, sight lines and Tab | CRT-101, part 2 | 7a | 300 |
| 8a | Edit and save beside the map | CRT-102, part 1 | 7b | 380 |
| 8b | The way in and out of the editor | CRT-102, part 2 | 8a | 250 |
| 9a | Drag and arrow keys | CRT-103, part 1 | 8b | 300 |
| 9b | Ghost, path, and Now and After | CRT-103, part 2 | 9a | 250 |
| 10a | Full window | CRT-104, part 1 | 9b | 350 |
| 10b | Follow change, and the finishing movement | CRT-104, part 2 | 10a | 300 |
| 12a | See where the agent looks | CRT-106, part 1 | 10b | 350 |
| 12b | See what it suggests | CRT-106, part 2 | 12a, 13a | 250 |
| 13b | Review on the map | CRT-107, part 1 | 12b | 380 |
| 13c | Several people, and the card's picture | CRT-107, part 2 | 13b | 300 |
| 14 | Nothing of yours is lost | CRT-108 | 11 (held for this), 13c | 250 |
| 15a | The chat knows who is picked | CRT-109, part 1 | 9a | 380 |
| 15b | It knows your changes, and offers starters | CRT-109, part 2 | 13a, 15a | 250 |
| 16a | Point at people and squares | CRT-110, part 1 | 15a | 380 |
| 16b | Areas, keyboard and Ask about this | CRT-110, part 2 | 16a | 300 |
| 17, 18 | Outside agents, guidance and the real game | CRT-111 | 11, 14, 15b, 16b | 200 |

Lines are added production lines, and guesses. Count at the first commit and again before review. A step heading past 400 is split at a commit that works alone. Part tickets follow the pattern of CRT-115.01.

---

## 5. Shared parts

### Who holds what

| Holder | Holds | Lives until |
| --- | --- | --- |
| `src/map/mapStore.ts` | Open map, pick, camera at rest, your unsaved changes, drag, full window, the agent's look, the open review, points | The project closes |
| `src/approvals/adjustments.ts` (new) | What you changed in each suggestion | The project closes |
| `src/chat/draft.ts` (new) | The message being written | The project closes |
| `src/state/studioStore.ts` | The record open in Records, and events | As today |
| `MapStage` | Moving values: camera, sprites, drag position | The map panel closes |

Adjustments stay out of `mapStore` because a game without maps has suggestions too. The pick stays apart from the record open in Records: two different things you are looking at.

### `MapState` when finished

Each step adds only the fields it uses.

```ts
export interface MapState {
  readonly mapId: string | null;
  readonly pick: Pick | null;                       // only you change this
  readonly follow: "whole" | "change" | "free";     // 7a
  readonly camera: Camera | null;                   // 7a: where it last came to rest
  readonly draft: readonly RecordEdit[];            // 8a: your unsaved changes
  readonly drag: { readonly key: string; readonly from: Square; readonly to: Square } | null; // 9a
  readonly showing: "now" | "after";                // 9b
  readonly full: boolean;                           // 10a
  readonly agentLook: AgentLook | null;             // 12a
  readonly agentPaused: boolean;                    // 12a
  readonly review: { readonly proposalId: string; readonly person: string | null } | null; // 13b
  readonly newer: { readonly oldId: string; readonly newId: string } | null;               // 14
  readonly points: readonly MapPoint[];             // 16a
  readonly pointing: boolean;                       // 16a
}
```

- `openMap` clears `pick`, keeps `draft` and `review`, and sets `follow` to `"whole"`.
- `pick` holds a key, not a person. The key stays when a new version no longer has that person, so the pick can return. Anything that acts on a pick looks up the mark first.
- `scale` and its limits go in 7a.

### Escape

One pure function in `mapStore.ts`, `escapeStep(state): MapAction | null`, returns the first that applies:

1. A person or an area is being dragged: cancel it.
2. Pointing: stop.
3. A review is open: close it.
4. Full window: leave it.
5. Someone is picked: clear the pick, asking first if they have unsaved changes.

If it returns null, the panel closes, as today. Popups, dialogs and the running game take Escape before any of this. Each step adds its own line and test.

### When the agent may move your screen

`mapBusy(state)` is true with unsaved changes, a drag, pointing or an open review. `canFollow` in `App.tsx` gains `&& !mapBusy(...)`, and so covers both `agent_focus` and `ui_navigate`. The rest of `canFollow` stays: no unsaved changes in Records, no keyboard in the panel. Narrow windows still never open a panel by themselves.

### Two ways to lose changes

`useUnsavedEdits` gains the place `"map"`.

- Picking someone else, clearing the pick or closing the project asks about unsaved changes on the map.
- A new version doesn't. The map's draft survives it, so nothing would be lost (`rebaseEdits`, step 8a).
- Saving on the map still asks if Records holds unsaved changes, as those don't survive.
- After 13a, a suggestion's adjustments are lost only when the project closes or a new version makes the suggestion out of date. Leaving a record no longer asks about them.

---

## 6. The work

Every step: write the named tests, see each fail for the right reason, write the smallest code that passes, run the checks in section 8, commit. One builder, then a separate reviewer who gets the code and not the builder's conclusions.

### Step 11: A newer suggestion can replace a waiting one

CRT-105. From `main`. Build it now, but hold its pull request until step 14.

**Files:** `src-tauri/src/persistence/store.rs`, `src-tauri/src/runtime/{writer,entities,workspace}.rs` and tests; `src/approvals/model.ts`, `src/chat/ChatProposalCard.tsx` and tests.

**Produces:**

```rust
pub struct NewProposal { /* … */ pub replaces: Option<String> }    // ProposalDraft too
```
```ts
/** The newer suggestion that took this one's place. */
export function replacedBy(proposal: ProposalSummary): string | null;
```

**How:**
- `entity_propose` and `entity_batch_propose` take an optional `replaces`. No other command does.
- Do it inside the transaction of `propose_or_get`, after the `request_id` check. The old one becomes `rejected` with the reason `replaced_by:<new id>`. No migration.
- The version rule runs before that transaction and must stay there. If it refuses, the old suggestion is untouched.
- A repeat with the same `request_id` gets the first answer. If the repeat names a different `replaces`, refuse it like any reused `request_id`.
- Publish `proposal.created`, then `proposal.rejected`. Both come after the commit, so the app's next read has both.
- The writer runs one operation at a time, so two replacements can't interleave. The second finds the old one rejected and is refused. The same goes for approving during a replacement. Prove both with a test.
- The old one may be expired, or made for an older version. The new one must be for the latest.
- `proposal_get`'s description says what a `replaced_by:` reason means. Today it explains only "Approved with edits".
- The app's own "Approve with edits" doesn't use `replaces`. It saves first and settles the original after, so a failed save leaves the original waiting. Keep that.

**Tests:**

```rust
async fn replacing_rejects_the_old_and_names_the_new_in_one_step()
async fn an_invalid_replacement_leaves_the_old_one_waiting()        // bad edit, and a refused version rule
async fn a_saved_rejected_or_unknown_suggestion_cannot_be_replaced() // nothing is created
async fn a_suggestion_in_another_project_cannot_be_replaced()
async fn an_expired_suggestion_can_be_replaced()
async fn retrying_a_replacement_returns_the_first_answer()          // no second event
async fn a_reused_request_id_with_another_replaces_is_refused()
async fn only_the_first_of_two_replacements_wins()
async fn a_replaced_suggestion_cannot_be_approved()
async fn replacing_announces_the_new_one_then_the_old()
```
```ts
it("says Replaced by a newer suggestion, with no buttons")
it("does not take a person's own reason for a replacement")         // the id must name a known suggestion
```

- [ ] Commit `feat(suggestions): let a newer one take over`

### Step 13a: A suggestion keeps your changes when its card closes

New ticket. From `main`.

**Files:** create `src/approvals/adjustments.ts`; modify `useSuggestedRecords.ts`, `ProposalCard.tsx`, `ProposalReviewBar.tsx`, `src/chat/ChatProposalCard.tsx`, `src/inspector/useUnsavedEdits.ts`, `src/App.tsx`.

**Produces:**

```ts
/** By record, then field. Null puts a value back to what the game has. */
export type Adjustments = Readonly<Record<string, Readonly<Record<string, FieldValue | null>>>>;
export interface AdjustmentStore {
  get(proposalId: string): Adjustments;
  set(proposalId: string, change: (old: Adjustments) => Adjustments): void;
  subscribe(listener: () => void): () => void;
}
export function createAdjustmentStore(): AdjustmentStore; // one per project, owned by App
```

**How:**
- Move `ownChanges` out of `useSuggestedRecords` unchanged. The chat card and Records then show one set of changes for one suggestion. Today they hold two.
- `rawErrors` stays in the card: it belongs to text in a box, not to a value (decision H).
- Report unsaved adjustments once, from the owner. Remove the reports from each card, or the question would name the same suggestion twice. Approving a suggestion must still not ask about its own changes, from either card.

**Tests:**

```ts
it("keeps your changes when the card closes and opens again")
it("shows the same changes in the chat and in Records")
it("remembers a value you put back to what the game has")
it("does not ask about a suggestion when you leave a record")
it("asks before a new version makes an adjusted suggestion out of date")
it("starts empty for another project")
```

- [ ] Commit `feat(suggestions): keep your changes when a card closes`

### Step 7a: One camera, with pan and zoom

CRT-101, part 1. After CRT-100.

**Files:** create `src/map/{camera.ts,paint.ts,MapStage.tsx}`; delete `MapCanvas.tsx`; modify `mapStore.ts`, `MapViewer.tsx`, `map.css`.

**Produces:**

```ts
// camera.ts, pure. A camera is the map pixel at the centre of the clear space, and a zoom.
export interface Rect { readonly x: number; readonly y: number; readonly w: number; readonly h: number }
export interface Camera { readonly cx: number; readonly cy: number; readonly zoom: number }
export const ZOOM_MIN = 0.5, ZOOM_MAX = 6;
export function restZoom(zoom: number): number;                       // down to the nearest 0.5
export function fit(target: Rect, clear: Rect, pad: number): Camera;
export function reveal(camera: Camera, target: Rect, clear: Rect): Camera; // the smallest move that shows it
export function zoomAt(camera: Camera, clear: Rect, px: number, py: number, by: number): Camera;
export function toSquare(camera: Camera, clear: Rect, px: number, py: number): { x: number; y: number };
```

**How:**
- `clear` is the part of the stage no panel covers. Every later step changes only `clear`.
- Draw the art once to an offscreen canvas and move that. Never decode per frame. `imageSmoothingEnabled` is off.
- Camera values are three springs stepped by `stepSpring` with `settle`. They live in refs, not React state. The frame loop stops when all have settled, and only then writes `camera` to the store.
- Wheel pans. Pinch and Ctrl-wheel zoom at the pointer. The buttons step by 0.5. All of them set `follow` to `"free"`.
- "Whole map" is a toggle on the toolbar. "Follow change" joins it in 10b.
- Picking someone from the list or a door calls `reveal`. It leaves `follow` as it is, and never moves when they are already in view. Picking on the map never moves the camera.
- A click on empty ground does nothing. A click on a square with marks keeps today's rule: pick the first, or the next.
- **Whole map always shows the whole map.** A map too large for half size rests at the exact zoom that fits, with smoothing on. That is the only resting place below 0.5.
- Built as two pull requests: first the camera and painting, then the movement.
- Marks look as they do now. Sprites come in 7b.
- Build from the interfaces above. The prototype is a reference for feel, not a base to copy.

**Tests:**

```ts
it("rests only at half steps")                        // 1.74 => 1.5, 0.2 => 0.5, 9 => 6
it("shows all of a map too large for half size")
it("fits a target inside the space panels leave")
it("finds the same square at every zoom and offset")  // toSquare, 0.5 to 6
it("keeps the spot under the pointer while zooming")
it("bends towards a new target without restarting")   // velocity carries over
it("jumps to the end with reduced motion")
it("stops asking for frames once everything has settled")
it("turns whole map off when you pan or zoom")
it("brings someone picked in the list into view, and stays put when they already are")
it("keeps your view when you leave the map and come back")
it("keeps the pick when you click empty ground")
```

**Also:** measure frame times here in a release build, on the largest map, while panning. The first plan waited until full window. A drawing approach that is too slow is cheap to change now and expensive then.

- [ ] Commit `feat(map): move one camera over the map`

### Step 7b: Sprites, sight lines and Tab

CRT-101, part 2.

**Files:** `src/map/{paint.ts,MapStage.tsx,look.ts,MapViewer.tsx,map.css}`.

**Produces:** `reachSquares(look: MapLook, at: Square, reach: Reach): readonly Square[]`, which stops before `#` and at the map's edge.

**How:**
- Load sprites with `usePictures`. It reads one set, and hooks can't run in a loop, so give each set on the map its own small loader. A missing or unreadable picture draws the plain round marker.
- A sprite stands on the bottom of its square, centred. Draw from top to bottom of the map, so nearer people overlap those behind. The picked one goes last.
- Sight lines are drawn for people with a `reach`, one line for each direction. The picked person's is stronger.
- Each mark is a real `button`, visually hidden, placed over its square. Tab follows reading order: top to bottom, then left to right. Its label is "BRAM, 7 across, 7 down". Enter picks. Focus calls `reveal`.
- Arrow keys on the map stop stepping between marks. In the list they stay.
- With people on one square, each has its own button, so Tab reaches both.

**Tests:**

```ts
it("draws people as their sprites, standing on their square")
it("draws a plain marker when a sprite can't be read")
it("stops a sight line before a solid square")        // reach 6, '#' at 3 => 2 squares
it("draws a line for each way someone looks")
it("draws no line when sight isn't known")
it("reaches every person and mark with Tab, in reading order")
it("reaches both people on one square with Tab")
it("shows art without marks when they can't be read")
```

**By eye:** 380, 560 and 860 px wide; an ordinary and a high-density screen, because 1.5× can look uneven on the first.

- [ ] Commit `feat(map): draw people as their sprites`

### Step 8a: Edit and save beside the map

CRT-102, part 1.

**Files:** create `src/map/{MapEditor.tsx,draftEdits.ts}`; modify `mapStore.ts`, `MapViewer.tsx`, `map.css`, `src/App.tsx`, `src/approvals/versionActions.ts`, `src/approvals/ProposalCard.tsx`, `src/inspector/useUnsavedEdits.ts`.

**Produces:**

```ts
// draftEdits.ts, pure
export function mergeEdit(edits: readonly RecordEdit[], ref: RecordRef, field: string,
  value: FieldValue, base: FieldValue): readonly RecordEdit[]; // drops a value equal to base, then an empty record
export function rebaseEdits(edits: readonly RecordEdit[], now: readonly PreviewRecord[]): readonly RecordEdit[];
// versionActions.ts, taken out of ProposalCard
export function stageEdits(client: StudioClient, projectId: string, rev: number,
  edits: readonly RecordEdit[]): Promise<unknown>;             // one record or several
```

Actions `change { ref, field, value, base }`, `discard`, `saved`. `MapViewer` gains `schemas`, `capabilities`, the edit guard, `onCommitted` and `onNotify`.

**How:**
- The person comes from `mark.record`, their trainer from `mark.linked`. Both go into **one** `usePreview` call, with no fields when nothing has changed. That answers Before for both and needs no second reader.
- Two `RecordChange` blocks, headed "On the map" and "In battle". Someone without a trainer has only the first. If `link_problem` is set, "This person's fight can't be read" stands where the second would be.
- The headings must not know about trainers. "In battle" shows for any `linked` record.
- Keep the last complete answer on screen while a new version is read, then swap Before and After together. `rebaseEdits` drops values the new version already has.
- Save as `SchemaInspector` does: wait for After, save only what it shows, or every edit if previewing failed. Then `stageEdits`, `commitEdit`. Leave out records with nothing changed: the runtime refuses an empty one.
- Save asks through the guard with `saves` set to the map, so it asks only about other places.
- If the save fails, the draft stays and the footer says why. For a version conflict, use the existing words.
- Doors, signs and hidden items show what they show today, in the editor's place.

**Tests:**

```ts
it("shows On the map and In battle for a trainer, and only the first for anyone else")
it("says a person's fight can't be read in place of In battle")
it("saves both records as one version")               // one entity_batch_propose, then changes_commit
it("saves neither when one is refused, and keeps your changes")
it("saves one record without the other when only one changed")
it("saves only what After shows")
it("asks before picking someone else with unsaved changes")
it("does not ask when a new version arrives")
it("keeps unsaved changes through a new version, and rereads Now")
it("stays on screen while a new version is read")
it("a value put back to what it was is not a change")
it("can't be edited when the game can't be, and says why")
```

- [ ] Commit `feat(map): edit a person and their trainer beside the map`

### Step 8b: The way in and out of the editor

CRT-102, part 2.

**Files:** create `src/map/mapLayout.ts`; modify `MapViewer.tsx`, `MapPeople.tsx`, `MapEditor.tsx`, `map.css`, `src/inspector/SelectedRecord.tsx`, `src/shell/layout.ts`, `src/App.tsx`.

**Produces:**

```ts
export interface MapLayout { readonly stage: Rect; readonly editor: Rect; readonly chat: Rect | null; readonly clear: Rect }
export function mapLayout(w: number, h: number, full: boolean, editorOpen: boolean): MapLayout; // beside from 640
```

**How:**
- With nobody picked, the list has the editor's place. A pick replaces it with the editor, headed by a "‹ On this map" button. That button clears the pick and puts focus back on the person's row.
- Arrow keys in the list move focus only. Enter or a click picks.
- Below 640 px the editor goes under the map. The map's default width becomes 860. A width you set yourself still wins. At 1440 px with the game open, the panel gets less than 640, so the editor goes under. The design expects that.
- "Open record" in the header opens the person in Records (decision B). "In battle" has the same for the trainer.
- "Show on map" in Records appears when the record's outcome has a `place`. It opens that map and picks them.
- "Also changes 1 other person" links to them. `shared.records` can include the person you opened, so leave out the picked one. A list shared by several maps names a person under the first map only, so match on more than the id.
- After a save, the footer says "Saved as v2", with "Load this version" and "This restarts from the last in-game save." It shows only when the game can be played and an older version is running. It goes when that version is loaded or you change something.

**Tests:**

```ts
it("moves along the list with the arrow keys without picking")
it("goes back to the list with focus on the same person")
it("puts the editor under the map below 640 px")
it("keeps a width you chose")
it("opens the person's record, and asks first if Records has unsaved changes")
it("opens the person on the map from Records")
it("offers no Show on map for a record that isn't on one")
it("says when a change reaches others, and links to them but not to the person themselves")
it("offers Load this version until it is loaded, and says it restarts from the last in-game save")
it("offers nothing to load where the game can't be played")
```

- [ ] Commit `feat(map): move between the list, the editor and Records`

### Step 9a: Drag and arrow keys

CRT-103, part 1.

**Files:** `src/map/{MapStage.tsx,mapStore.ts,MapEditor.tsx,map.css}`.

**Produces:** actions `dragStart { key, from }`, `dragTo { x, y }`, `dragEnd`, `dragCancel`, `nudge { dx, dy }`. `dragEnd` and `nudge` write the place's two fields into `draft` with `mergeEdit`. The field names come from `outcome.place`, never from the screen.

**How:**
- Only someone with a record and a `place` can be dragged. Doors and signs can't.
- Store squares, not pixels. Work out the square again from the last pointer position whenever the camera moves. That is what keeps the person under the pointer during a scroll or pinch.
- Use pointer capture. Less than 4 px is a click. Losing the pointer, or the window losing focus, cancels the drag.
- Dragging someone who isn't picked picks them first, asking if another person has unsaved changes. If so, no drag starts.
- Limits come from the preview's `limits`, so nobody leaves the map.
- The sprite follows with `press` and lands with `land`. Ask for a preview when the drag ends, not at each square.
- Arrows move the picked person only while the stage or that person's button has focus. The hidden button moves with them, so focus is never lost.
- Announce each move: "BRAM, 11 across, 7 down, solid square". "Solid square" and "doorway" come from the map's rows and doors. On a run of presses, announce the last.

**Tests:**

```ts
it("moves one square at a time and saves nothing until Save")
it("keeps the person under the pointer when the map zooms or pans during a drag")
it("can't be dragged off the map")
it("Escape cancels a drag and leaves your changes as they were")
it("cancels a drag when the pointer is lost")
it("moves the picked person with the arrow keys, and says where they are")
it("does nothing with arrows while a text box or list has focus")
it("picks, and does not move, on a press of less than 4 px")
it("asks before dragging someone else when you have unsaved changes")
it("can't drag a door or a sign")
it("counts no change for someone who moved back")
it("shows and saves the dragged place after a number was typed in the editor")
```

- [ ] Commit `feat(map): move people by dragging or with the arrow keys`

### Step 9b: Ghost, path, and Now and After

CRT-103, part 2.

**Files:** `src/map/{paint.ts,MapStage.tsx,mapStore.ts,MapEditor.tsx}`.

**How:**
- `paint.ts` draws the ghost, a dotted path and the new place. The path goes across, then down. It shows from and to, not a walk the game would allow.
- "Now" and "After" in the editor set `showing`. The person walks between the two with `settle`. With reduced motion they jump, and ghost and path stay.
- The sight line follows the new place and the new Sees value, from After when there is one.
- Pointing at a value lights what it changes on the map, and pointing at the person lights the values. `RecordChange` already has `useHighlight`: let its owner pass one in, so the map can share it. Focus counts as pointing.

**Tests:**

```ts
it("draws the old place, the path and the new place")
it("walks between Now and After from the editor")
it("shows the ghost and path with reduced motion")
it("moves the sight line with the person, and changes it with Sees")
it("lights the sight line when Sees is pointed at or focused")
it("lights the values when the person is pointed at")
it("draws nothing extra for someone who hasn't moved")
```

- [ ] Commit `feat(map): show where someone was and where they go`

### Step 10a: Full window

CRT-104, part 1. Compare decision G with the prototype first.

**Files:** `src/map/{mapLayout.ts,mapStore.ts,MapViewer.tsx,map.css}`, `src/shell/{WorkbenchShell.tsx,workbench.css,useShortcuts.ts}`, `src/App.tsx`.

**How:**
- **Don't move anything in the page.** The side panel that holds the map grows over the others, and the chat panel floats above it. A map drawn elsewhere would remount, losing the drag, the message text and the chat's scroll position. It would also break `isKeyboardInDrawer`, which goes by that panel's id.
- The chat is 400 px wide and up to 52% of the height, at most 400 px, at the bottom left. Under 1000 px it is 320 wide.
- One `settle` spring runs from 0 to 1 and mixes the two layouts, so a switch can turn back halfway. The canvas takes its final size once, and the wrappers move by `transform`. Resizing a canvas on every frame is slow.
- `mapLayout` gives `clear` for both ends, and the camera follows it.
- `useShortcuts` gains `onMapFull` for a plain F, with no Cmd, Ctrl, Alt or Shift, and no key repeat. See mismatch 10 for where it does nothing. A corner button and a double click on empty ground do the same.
- The game panel stays mounted and isn't paused.
- Leave full window when the map panel closes, another tool opens or "Load this version" is pressed (decision E).
- Tab must not reach what is covered. Mark the covered game panel `inert`, but don't unmount it.

**Tests:**

```ts
it("fills the window with F, the button or a double click on empty ground")
it("keeps the pick through a double click")
it("does not fill the window while you type F, or in the game, a list or a dialog")
it("Escape cancels a drag first, then leaves full window, then clears the pick")
it("keeps the message text and chat position across the switch")   // same DOM node
it("turns back halfway without a jump")
it("switches at once with reduced motion")
it("keeps the game running")                                       // stays mounted, no emu_pause
it("can't Tab into what the map covers")
it("leaves full window when another tool opens or a version is loaded")
```

- [ ] Commit `feat(map): fill the window`

### Step 10b: Follow change, and the finishing movement

CRT-104, part 2. This finishes the by-hand half.

**Files:** `src/map/{camera.ts,paint.ts,MapStage.tsx,MapEditor.tsx,MapViewer.tsx,map.css}`.

**Produces:** `changeRect(from: Square, to: Square, reach: readonly Square[]): Rect`, in map pixels.

**How:**
- "Whole map" and "Follow change" say which one is on. After a manual pan or zoom, neither is.
- Follow change fits the old place, the new place and the sight line inside `clear`, and dims the rest. With no change it follows decision D. During a drag it waits until the drag ends. The map must not slide away under your pointer.
- On a pick, a copy of the sprite flies to the editor with `arrive` and is then removed. Skip it with reduced motion, or when the person is out of view.
- On a save, the project's colour fills the outline and values, then ghost and path leave. On Discard, the person walks back.
- The message box hint must not be cut off in the 320 px chat, a known fault in the prototype.

**Tests:**

```ts
it("frames the old place, the new place and the sight line, and dims the rest")
it("does not move the map during a drag")
it("fits the picked person when nothing has changed, and is off with nobody picked")
it("says which of Whole map and Follow change is on")
it("fills with the project's colour on save, then drops the ghost and path")
it("walks people back along the path on Discard")
it("leaves no flying copy behind when the pick changes halfway")
```

**Measure** in a release build, in front and uncovered: the largest map in the supported game, 1440×900, game running, 10 seconds each of dragging, switching and following. 95 in 100 frames under 16.7 ms. Put the numbers in the pull request. Do Task 18's by-hand steps now for this half.

- [ ] Commit `feat(map): follow the change`

### Step 12a: See where the agent looks

CRT-106, part 1.

**Files:** `src-tauri/src/runtime/registry.rs` and tests; `src/state/studioStore.ts`, `src/approvals/model.ts`, `src/App.tsx`, `src/map/{mapStore.ts,MapStage.tsx,paint.ts,MapViewer.tsx}`, `src/chat/toolSummary.ts`; create `src/map/placeOf.ts`.

**Produces:**

```ts
export interface AgentLook { readonly mapId: string; readonly key: string | null; readonly square: Square | null; readonly seq: number }
/** Where a record is on a map, or null for Records. */
export function placeOf(client: StudioClient, projectId: string, rev: number,
  focus: AgentFocus): Promise<Omit<AgentLook, "seq"> | null>;
```

`agent_focus` takes optional `x` and `y`, both or neither. `parseAgentFocusPayload` returns `square`. Actions `agentLook`, `pauseAgent`, `resumeAgent`.

**How:**
- `studioStore` stops changing the open record on `agent.focus`. `App` finds the place first. A map or a person on one goes to the map. Anything else opens Records as today, keeping a name already known.
- Finding it takes a moment. Drop an answer that a newer focus has overtaken, and check `canFollow` again before acting on it.
- Turning Follow agent on uses the same path. Today it also sets the open record directly.
- A failed read means Records, as today.
- The agent's look never writes `pick`. With Follow agent off, nothing moves, and an arrow at the map's edge points to it. For another map, a line names that map.
- Panning or zooming pauses following. "Back to agent" or your next message resumes it. An agent outside the app has no turns here, so for it only the button does.
- The ring marks what the agent last read or looked at on this map, until the turn ends.
- "Looked at BRAM" in the chat opens the map there. It doesn't pick them.
- Update the description of `agent_focus`: it opens the map for someone on one, and never changes who is picked. Say the same in `ui_navigate`.

**Tests:**

```ts
it("never changes who you picked when the agent looks at someone")
it("opens the map, not Records, for a person on a map when following")
it("opens Records, as today, for anything that isn't on a map")
it("ignores an older place that arrives late")
it("does not open or move the map with Follow agent off, and points an arrow at the edge")
it("does not switch maps while you have unsaved changes, drag, point or review")
it("obeys the same rules when the agent opens the map panel itself")   // ui_navigate
it("pauses following when you move the map, until Back to agent or your next message")
it("rings what the agent last read, and removes it when the turn ends")
it("says who the agent looked at, as a link to the map")
```
```rust
async fn agent_focus_carries_a_square()
async fn agent_focus_refuses_half_a_square()           // INVALID_PARAMS, no event
async fn agent_focus_without_a_square_is_unchanged()   // passes before and after
```

- [ ] Commit `feat(map): show what the agent looks at`

### Step 12b: See what it suggests

CRT-106, part 2. Uses 13a.

**Files:** create `src/map/useMapSuggestions.ts`; modify `paint.ts`, `MapStage.tsx`, `MapViewer.tsx`, `mapStore.ts`.

**Produces:** `MapSuggestion = { proposalId, key, from: Square, to: Square, picture: OutcomePicture | null }`, and a hook that gives those on the open map.

**How:**
- Use suggestions that `evaluateProposal` calls eligible, without `stagedByPlayer` ones. That leaves out expired ones and those for an older version.
- One `change_preview` per suggestion, kept by suggestion and adjustments together, because an adjusted outline must be where the card says. Ask again only for one that changed.
- Clear, dashed outline, ghost and path. It arrives with `arrive`. Bright for the one pointed at or under review, faint for the rest.
- An arriving suggestion never cancels a drag or takes the pointer. Outlines don't catch clicks until 13b.
- A change to look or level without a move outlines the person where they stand.
- Measure with 20 waiting suggestions. If the previews take over a second in total, ask only for those on the open map, using the record's id.

**Tests:**

```ts
it("draws every waiting suggestion on this map, and only the one pointed at is bright")
it("draws an adjusted suggestion where you put it")
it("removes the outline of a suggestion that is out of date or expired")
it("draws no outline for your own save")
it("a drag carries on when a suggestion arrives")
it("asks for each suggestion once")
it("outlines someone who changes without moving")
```

- [ ] Commit `feat(map): show what the agent suggests`

### Step 13b: Review on the map

CRT-107, part 1. Needs 12b.

**Files:** `src/map/{MapViewer.tsx,MapStage.tsx,mapStore.ts}`, `src/approvals/{ProposalCard,ProposalReviewBar}.tsx`, `src/chat/ChatProposalCard.tsx`, `src/App.tsx`.

**Produces:** actions `openReview { proposalId, person? }`, `closeReview`, `reviewPerson`. `ChatLinks` gains `showOnMap(proposalId)`.

**How:**
- The review is `ProposalCard` in the editor's place. Don't write a second approval.
- While it is open, the cards in the chat and in Records are replaced by one line, "Reviewing on the map". The card behind stays mounted but hidden, so half-typed text returns (decision H). A hidden card must not be able to approve.
- "Show on map", or dragging an outline, opens the review. Picking the person opens them as they are, with a line saying a suggestion is waiting.
- A drag in a review writes to the suggestion's adjustments, never to `draft`. The button then says "Approve with edits".
- The review closes when the map panel stops showing (mismatch 3), and when the suggestion is approved, rejected or out of date, saying which. Its line in the chat takes focus if it would be lost.
- Your unsaved changes for the same person are kept while a review is open. Naming and restoring them on screen is step 14.
- Follow change fits everyone the suggestion moves on this map.
- **A number box can undo a drag.** Once typed in, Base UI's `NumberField` ignores new values until it loses focus, then writes its own text back. Make a drag's value win: end the edit in that box when a drag starts. The same goes for the map editor in 9a, where a drag and the arrow keys change the boxes beside them.

**Tests:**

```ts
it("opens a review from Show on map or by dragging the outline")
it("opens the person as they are when they are picked, and says a suggestion is waiting")
it("has one Approve button while reviewing")                       // whole page, not one component
it("brings the card back with your changes when the review closes")
it("closes the review when the map is closed or another tool opens")
it("approves with edits after a drag")                             // both records, commit, then settle the original
it("Escape leaves the review after a drag and before full window")
it("closes when the suggestion is settled or out of date elsewhere, and says why")
it("keeps your own unsaved changes apart from the suggestion's")
it("shows and saves the dragged place after a number was typed in the card")
it("approves by keyboard alone")
```

- [ ] Commit `feat(map): review a suggestion on the map`

### Step 13c: Several people, and the card's picture

CRT-107, part 2.

**Files:** create `src/map/MapStill.tsx`, `src/approvals/people.ts`; modify `SuggestedRecordList.tsx`, `ProposalCard.tsx`, `src/map/MapStage.tsx`.

**Produces:** `peopleIn(records: readonly SuggestedRecord[]): readonly SuggestedPerson[]`. It joins a person and their trainer through `outcome.linked`. A record that belongs to nobody stands alone.

**How:**
- The list folds after three people, not three records. For records that aren't people this is the same as today.
- The review lists everyone, grouped by map. Previous and Next step through them. Choosing someone on another map opens it.
- The button says "Approve 3 people", or "Approve 3 people with edits". With one person, or records that aren't people, it stays as it is.
- `MapStill` draws 160×96 px with `paint.ts` and `fit`, one per map. It has no frame loop. Choosing it is the same as "Show on map". It has a text label, because the picture says something the card's words may not.
- Read each map's art once per version. Several cards on one map must not decode it again.
- Pointing at the card lights the person on the map, and the reverse.
- Two people sharing one trainer are two people, and the trainer is listed once, with the first.

**Tests:**

```ts
it("counts a person and their trainer as one")
it("folds after three people")
it("lists everyone a suggestion changes and steps through them")
it("goes to another map for someone changed there")
it("says Approve 3 people, and saves all of them as one version")
it("draws one still picture per map, and opens the review from it")
it("lights the person when the card is pointed at, and the reverse")
it("gives a trainer-only suggestion no picture and no Show on map")
it("lists a shared trainer once")
```

**Measure** a suggestion with 100 edits, the most allowed. Reading views one record at a time and naming edited records are both known to be slow. If opening it takes over a second, fix that in its own pull request first.

- [ ] Commit `feat(map): review several people at once`

### Step 14: Nothing of yours is lost

CRT-108. Needs 11 and 13c.

**Files:** `src/map/{mapStore.ts,MapEditor.tsx,MapViewer.tsx}`, `src/approvals/{adjustments.ts,ProposalCard.tsx}`, `src/App.tsx`, `src/chat/AgentChatPane.tsx`, `src/inspector/DiscardEditsDialog.tsx`.

**Produces:**

```ts
/** Your values that approving this would lose: not in the suggestion, or different there. */
export function lostOnApprove(yours: readonly RecordEdit[], suggested: readonly RecordEdit[]): readonly RecordEdit[];
export function newestOf(id: string, proposals: readonly ProposalSummary[]): string; // follows replacedBy to the end
```

Actions `newerReady { oldId, newId }`, `takeNewer`, `keepOlder`. `AgentChatPane` gains `onSending(): (failed: boolean) => void`: called when Send is pressed, and its answer when the turn ends.

**How:**
- **Copy the adjustments when Send is pressed** (mismatch 1). If the send fails, put the earlier copy back.
- When the reviewed suggestion has been replaced, compare its adjustments with that copy. Same: move the review to the newest one, and the outline slides over. Different: "A newer suggestion is ready", and you choose.
- With no message sent from here, as when an outside agent replaces it, the copy is empty. Any adjustment of yours then counts as a change to keep.
- Check for a replacement before 13b's rule that closes a review on rejection. A replaced suggestion is stored as rejected.
- An agent can replace twice in one turn, so follow the chain to the end. Notice each replacement once.
- **Keeping the older one:** it is already rejected, so the card gets a copy marked as waiting. Approving always takes the "with edits" path, and settles the newer one afterwards. If saving fails, the newer one is still waiting.
- While a suggestion for the same person is open, the editor says "Your changes are set aside". They come back when it closes.
- Approving asks only if `lostOnApprove` finds something, and names it in the words of the screen.

**Tests:**

```ts
it("sets your changes aside while a suggestion for the same person is open, and brings them back")
it("asks before approving only when a change of yours would be lost, and names it")
it("does not ask when the suggestion already has the same values")
it("slides the outline to the new place when a suggestion is replaced")
it("waits for you when you adjusted the old one while the agent was working")
it("moves on by itself when you adjusted it before asking")
it("forgets the copy when sending fails")
it("goes to the last of several replacements, and notices each once")
it("saves what you see when you keep the older one, and settles the newer")
it("leaves the newer one waiting when saving the older one fails")
it("keeps set-aside changes when a newer version arrives")
```

- [ ] Commit `feat(map): keep your changes apart from suggestions`

### Step 15a: The chat knows who is picked

CRT-109, part 1. After 9a.

**Files:** create `src/chat/{draft.ts,MapChip.tsx}`; modify `context.ts`, `Composer.tsx`, `AgentChatPane.tsx`, `chat.css`, `src/App.tsx`.

**Produces:**

```ts
// context.ts: Attachment gains
| { readonly kind: "map"; readonly mapId: string; readonly mapName: string }
| { readonly kind: "place"; readonly n: number | null; readonly mapId: string; readonly mapName: string;
    readonly x: number; readonly y: number; readonly to: { readonly x: number; readonly y: number } | null }
// "entity" gains readonly n: number | null and readonly at: { x, y, mapName } | null
export function useMessageDraft(projectId: string): readonly [Draft, Dispatch<SetStateAction<Draft>>]; // draft.ts
```

Lines sent to the agent, exactly:

```text
- Map Events: BRAM, 7 across, 7 down on Upper Deck [schema_id=map_events entity_id=1:0:2]
- Upper Deck [map_id=1:0]
```

**How:**
- The chip is worked out from the pick each time. It isn't stored in the draft, so it can't go stale. × hides it for that pick only.
- A picked door or sign has no record. Its chip is its square on the map.
- Keep the heading "Attached records and bytes:" as it is. Changing it would break every message already sent.
- Take off the bracket with ` \[(?:schema_id|map_id|changes_of)=.*\]$`. Put names in with `[` and `]` removed, so a name can't look like an id.
- Before sending, check that the person still exists in the latest `map_look`. If not, the chip turns into a warning and isn't sent.
- Show the chip only when the built-in agent is set up.

**Tests:**

```ts
it("shows who is picked, and sends their exact id")
it("shows the map when nobody is picked, and a door as its square")
it("leaves the chip out after ×, until someone else is picked")
it("shows everything it sent on the sent message")
it("still opens messages sent before places existed")
it("does not take a bracket in a name for an id")
it("does not send a chip whose person is gone, and says so")
it("keeps the message while the library is open")
it("is hidden when the built-in agent isn't set up, or the game has no maps")
```

- [ ] Commit `feat(chat): know who is picked on the map`

### Step 15b: It knows your changes, and offers starters

CRT-109, part 2. Needs 13a.

**Files:** create `src/chat/starters.ts`; modify `context.ts`, `MapChip.tsx`, `AgentChatPane.tsx`, `src/App.tsx`.

**Produces:**

```ts
| { readonly kind: "changes"; readonly of: "you" | "suggestion"; readonly suggestionId: string | null;
    readonly label: string; readonly words: string; readonly edit: RecordEdit } // Attachment, one per changed record
export function startersFor(name: string, schema: EntitySchema, view: RecordView): readonly string[]; // up to 3
```

Words for you come first. The exact values for the agent go in the bracket:

```text
- BRAM, with your changes: Across 11 [changes_of=you schema_id=map_events entity_id=1:0:2 fields={"x":11}]
- BRAM, with your changes: Class Boxer [changes_of=you schema_id=trainers entity_id=1 fields={"trainer_class":12}]
- BRAM, with your changes: Across 10 [changes_of=suggestion suggestion_id=p-12 schema_id=map_events entity_id=1:0:2 fields={"x":10}]
```

**How:**
- The words use the field's label and `shownValue`, as in the editor.
- With a review open, its adjustments are sent, not your set-aside changes.
- Starters come from what can be changed: "Move {name}…" from `outcome.place`, "Change how {name} looks…" from a field with a picture, "Change {name}'s {group}…" from the first group of members. No rule names a trainer or a party. They fill the box and never send.
- Today's general starters stay for when nobody is picked.

**Tests:**

```ts
it("sends your unsaved changes and says so on the chip")
it("sends the changes on the suggestion under review instead of your own")
it("shows changes in words on the sent message, and sends exact values")
it("offers Move, Change how … looks and Change …'s party, and only fills the box")
it("offers nothing for a door")
it("leaves out a starter for what can't be changed")
```

- [ ] Commit `feat(chat): send your changes and suggest a start`

### Step 16a: Point at people and squares

CRT-110, part 1. After 15a.

**Files:** `src/map/{mapStore.ts,MapStage.tsx,paint.ts,MapViewer.tsx}`, `src/chat/{Composer.tsx,draft.ts,context.ts}`, `src/App.tsx`; create `src/chat/points.ts`.

**Produces:**

```ts
export interface MapPoint { readonly n: number; readonly mapId: string; readonly mapName: string;
  readonly at: Square; readonly to: Square | null; readonly key: string | null; readonly name: string | null } // n is 1 to 9
export const pointMark: (n: number) => string;                        // "①" to "⑨"
export function pointsInText(text: string, points: readonly MapPoint[]): readonly MapPoint[];
```

Actions `startPointing`, `stopPointing`, `placePoint` (takes the lowest free number), `removePoint`, `clearPoints`. Sent as:

```text
- ① Map Events: BRAM, 7 across, 7 down on Upper Deck [schema_id=map_events entity_id=1:0:2]
- ② 11 across, 7 down on Upper Deck [map_id=1:0 x=11 y=7]
```

**How:**
- While pointing, a click never picks or drags. On a square with several people, clicking again changes who the point means, as picking does.
- The number goes in at the caret. Deleting it from the text removes the marker, and the reverse. Pasting text that holds ③ with no such point leaves it as plain text.
- Points clear when the message goes, together with the text, and come back with it if the send fails.
- Point on the map's toolbar works without the built-in agent. Those points stay until Clear.
- "Point on the map" is the first choice in the `@` list. It opens the map if it is closed.
- A game without `map_view` shows no Point anywhere.

**Tests:**

```ts
it("adds a number to the text at the caret and to the map")
it("removes the marker when its number is deleted from the text, and the reverse")
it("points at a person by id, and at bare ground by square")
it("sends two people as two numbered records, so a swap is exact")
it("never picks or moves anyone while pointing")
it("a point carries on when a suggestion arrives")
it("keeps points from two maps apart, and names both")
it("stops at nine and says so")
it("opens the map when it is closed")
it("clears after sending, and keeps the points when sending fails")
it("leaves a typed ③ alone when there is no such point")
it("works from the map's toolbar with no built-in agent, until Clear")
it("shows neither the map nor Point for a game without maps")
```

- [ ] Commit `feat(chat): point at people and squares on the map`

### Step 16b: Areas, keyboard and Ask about this

CRT-110, part 2.

**Files:** the same, plus `src/map/map.css`.

```text
- ③ 3 across, 4 down to 8 across, 9 down on Upper Deck [map_id=1:0 x=3 y=4 to_x=8 to_y=9]
```

**How:**
- Drag marks an area. Its corners are put in order, so dragging up and left gives the same area. Escape during it cancels the area, not pointing.
- Arrow keys move the marker, Enter places it, and Shift with arrows stretches an area.
- Before sending, check each point against the latest map. One whose person or map is gone turns into a warning and isn't sent. The rest go.
- Pointing at a number in the text lights its marker, and the reverse.
- "Ask about this" is on kbui's `Menu`, by right click or the menu key. It picks the person, asking first about unsaved changes, and moves you to the message box.

**Tests:**

```ts
it("drags out an area, whichever way you drag")
it("places a point with the arrow keys and Enter, and Escape stops pointing")
it("marks an area by keyboard")
it("turns a point into a warning when its person or map is gone, and does not send it")
it("lights the marker when its number in the text is pointed at, and the reverse")
it("asks about someone from the menu and moves to the message box")
```

- [ ] Commit `feat(chat): point at areas and ask about anyone`

### Step 17: Outside agents and guidance

CRT-111. Needs 11, 14, 15b and 16b.

**Files:** `src-tauri/src/runtime/workspace.rs`, `src-tauri/src/agent/guidance.rs`, `src-tauri/tests/mcp_workspace.rs`, `src/ipc/types.ts`, `src/App.tsx`, `docs/agents/test-tasks.toml`.

**Produces:**

```rust
pub struct WorkspaceMap { pub map_id: String, pub name: String, pub picked: Option<SelectedEntityRef>, pub points: Vec<WorkspacePoint> }
pub struct WorkspacePoint { pub n: u8, pub map_id: String, pub x: u16, pub y: u16, pub to: Option<(u16, u16)>, pub entity: Option<SelectedEntityRef> }
// WorkspaceSnapshot gains #[serde(default)] pub map: Option<WorkspaceMap>
```

`GUIDANCE` gains, exactly:

```text
If the message or workspace_get has a point or a picked person, use exactly that. Don't search by name.
Call map_look before choosing a square. Prefer open squares, and don't block a doorway.
Put a person's place and their linked record's changes in one suggestion.
To adjust a waiting suggestion, make a new one with replaces set to its id.
```

**How:**
- `workspace_state_sync` refuses unknown keys in its schema as well as in its type. Change both.
- Send the map when the pick or points change, not during a drag or a camera move.
- `selected_entity` stays the record open in Records. Say in the description of `workspace_get` how the two differ.
- `docs/agents/writing-guide.md` asks for a failing task before new guidance. Add tasks for a point, a picked person and replacing, run them before and after, and drop any line that changes nothing. If the practice game has no map, add a made-up one first.

**Tests:** `workspace_get_says_what_is_picked_and_pointed_at`, `workspace_accepts_at_most_nine_points`, `workspace_accepts_an_older_snapshot_without_a_map`, `guidance_covers_points_and_replacing`, and in TypeScript `sends the map to outside agents when a point changes` and `sends nothing during a drag`.

- [ ] Commit `feat(agent): tell every agent what you picked and pointed at`

### Step 18: Check it on the real game

In the desktop app, on Khallil's own game file. Record what happened, never names, values or pictures from the game.

- [ ] Every command under "Verification" in `AGENTS.md` passes.
- [ ] **By hand.** Move a trainer who fights on sight four squares, change their look and level, and save once. Load this version and walk there. Save in the game on that map, repeat, and see whether you must leave the map and come back. Fix the message beside "Load this version" to match.
- [ ] **By asking.** With someone picked, ask to "make him a fighter and stand him here ①". Drag the outline one square left and approve. Ask for a swap of two people. Ask for "one square left" on a waiting suggestion.
- [ ] **From outside.** Point on the map, then ask Claude Code to "move him here".
- [ ] By hand and by asking again: keyboard only, motion reduced, WebGL off, and 380, 560 and 1440 px wide.
- [ ] With a screen reader: pick, move, save, review and approve.
- [ ] Restore the original version. Decide what happens to the prototype.

---

## 7. Every promise and where it is kept

### The design's checks

| Check in the design | Step | Proof |
| --- | --- | --- |
| Only the intended bytes | Built (CRT-099) | `moving_changes_only_the_four_place_bytes` |
| Together or not at all | Built in the runtime; screen in 8a | "saves neither when one is refused" |
| Still verified after a move | Built (CRT-099) | `moving_keeps_the_game_verified` |
| Points are exact at every zoom, beside and in full window | 7a, 10a, 16a, 16b | `toSquare` round trip, and the exact lines sent |
| Nothing hidden; older messages open | 15a, 15b, 16a | "shows everything it sent", "still opens messages" |
| Replacing | 11 | The `replac` tests |
| One approval | 13b | "has one Approve button", counted on the whole page |
| Your pick is yours | 12a | "never changes who you picked" |
| Nothing lost | 13a, 14 | "sets your changes aside … and brings them back" |
| Time: an hour later, but not once a newer version exists | Built (24 hours, version check) | Runtime tests; 12b drops the outline |
| Camera still with Follow agent off | 12a | "does not open or move the map" |
| Works for any game | 7b to 17 | The made-up game in `adding_a_game`, and "a game without maps" in 16a |
| Keyboard | 7b, 9a, 13b, 16b | "approves by keyboard alone", then step 18 |
| Smooth | Early in 7a, full in 10b | Release build numbers in the pull request |
| By hand on a real game | 10b for the first half, then 18 | Written result |

### The rest of the design

| Promise | Step |
| --- | --- |
| Map sprites, plain markers, sight lines | 7b |
| Names, marks, list, "Go to", search by name | Built (CRT-100) |
| Editor beside or under the map, two headings, shared notes | 8a, 8b |
| "Show on map" in Records | 8b |
| Load this version | 8b |
| Drag, arrows, announcements, notes after a move | 9a. The notes are built |
| Now and After move the person; values light the map | 9b |
| F, button, double click, chat stays, reversible | 10a |
| Whole map, Follow change, flight, Fill, walk back | 7a, 10b |
| Ring, arrow, "Back to agent", "Looked at" | 12a |
| Outlines, bright and faint | 12b |
| Set aside, ask before losing, "A newer suggestion is ready" | 14 |
| Chip, "with your changes", starters | 15a, 15b |
| Numbers, areas, Clear, "Ask about this" | 16a, 16b |
| `workspace_get` and guidance | 17 |

### When something can't be read

| Problem | Step |
| --- | --- |
| Map names fail | Built |
| Sprite can't be read; sight isn't known | 7b |
| Trainer can't be found | 8a |
| Suggestion out of date | 12b for the outline, 13b for an open review |
| A point's person or map is gone | 15a for the chip, 16b for points |
| Built-in agent isn't set up | 15a hides the chip; 16a keeps Point on the map |

### Review focus

1. **Scroll or pinch during a drag:** the person stays under the pointer and lands on the square shown. (9a)
2. **Adjusting a suggestion while the agent is working:** your change is never replaced without asking. (14)
3. **Exactly one Approve:** through every way of closing the map, the panel or the card. (13b)
4. **A suggestion that arrives during a drag or while pointing:** nothing under the pointer changes. (12b, 16a)
5. **Typing "f" or pressing arrows** in the message box, a value or the game: nothing fills and nobody moves. (9a, 10a)
6. **A new version while the map is open:** the pick and unsaved changes stay. (8a, 14)

---

## 8. Checks

**Every pull request:**

- `npm run typecheck && npm run lint && npm test`. With Rust changes also `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`.
- `waveboard task check --all --allow-blocked-drafts`.
- The tests again with a freshly fetched `main` merged in.
- A look at it in the app with made-up data, at the widths the step names, with motion on and reduced.
- A separate reviewer. Under 400 added production lines. Signed commits. Only checks that ran are listed.

**Needs the desktop app or a real game**, so a browser with made-up data can't settle it:

| When | What |
| --- | --- |
| Before the four finished pull requests merge | Real maps, names, doors and shared squares; the moved person's chat card in the app's own window; how fast the map chooser opens with hundreds of maps |
| 7a | Frame times while panning |
| 7b | Real sprites on both kinds of screen |
| 8b | Load this version |
| 10a | Decision G against the prototype |
| 10b | Full frame times, and step 18's by-hand part |
| 18 | Everything |

**Stop points.** After 10b, use the by-hand half for real before building 12a. After 13c, use the review before 14. Both are places where a wrong feel would be copied into later steps.

---

## 9. Risks

| Risk | Sign | Answer |
| --- | --- | --- |
| Drawing is too slow on the largest map | 7a's numbers | Draw only what is in view. Keep sprites on their own layer |
| Full window fights the shell's own layout | 10a needs changes outside its files | Split it: first the layout without movement, then the spring |
| `MapStage.tsx` grows past reading | Over 400 lines, likely at 9a | Move pointer handling and the frame loop to their own hooks before adding more |
| Finding the agent's place feels late | A visible wait before the map opens | Look in the open map's marks first. That needs no read |
| Many suggestions or many edits are slow | 12b's and 13c's measurements | Fix the known slow reads in their own pull request |
| Estimates are low again | 7a and 8a over by half | Say so and split. Don't squeeze lines to fit |
| 13a changes behaviour people know | The leaving question no longer mentions suggestions | It asked about a loss that no longer happens. Say it in the pull request |

---

## 10. Other documents to change

This plan doesn't edit them, apart from a pointer in the first plan.

| Document | Change | With |
| --- | --- | --- |
| Design, "What the agent can use" and "Facts this relies on" | `ui_navigate` is followed by the app now | 12a |
| Design, "The chat", "The camera" and "Beside and full window" | Decisions A to H | The step each belongs to |
| ADR-0017, Adoption | Replacing a suggestion doesn't wait for the by-hand steps | 11 |
| ADR-0017, Adoption and Executed | What is built, after each step | Each step |
| CRT-105 | Depends on CRT-099, not CRT-104. Size about 240 | 11 |
| New ticket | 13a. CRT-107 depends on it | 13a |
| CRT-101, 102, 103, 104, 106, 107, 109, 110 | Two parts each, sizes from section 4, dependencies from its table | Before each starts |
| CRT-108, AC-004 | "A successful send records your adjustments" becomes "pressing Send records them, and a failed send forgets that" | 14 |
| CRT-109 | Depends on CRT-103 and 13a, not CRT-108 | 15a |
| CRT-101 to 111 | The plan link points here | Same time |
| CRT-111 | Depends on CRT-105, CRT-108 and CRT-110 | 17 |

`docs/design-language.md` needs nothing. Its section on the map already matches this plan.
