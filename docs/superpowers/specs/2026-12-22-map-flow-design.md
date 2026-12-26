# Edit people on the map, by hand or through the chat

Date: 2026-12-22. Status: approved by Khallil.

Items marked **(call)** were decided by the author of this document, not by Khallil.

This builds on `2026-12-22-record-outcomes-design.md`, called "the outcomes work" below, which merged on 2026-12-24. A working prototype was kept outside the repository. People and places in the examples are made up. It covers everything here except the parts of the chat marked "not in the prototype".

## Intent

You should be able to look at a map, pick a person on it, and change where they stand, how they look and how they fight, without leaving the map. You should be able to ask the agent for the same change by pointing instead of describing. Both ways use one map, one editor and one suggestion.

Today the map shows people as white boxes. Maps are called "Map 0:16". Clicking a box only highlights it, and choosing the same person from the list replaces the map with a page of raw numbers. Nothing on the map can be changed. In the chat you can only type, so "move him over there" means nothing.

What Khallil asked for, in order:

1. A better way to view the map and its points, joined to an interactive editor for sprites, sprite values and records, in line with the outcomes work.
2. Moving people is included.
3. The editor sits beside the map, with an intuitive switch to full window and a camera that focuses on the change. High quality, high motion.
4. An interactive and intuitive way for the chat to handle it as well.

## What success looks like

**By hand.** Open Upper Deck by name. Pick BRAM. The picture flies into the editor beside the map. Drag BRAM four squares: a ghost stays behind, a dotted path joins the two, and the sight line moves with them. Press F to fill the window, and again to come back. Save once, and one new version holds everything.

**Through the chat.** With that trainer picked, type "make him a fighter, and stand him here", and click a square for "here". A clear outline appears on the square, with a card in the chat. Drag the outline one square left, because you prefer it there. That opens the review beside the map. Approve there.

## Goals

- One picked thing, shared by the map, the editor and the chat.
- Anything you can do by hand, you can ask for. Anything the agent suggests, you can adjust by hand.
- Change position, look, sight, and the trainer's own values together, as one version.
- Maps and people have names wherever the game gives them.
- Movement explains the change: where it was, where it goes, what it affects.

## Non-goals

- Importing or drawing new sprites (`CRT-055`). "Updating sprites" here means choosing another sprite the game already has. **(call)**
- Painting tiles, or changing what is solid.
- Adding or removing people. That needs room the game file doesn't have (`CRT-052`, `CRT-054`).
- Changing doors, signs or hidden items. They are shown, not edited.
- Showing or changing the invisible squares that start scripts. **(call)**
- Changing which way someone faces or walks. It is drawn, not edited, in this version. **(call)**
- Changing several people by hand before one save. The agent can suggest that; by hand it is one person at a time. **(call)**
- Teaching the agent what the ground looks like, such as grass or water. It gets open and solid only. **(call)**

## Anti-goals

It has failed, even if it works, when:

- The camera fights you, or moves when you didn't expect it to.
- The agent has to guess who or where you meant, after you pointed.
- There are two places to approve the same suggestion.
- The map shows a sprite, name or sight line the app couldn't verify.
- The screen, the runtime or an agent tool contains a Pokémon-specific rule.
- It looks smooth on a small map and stutters on a large one.

## Constraints

- Only `src-tauri/src/runtime/` changes project state. The agent only suggests.
- Game layouts live in `profiles/*.toml`. `src-tauri/src/sdk/` depends only on `serde` and `std`.
- No retail art, text or ROMs in the repository. Tests use clean-room fixtures.
- The look follows `docs/design-language.md`: its four springs, clear means suggested, colour means decided, nothing moves while idle.
- The adapter contract, profile format and agent tools change, so this needs **a new ADR** before code.
- Starts after the outcomes work has merged. Both change the map reader, the suggestion card and the chat card. **(call)**

## Approaches

### Where the editor goes

| Way | Trade-off |
| --- | --- |
| **A. Beside the map, with a switch to full window** (chosen by Khallil) | Map and values are always seen together. Tight when the game is open too, so the editor moves under the map |
| B. A small card attached to the person | Closest to the person, but covers the map and has no room for a picture chooser |
| C. Full window only | Most room, but hides the chat and the game for a one-square move |

### How the chat works with the map

| Way | Trade-off |
| --- | --- |
| **1. Point and show** (chosen) **(call)** | You point on the map, the agent answers on the map. Both use the map that is already open. Needs the message box to accept places |
| 2. A small map inside each chat card | Works with the map closed, but it's a second map to learn, and too small to drag on |
| 3. Give the agent controls for zoom, panels and selection | Flexible, but the agent spends its turn driving the screen, and the camera can fight you |

One piece of way 2 is kept: the card has a small still picture of the spot, so it makes sense with the map closed.

## The map

```
┌ Upper Deck ▾ ───────────── Whole map │ Follow change ─ ⤢ ┐
│                                     │ [pic]  PORTER BRAM │
│        ┌╌╌┐                         │  Now  │ After       │
│        ╎░░╎╌╌╌╌╌╌┐                  │ On the map          │
│        └╌╌┘      ▼                  │  Look     Porter   ▾ │
│       ghost     [♟]▒▒▒▒             │  Across   11   ↺7 ∓ │
│                  sight              │  Down      7      ∓ │
│                                     │  Sees      6      ∓ │
│   ⌂ door        ▯ sign              │ In battle           │
│                                     │  Class    Porter   ▾ │
│                                     │  Level    21      ∓ │
│                                     │ ─────────────────── │
│                                     │ Discard     [ Save ]│
└─────────────────────────────────────┴─────────────────────┘
```

### What it shows

- **People** as their real map sprites. People whose sprite the game picks while running are a plain marker, and their look can't be changed.
- **Sight lines** for people who start a fight on sight. Someone who turns gets a line in each direction they look. A line stops before the first solid square, as sight does in the game. The profile says which way each movement number looks. If a number isn't listed, no line is drawn.
- **Doors, signs and hidden items** as small marks. Picking one says what it is and that it can't be changed yet. A door offers "Go to" its map.
- **Names.** A map uses its area's name plus its number when several maps share it: "Long Deck", "Hold (0:1)". A trainer uses the trainer's name. Anyone else is "Person 3", using their number on that map. **(call)**
- With nothing picked, the editor's place lists everything on this map. Search covers all maps by name.

### Picking and moving

- Click a person, or use the list. The map never goes away.
- Drag to move, one square at a time. Arrow keys move the picked person. Escape cancels a drag first. Pressed again, it leaves full window. **(call)**
- Tab reaches every person and mark, in reading order. Each move is announced: "BRAM, 11 across, 7 down, solid square".
- Now and After in the editor also move the person on the map.
- Pointing at a value lights what it changes on the map, such as Sees lighting the sight line. Pointing at the person lights the values.
- A person can't be moved off the map.
- A solid square, a doorway or a square someone already uses gives a note and never blocks. It appears only after a move, because original games put some people on solid squares themselves.

### Beside and full window

- The corner button, F, or a double-click on empty ground fills the window. F, Escape or the button returns. F does nothing while you are typing.
- In full window the editor and the chat float over the map. The chat never leaves. The game keeps running behind it. **(call)**
- The editor goes under the map when the panel is narrower than about 640 px. **(call)**
- The switch can be reversed halfway through.

### The camera

- **Whole map** fits the map. **Follow change** fits the old place, the new place and the sight line inside the space that panels don't cover, and dims the rest.
- Moving or zooming by hand turns following off. It comes back when you press Follow change.
- It rests only at half-step zooms, so pixels stay sharp.
- There is one camera and one spring. A new target bends the current movement. It never restarts it.

### Movement

| When | What moves |
| --- | --- |
| You pick someone | Their sprite flies from the map to the editor |
| You move them | They follow the pointer and settle on the square. The ghost and path stay |
| You switch Now and After | They walk along the path |
| You save or approve | The project's colour fills the values and the outline, then the ghost and path leave |
| You discard | They go back along the path |
| The agent suggests something | A clear outline arrives on the map as the card arrives in the chat |

All of it uses the springs in `src/ui/springs.ts`. With reduced motion, everything jumps to its end state and nothing is lost: the ghost and path still say what changed.

## The editor

It is the outcomes block, not a second version of it: Now and After, value rows, notes, limits and picture chooser.

A trainer on a map is two records: the person on the map, and the trainer they start a fight with. The editor shows both under two headings, "On the map" and "In battle". Someone with no trainer has only the first.

- **One save.** Both records go through `entity_batch_propose` as one version. Either both change or neither does.
- **Two sprites.** The map sprite and the battle picture are separate values. When only one changes, a note says the other still shows the old look. It offers a match only where the profile names one. **(call)**
- **Shared trainers.** Some trainers belong to more than one person. "In battle" then says "Also changes 1 other person", with a link to them.
- **Shared maps.** Some maps use a single list of people. The editor then says how many others change, such as "Also changes 2 other maps".
- **Sees** appears only for people who start fights on sight. Its highest value comes from the profile.
- Records shows the same person with the same block, plus "Show on map".
- Leaving with unsaved changes asks first, as it does today.

**Seeing it in the game.** Saving never touches the running game, which keeps playing the version it loaded. The save message offers "Load this version", the button the chat already shows after a change, and says that it restarts from the last in-game save. If the player is saved on that map, they may also need to leave it and come back. **(call)**

### Your unsaved changes and a suggestion

They are kept apart, so neither can overwrite the other. **(call)**

- You can have unsaved changes on one person, and separately have adjusted any waiting suggestion.
- Opening a suggestion for the person you're editing sets your own changes aside. The editor says "Your changes are set aside". Reject, or close the review, and they come back.
- Approving asks first if your changes would be lost, and names them. It doesn't ask about changes the suggestion already contains with the same values.

## The chat

The rule: **you point, the agent answers in the same place.**

### 1. The chat knows what you're looking at

*Not in the prototype.*

When someone is picked on the map, the message box shows it as a chip. You can then write "make him tougher" with no name.

```
┌──────────────────────────────────────────┐
│ ◦ BRAM · Upper Deck                ×  │
│ Move him by the sign and make him tougher│
│ ⌖ Point                            Send  │
└──────────────────────────────────────────┘
```

- The chip follows what you pick. It is sent with the message, and the sent message shows it, so nothing goes to the agent unseen.
- × leaves it out until you pick something else. **(call)**
- With only a map open, the chip is the map.
- If you have unsaved changes, or have adjusted a suggestion, the chip says "with your changes" and sends them too. The agent then builds on what you see.

### 2. Point at things

*Not in the prototype.*

Press **Point** in the message box, or choose "Point on the map" after typing @. The pointer becomes a marker. Click a person or a square and a number appears in your text and on the map:

> Swap ① and ②, and put someone tough at ③

- The numbers stay on the map until the message is sent, or until you press Clear. Pointing at a number in the text lights the spot, and the reverse.
- Click and drag marks an area, such as "keep this path clear". **(call)**
- Deleting a number from the text removes its marker. Up to nine in one message. **(call)**
- Point is also on the map's own toolbar, because the points belong to the map. Someone who works only through Claude Code can place them there and clear them by hand. **(call)**
- Escape or Point again stops pointing. Point opens the map if it's closed.
- By keyboard, the arrow keys move the marker and Enter places it.
- Right-click on the map, or its menu key, offers "Ask about this". It adds the chip and moves you to the message box.

### 3. Ideas to start from

*Not in the prototype.*

With someone picked and an empty box, the chat offers up to three starters, such as "Move BRAM…", "Change how BRAM looks…" and "Change BRAM's party…". Choosing one fills the box and does not send it. They come from what can be changed on that record (a place, a picture, a group of members), so no screen has a Pokémon rule. **(call)**

### 4. The agent answers on the map

- A suggestion draws its result on the map with a clear, dashed outline, plus the old spot and the path.
- **The agent never changes who you have picked.** What it is looking at is kept separately. Otherwise your next "move him" could reach the wrong person. Today, Follow agent does replace the selection; for people on a map it no longer will. **(call)**
- With Follow agent on, looking at a person or square opens the map, not Records, and may switch to another map. It never does so while you have unsaved changes, are dragging or are pointing.
- **The camera moves only if Follow agent is on.** Otherwise a small arrow at the map's edge points to it. Moving the map by hand pauses following for that turn, with a "Back to agent" button. **(call)**
- While the agent works, whatever it is reading gets a quiet ring on the map. The chat shows it as a line you can select, such as "Looked at BRAM".
- Several waiting suggestions are all drawn. The one you're pointing at or reviewing is bright and the rest are faint.

### 5. The card

```
BRAM · Upper Deck                        Suggested
┌──────────────┐   On the map
│ ░╌╌╌╌╌▶ ♟    │     Place   [ 11, 7    ↺ 7, 7 ]
│   small map  │   In battle
└──────────────┘     Class   [ Boxer ↺ Porter ▾ ]
 Now → After         Level   [ 28         ↺ 21  ∓ ]
2 records, nothing saved yet
Show on map                      Reject [ Approve ]
```

- It is the outcomes card, with a small still picture of the spot. Selecting the picture is the same as **Show on map**.
- **Show on map** opens the map beside the chat, with the suggestion in the editor. Dragging the outline or choosing it on the map does the same. Picking the person themselves does not: it opens them as they are now, with a line saying a suggestion is waiting.
- **One place to approve.** While a review is open on the map, the card in the chat and the suggestion in Records both fold to one line, "Reviewing on the map". Closing the review brings them back, with any values you changed.
- Pointing at the card lights the person on the map, and the reverse.
- Someone who is only moved has no "In battle" part.

**Several people in one suggestion.** "Swap ① and ②" is one suggestion for two people. **(call)**

- The review lists everyone it changes at the top, such as "BRAM, Person 4, Person 9". Choosing one shows their values below. Previous and Next step through them.
- Every changed person is outlined on the map, and any of them can be dragged. Follow change fits all of them on this map.
- People on other maps are grouped by map in the list. Choosing one goes there.
- Approve says how many it covers: "Approve 3 people". It saves all of them, as one version. You can't approve only some, but you can ask the agent to leave one out.
- The card shows one picture per map, and up to three people before it folds, like the outcomes card.

### 6. Changing a suggestion

Two ways, and you can mix them:

- **By hand.** Drag the outline, or change a value. Approve becomes "Approve with edits", as today.
- **By asking.** "One square left" or "keep his look". The agent makes a new suggestion that replaces the old one. The outline slides from the old place to the new one, and the old card becomes one line: "Replaced by a newer suggestion".

Replacing is new. Today a second suggestion would leave two waiting. The suggest tools gain an optional "replaces" value. It works only on a suggestion that is still waiting, in the same project, and records which one took its place. The old one is only replaced if the new one is valid. **(call)**

If you adjusted the old one after sending your message, nothing switches by itself. The review says "A newer suggestion is ready", and you choose which to keep. **(call)**

**Suggestions last longer.** A suggestion lasts 24 hours, which leaves time to look, drag and discuss. (`main` already does this since the outcomes work.) The real protection stays: a suggestion can only be approved on the version it was made for. An expired one can still be replaced, but not approved. **(call)**

### 7. What the agent can use

| Need | How |
| --- | --- |
| Know who and where you mean | The chip and points are added to the end of your message with exact ids, like today's attached records |
| See the layout | A new read-only command, `map_look`: the map's size, which squares are open, solid or doorways, and every person, door and sign with its name, place and sight. It uses the latest version, or another if asked. Up to 128 by 128 squares a call, so every map in the supported game fits in one **(call)** |
| Check a change first | `change_preview`, from the outcomes work, including the notes about solid squares and doorways |
| Suggest it | `entity_batch_propose`, with position and trainer together |
| Show you something without changing it | `agent_focus`, with an optional square |
| Work from outside the app | `workspace_get` also returns the open map, what is picked and your current points. Claude Code or Codex can then understand "move him here" too |

`map_look` also supplies the app's own marks, names and sight lines, so you and the agent see the same facts.

`ui_navigate` opens a panel, also the map, while Follow agent is on, by the same rules as `agent_focus`. Agents are told to use `agent_focus` to show someone. **(call)**

The shared agent guidance from the outcomes work gains four lines:

1. If the message has a point or a picked person, use exactly that. Don't search by name.
2. Look at the map before choosing a square. Prefer open squares, and don't block a doorway.
3. Put a person's place and their trainer's changes in one suggestion.
4. When asked to adjust a waiting suggestion, replace it.

## How it works underneath

- **A place** is a new optional part of an outcome: which map, which fields are across and down, and an optional range. The outcomes design left room for this.
- **The map view** is a new optional part of the adapter contract: size, squares, and marks with a kind, a name, a place and a link to a record. A game without maps leaves it out, and the map and Point don't appear.
- **Map people become editable** for four values: sprite, across, down and sight. They sit at fixed positions in a 24-byte entry, so changing them overwrites bytes in place and needs no free space. Everything else on that record stays read-only.
- **The trainer link** becomes a real record link instead of two text values. The map reads those text values today and changes with it.
- **Map sprites** are another picture set, with their own format.
- **One shared state** holds the open map, what you picked, what the agent is looking at, the points, your unsaved changes and each suggestion's adjustments. These are separate values from step 2 on. Today a suggestion's adjustments live inside its card and are lost when it closes. The map, editor, chat and workspace snapshot read it. The message draft moves out of the chat pane so the map can add to it.

## When something can't be read

| Problem | What you see |
| --- | --- |
| Map names fail their check | "Map 0:16", as today |
| A map sprite can't be read | A plain marker. Everything else still works |
| Sight or turning isn't known | No sight line, and the number still in the editor |
| The trainer can't be found from the script | Only "On the map", with "This person's fight can't be read" |
| A suggestion is out of date | Its outline leaves the map. The card says why |
| A point's person changed or its map is gone when you send | The chip turns into a warning and is not sent |
| The built-in agent isn't set up | The chip and starters are hidden. The map, its Point button and suggestions from outside agents still work |

Each check stands alone. One failure never turns the map off.

## Order of work

Each step is useful alone. The prototype's motion code is a reference, not a base to copy.

1. **ADR and design language.** Places, map view, editable map people, replacing suggestions, and motion rules for the camera.
2. **See the map.** Names, sprites, marks, sight lines, the shared pick, the list and the camera. Nothing is editable yet.
3. **Edit beside the map.** The editor, dragging, arrow keys, notes, and one save for two records.
4. **Full window and motion.** The switch, the flight, the ghost and path, Fill, and reduced motion.
5. **The agent answers on the map.** `map_look`, focus with a square, outlines, the card's picture, Show on map, and guidance.
6. **Point.** The chip, numbered points, areas, Ask about this, starters, and the workspace snapshot for outside agents.
7. **Adjust by asking.** Replacing a suggestion, and sending your unsaved changes.

It isn't finished until step 7, because the chat was asked for as part of it.

## Checks

- **Only the intended bytes:** moving someone changes at most the four position bytes of their entry, and reading the map back gives the new place.
- **Together or not at all:** if the trainer's change is refused, the move isn't saved either.
- **Still verified:** after a move, the app still recognises the game and its maps.
- **Points are exact:** the ids sent for a chip, a person, a square and an area match what was clicked, at every zoom, beside and in full window.
- **Nothing hidden:** everything sent to the agent is visible on the sent message. Messages from before this change still open.
- **Replacing:** an invalid new suggestion leaves the old one waiting. A saved or rejected one can't be replaced.
- **One approval:** while reviewing on the map, neither the chat card nor Records has an Approve button.
- **Your pick is yours:** no agent action changes who is picked or what the chip says.
- **Nothing lost:** your unsaved changes come back after opening and rejecting a suggestion for the same person.
- **Time:** a suggestion can be approved an hour after it was made, and not once a newer version exists.
- **Camera:** with Follow agent off, no agent action moves it.
- **Game-agnostic:** a small made-up adapter with a map gets marks, moving, Point and suggestions with no change to screens or runtime. One without maps shows neither the map nor Point.
- **Keyboard:** pick, move, point, review and approve without a mouse.
- **Smooth:** on the supported game's largest map, at 1440×900 with the game running, 95 in 100 frames take under 16.7 ms while dragging, switching to full window and following. Measured in the real app. **(call)**
- **By hand:** a trainer on Khallil's own Emerald file, moved by drag and by asking, then seen in the game after Load this version.

## Facts this relies on

Checked in the code on 2026-12-22, at `11785b5`:

- The map draws white boxes, a click on the map only highlights, and all map fields are read-only.
- The app compares the number and location of map people with the original game, but not their contents. Moving someone doesn't break that check.
- `entity_batch_propose` takes edits to different kinds of record in one call. The app itself only uses `entity_propose`.
- Attached records travel as lines at the end of the message. The message draft lives inside the chat pane.
- `agent_focus` changes the selected record when Follow agent is on, and opens Records, not the map. Nothing in the app listens for `ui_navigate`. Both have changed since: see CRT-106.
- `workspace_get` returns the open panel and selected record, with nothing about the map.
- There is no way to replace a waiting suggestion.
- The running game keeps the version it loaded. `emu_reload_latest` starts the newest one from the last in-game save.

Checked read-only in a real game file on 2026-12-22. The values are kept out of the repository, as `AGENTS.md` asks:

- Map names, map sprites, their colours, who looks where and how far, doors and signs can all be read, and each has a check.
- Nobody starts outside their map. A few people start on solid squares.
- Some trainers belong to more than one person, and some maps share one list of people.
- Some sprites are picked while the game runs, and at least one sprite is stored too short to draw.

Not confirmed:

- That, after Load this version, someone saved on the map sees old positions until they enter it again. This is how the original game is understood to work. Test it in step 3.
- That the prototype is smooth. Its own work took 0.3 ms a frame, but the browser slowed the hidden page, so real frames weren't measured.

## Left to the builder

- Type, field and file names, beyond `map_look`.
- Zoom limits, dimming strength and exact spring choice for each movement.
- How the still picture in the card is made.
- How to split steps into pull requests and tickets. `CRT-054`, `CRT-056`, `CRT-062`, `CRT-067`, `CRT-069` and `CRT-071` are related drafts.
