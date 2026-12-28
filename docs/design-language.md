# Cartridge design language

Status: Canonical design language (2026-12-17), governed by [ADR-0006](adrs/ADR-0006-kbui-and-cartridge-cast-layer.md) and [ADR-0015](adrs/ADR-0015-play-controller.md).

Live samples: one page, "Cartridge design language". It reads its written rules from this file, so the two can't disagree. It uses a made-up game, not a real ROM.

## The idea

kbui makes buttons from solid resin: one light, a thin clear edge, real weight under a finger. Cartridge casts the same resin clear and puts the game inside it. **You can see into it.**

**Colour means decided.** The agent's suggestions arrive as clear cut glass with no colour. Approve one and the project's colour fills it.

| What you see | What it is in Cartridge |
| --- | --- |
| Clear glass | Something the agent has read or suggests. Nothing has changed yet. |
| Clear glass on the controller | The agent has the controls. |
| Colour filling it | The moment you approve. |
| A coloured layer | A saved revision. |
| Layers never come out | Undo adds a revision. History is append-only. |
| Something cast inside | The game's own art. |

## What we believe

Every rule in this document comes from one of these. When a rule is missing, start here.

1. **You can see into it.** Show what is really there: the game, the change, the bytes. Never a black box, never a made-up progress bar.
2. **Colour means decided.** Anything still open is clear. Colour arrives only when a person says yes.
3. **Nothing is lost.** Every change is a layer on top. Going back adds one. The original game is never touched.
4. **It sits in your hand.** Things you can press have weight and answer at once. Things you can't press stay flat.
5. **Quiet until it matters.** Your work fills the screen. The rarer the moment, the more it is allowed to do.

When two rules pull apart: readable wins, then honest, then quiet, then beautiful.

## What stays kbui, and what Cartridge adds

| kbui says | Cartridge keeps | Cartridge adds |
| --- | --- | --- |
| Matte stone is for reading | Yes. Chalk `#f5f6f8` and graphite `#17191d` | Nothing |
| Resin is for touch | Yes. Ordinary buttons are kbui's own | See-through resin, only for the game and its values |
| Glass is for things on top | Yes. Dialogs and the command palette | Cut glass, for what the agent suggests |
| One light, one edge, one set of springs | Yes. Same 10° light and timings | Clear and filled states |

## The cartridge is the project

It is not a logo. It sits in a dock under the game, beside the controller and about a quarter as wide as the deck, and how it looks tells you where your work stands. It only moves when the project does.

| Part | What it is |
| --- | --- |
| Window | The game's own art, in a stepped frame |
| Ridges | The last six revisions, newest at the top. The same on both sides. Fine cuts mean you made it, one line of split light means the agent did |
| Traces | One runs from the contacts to each ridge, seen through the shell. They are lit while the current build is running |
| Foot | Gold contacts. If you can see them, a newer build is waiting |

**Every detail says something, or it goes.** No screws, vents, warning text or fake wear. The ridges look like stacked layers, not keys, because you can't press them one by one.

**Detail follows size.** The shell's shape, window, ridges and contacts always draw. The traces, the fine cuts and the parting line fade out below about 200px wide and are gone by 105px. The 88px version never shows them.

Five moments, each tied to something the app already reports:

| Moment | Cause | What you see | Spring |
| --- | --- | --- | --- |
| Open | `project.opened` | The parts close up, the project's colour crosses the shell, it drops into the dock | Settle, then Land |
| Offer | `proposal.created` | A clear sheet slides out of the top. It isn't in yet | Arrive |
| Take in | `revision.committed` | Colour fills the sheet, it goes inside, a new ridge pushes the others down one notch. The cartridge lifts, because the running game is now out of date | Settle, then Land |
| Seat | The new build is loaded | It presses into the dock, the latches slide down, the dock's lights come on, and light runs up the traces to every ridge | Land |
| Look inside | The user presses it | It opens into its parts | Settle |

- `proposal.rejected`, or a suggestion that is out of date: the clear sheet lifts away (Arrive) and fades (Settle). It never goes inside.
- The agent reads a record: one clear sheet slides part of the way out for each record (Arrive), three at most. After that, each new record nudges them. They close into one when it makes a suggestion, and go back when its turn ends without one.
- Several suggestions wait as one sheet. Approving one that makes a new version puts the others out of date, so no sheet comes back for them.
- `agent.focus`: the cartridge and its sheets do not react. It can fire too often. Follow agent handles it in the editor.
- A failed build: the cartridge stays up. Words say why. No shake, no red glow.

**Look inside is a map of the project.** Each part is a button.

| Part | Goes to |
| --- | --- |
| Project (the shell) | Name and colour |
| Suggested (clear sheet, only when one is waiting) | The suggestions to review |
| Loaded now (the art) | The build in the emulator |
| Versions (the stack) | Spreads into single layers: the last six, with older ones kept together |
| Original game (the board and its chip) | The untouched ROM and its bytes |

Pointing at a part raises everything above it, so you can see it.

It opens in the middle of the window and returns to its dock. The running game does not pause. Escape goes back one level, and focus returns to where it was.

### The dock

The dock is stone, because it belongs to the room and not the project. It changes only when the cartridge moves.

| Part | What it does |
| --- | --- |
| Posts | Hold the shell. Their tops fall at its 10°, so the two look cut for each other |
| Springs | One for each gold contact, at the same spacing. Seen only while the cartridge is out |
| Key | A block in the middle that meets the gap in the contacts, so the cartridge lines itself up |
| Latches | Halfway: a newer build is waiting. Down: it is running |
| Lights | One for each contact. They come on from the middle out while the build runs |
| Rail | Dips a little as the cartridge or the controller lands, then comes back |

It is drawn in the cartridge's own units: 246 wide, posts 27 above the line where the foot disappears, base 31 below it. At 88px the fine step around the edge fades out. The posts, latches and lights stay.

### The controller

The controller sits to the right of the dock and is joined to it by ten traces, one for each button. It answers two questions at a glance: who is playing, and what they are pressing.

| Part | What it says |
| --- | --- |
| Body | The project's colour while you play. Clear while the agent plays |
| Keys | A held key sinks and fills with light: film for you, white for the agent |
| Traces | Light runs from the pressed key to the cartridge, because that is where the press goes |
| Round key | A person or a robot. Press it to swap, or drag the controller sideways |

Select and Start are a small minus and plus, side by side, level with the middle of the D-pad. The round key sits centred above them.

- **Only real presses light a key.** They come from the player's own input and from `emu.input`. Nothing is guessed or replayed.
- **Pressing takes over at once.** There is no lift. The colour spreads from the key you pressed, and that press already counts.
- **Words sit under it, never on it.** They name who is playing and which buttons are held, beside a button that says what it does. On the stone under the dock, they say how many records the agent has read or how many suggestions wait.

### On the iPhone

The iPhone draws the same cartridge, dock and controller, at the size of your hands. Exact places are in the [iPhone design](superpowers/specs/2026-12-24-iphone-companion-design.md#the-approved-look). Everything above still holds, except:

| Part | On the iPhone |
| --- | --- |
| Dock | Between the game and the keys, so the traces run up to it. Sideways it is small and rests on the controller's body instead of the stone |
| Round key | Shows the tray's mark and opens the tray. Upright it is centred under the dock, midway between the minus and plus traces. Sideways it is centred under R |
| Minus and plus | Upright they sit side by side at the bottom. Sideways they split, one each side of the game |
| Words | Beside the dock when upright. Sideways has no room, so there are none |
| Controls | System controls on a black panel over the game, quiet beside the controller. Buttons over the game are white words on the body's solid teal, so they can be read over any picture. A controller's place is an outline in the lead, never colour alone |
| A real controller attached | The keys sink into the stone, and only then does the game move. When it is unplugged, the game moves clear before the keys rise |
| The cartridge | A thumb can pull it out or press a waiting version in. It resists: a finger travels 2.2 times as far as it does. Past 60% of the way it seats, and before that it springs back |

- **Approving is a hold.** Hold for 0.4 seconds and the 10° line crosses the whole suggestion, with colour behind it. Let go early and it runs back and nothing changes. Rejecting is an ordinary press.
- **The shelf shows every game** as its own cartridge, in its own colour, lying on stone. The one you pick travels to the dock and lands.

## Shape

Every shape is flat, symmetric and round-cornered. The only slant is 10°: the light, the reflection, the filling line and the cartridge's shoulders.

| Shape | Who has it |
| --- | --- |
| The cartridge outline: two shoulders falling at 10°, ridged sides and a narrower foot | Only the project: the cartridge, its parts, the mark |
| The window: a plain 3:2 picture | Only the game's picture, such as a saved moment |
| The slab: four equal corners | Values, switches, the handoff. Buttons are kbui's slab |
| The stone: flat and matte | Panels, lists, forms. It never lifts or shines |

The cartridge is drawn in a box 192 wide by 124 high. The top is level for the middle 112, then falls at 10° on both sides. The foot is 144 wide and 20 high. The window is 117 by 78, which is the game's own 3:2. Corners are 8 outside and 4 on the window. Its name is 20px. It scales as one object, and everything inside keeps the outline, inset by 5.

## Material

A casting has a clear jacket (2.6px), a coloured body and something set inside it. Light passes through and colours the stone below. That replaces most of the grey drop shadow.

| State | Looks | Means |
| --- | --- | --- |
| Clear | Colourless slab, 6px cut edges, light splitting into colour only at those edges | Suggested, not applied |
| Filling | One straight line crosses, 10° off vertical, with the project's colour behind it | Approved, being saved |
| Set | Coloured, thin crisp edge | Saved |
| Sealed | Deep colour, no shine | Read only |
| Frosted | The clear slab gone milky | Out of date: the game changed after the suggestion |

Clear and set differ in edge and brightness, not only in hue. Every state also needs a word or an icon.

Values in the Records panel are compact rows on stone. A value takes the casting's colour only once it is changed. Your edit fills before it is saved, so the footer says in words whether it is.

### How surfaces are lit

The cartridge and the dock should look made, not drawn. Six rules do that.

1. **One light.** A wide soft light, 10° off vertical, from above. Edges that face it catch it. Edges that face away go dark. An outline that glows evenly all round is wrong.
2. **Edges are rounded, not outlined.** The cartridge's edge is a moulded radius that grows with it, from 2 to 6.5px. Shading shows the edge. A line doesn't.
3. **Faces have grain.** The cartridge is satin on its face and polished on its edge. The dock is fine matte stone. Grain stays under 1px and never sits over the game's picture or text.
4. **Parts shade each other.** It is darker where two parts meet. The window's thickness throws a shadow on the picture. The shell's colour lands on the dock beside it.
5. **Repeated parts share one reflection.** It sweeps across all the contacts, so no two look copied.
6. **New, not worn.** No scratches, dust, fingerprints or dents. Those would be made up.

On screens made of stone, depth has four steps. Each says what you can do with a thing.

| Depth | Means | Who has it |
| --- | --- | --- |
| Well | Set into the stone | The stage a result stands on, a picture's frame |
| Rest | Lies on the stone | A suggestion card, a saved card |
| Raised | You can press this | A value or part being pointed at or focused, a picture in the chooser |
| Over | On top of everything | Lists, menus, the picture chooser, the command palette |

A value nobody has touched is flat until you point at it. A changed one is a casting, in Records and in the result alike: clear, set or frosted, with the same cut edges.

Nothing bulges, drips or blends. Every piece is a precise slab that fits flush against its neighbour with a 4px gap. An earlier draft used wet lime resin for suggestions. It was dropped because it looked like slime.

Castings cannot refract what is behind them on the page. A web view gives the shader no access to that. Anything seen inside is drawn in on purpose.

## Colour

Each project has one **scheme**. Everything in it is worked out from one lead hue, so a scheme nobody has drawn yet still belongs.

### The rules

1. **One colour leads.** Buttons, values and focus only use the lead. The other hues stay inside the cartridge, on ridges and contacts. Roughly 90% of a screen is stone, text and the game, 8% is the lead, 2% is ridges and metal.
2. **Light is warm, shadow is cool.** Film leans 14° towards yellow (90). Deep leans 16° towards blue (275). That makes it look lit instead of only lighter.
3. **Each scheme has its own depth.** Body lightness sits between 0.38 and 0.49. Depth helps separate hues that look alike to a colour-blind person, and the top end still carries white text.
4. **Never past what the screen can show.** Strength is capped at 96% of the hue's sRGB limit at that lightness. Going past it bends the hue.
5. **Revisions travel.** Ridges walk along an arc and back over twelve revisions. Neighbours alternate light (0.83) and dark (0.72), so they can be counted without seeing colour. A revision keeps its colour for good.
6. **Metal answers.** The contacts are copper (45), gold (80) or silver (250), whichever is nearest the opposite side of the wheel. A little of the opposite makes the lead look richer. Smoke uses gold.
7. **The room stays grey.** Stone is never tinted. People judge sprite and tile colours here, and a tinted surround would shift them. A picture's state goes on its frame, never on or behind the art. A map you work on is the one exception: see [The map](#the-map).
8. **The agent has no colour.** Clear glass fits every scheme. That covers what it reads, what it suggests and, on the controller, its turn to play.
9. **Filled means the lead. Outlined means a status.** Success, warning and danger stay kbui's colours, drawn as an outline, an icon and a word. Amber sits very close to kbui's warning and Pine close to its success, so a filled status would be mistaken for the lead. This includes Delete: outlined, never a filled red block.

| Thickness | OKLCH lightness, chroma | Used for |
| --- | --- | --- |
| Film | 0.80, 0.115 | Edges, focus rings, coloured text on graphite |
| Body | 0.38 to 0.49, 0.155 | Buttons, values, the cartridge. White text sits here |
| Deep | 0.27, 0.085 | Frames, recesses, sealed values |

Chroma is multiplied by the scheme's strength, then capped by rule 4. The scheme feeds kbui's accent and action tokens, so kbui's buttons change with it.

### The eight schemes

| Scheme | Lead hue | Strength | Depth | Ridge arc | Metal | Built on | Feels like |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Lagoon | 202 | 1 | 0.485 | -34 to 44 | Copper | Neighbours | Shallow water running into deep |
| Cobalt | 262 | 1.12 | 0.46 | -44 to 28 | Gold | Opposites | Cold blue against gold. The house colour |
| Aurora | 284 | 1 | 0.385 | -108 to 46 | Gold | Wide arc | A night sky, sea green to pink |
| Violet | 306 | 1 | 0.49 | -40 to 28 | Gold | Neighbours | Pink light, blue shadow |
| Plum | 342 | 0.9 | 0.42 | -76 to 6 | Gold | Wide arc | The end of a sunset, cooling to blue |
| Amber | 62 | 1 | 0.49 | -16 to 30 | Silver | Opposites | Lamplight with cold silver |
| Pine | 155 | 0.8 | 0.40 | -6 to 60 | Copper | Opposites | Deep green with copper |
| Smoke | 262 | 0.12 | 0.44 | none | Gold | One tone | Light and dark only. No game loaded |

### Making a scheme from a game

This is the rule. It is not built yet.

1. Find the most common hue in the game's art, weighted by strength. Ignore greys.
2. If it falls between 350 and 40, move it to the nearest open hue. That range is kbui's danger colour, and Approve must never look like Delete.
3. Take depth from how dark the art is overall, kept inside 0.38 to 0.49. If unsure, use 0.46.
4. Point the ridge arc at the art's second hue. Keep the whole arc between 45° and 155° wide. If there is no second hue, use -36 to 36.
5. The metal follows from rule 6.
6. If the art has no clear hue, use Smoke.

The user can always pick one of the eight instead.

A new named scheme must be at least 8 apart from every other lead in OKLab (×100), give white text 6:1 on flat body colour, and have a reason to exist that isn't "another blue".

## Measurements

Every value comes from these lists. Nothing is set by eye.

| | Scale |
| --- | --- |
| Corners | 4 mark (tags), 8 control (buttons, inputs), 14 value (values, panels, layers), 24 object (dialogs, large panels) |
| Space | 4, 8, 12, 16, 24, 32, 48, 72 |
| Text size | 14, 16, 20, 28, 56 (40 on narrow windows) |
| Weight | 400, 600, 800 |
| Line height | 1 on castings, 1.1 headings, 1.5 everything else |

- 4, 8 and 14 are kbui's own corners. 24 is Cartridge's one addition.
- Where one shape sits inside another, the outer corner is the inner corner plus the gap. The handoff track is 14 + 8 = 22.
- kbui's internal button padding (10 and 14) is left alone.

**Type** is Recursive, one family with three voices:

| Voice | Setting | Used for |
| --- | --- | --- |
| Names | Casual | Headings, buttons, labels on castings |
| Reads | Half casual | Sentences, forms, lists |
| Counts | Casual and monospaced | Values, revisions, addresses |

It is open source (OFL) and must ship with the app, because the app works offline.

## Movement

Something moves because it was touched, changed or handed over. Then it stops. Nothing idles.

**The rarer it is, the bigger it moves.**

| How often | What happens | How far it moves | Examples |
| --- | --- | --- | --- |
| Constantly | Nothing | 0 | Typing, scrolling, the byte grid, the game |
| Every few seconds | It answers your finger | Up to 4px | Pointing, pressing, selecting |
| Many times an hour | It changes where it is | Its own width | Approving a value, adding a layer |
| A few times an hour | It travels | Up to its own size | Loading a build, handing over the controls |
| Once or twice a session | The whole object performs | The whole panel | Opening a project, looking inside |

Six laws:

1. It says something. If you can't name what changed, it doesn't move.
2. It never makes you wait. The work is saved before the movement starts, and you can keep typing.
3. One big movement at a time. The sheet goes in, then the cartridge lifts.
4. It catches up. Several changes at once move once, to the final state.
5. You can catch it. Reverse it halfway and it keeps its speed.
6. Words say it too. With motion off, nothing is lost.

Every movement uses one of kbui's four springs. kbui ships them as fixed curves. Cartridge runs them as real springs, so a movement can be caught halfway or reversed and keeps its speed.

| Spring | kbui token | Frequency, damping | Used for |
| --- | --- | --- | --- |
| Press | `spring-press`, 320ms | 40.25, 0.69 | Anything under a finger, rejecting, closing |
| Arrive | `spring-engage`, 360ms | 29.25, 0.835 | Suggestions, menus, dialogs, light under the pointer |
| Land | `spring-snap`, 400ms | 26.75, 0.795 | Cartridge, handoff, tabs, selections |
| Settle | `spring-exhale`, 640ms | 13.25, 0.93 | Filling, layers, colour changes, light fading |

Each matches kbui's published curve to within 0.3%.

| Surface | Under the pointer | Pressed | Changing |
| --- | --- | --- | --- |
| Buttons, switches, tabs | kbui's light follows | Sinks, Press | Selection slides, Land |
| Values, cartridge, chips | Light follows, Arrive | Sinks, Press | Fills or seats, Settle and Land |
| Rows and layers | Highlight glides, Arrive | As a button | Neighbours make room together, Settle |
| A record's result | A part and its value light together, Arrive | Sinks, Press | After slides out from Now, Arrive, and back into it, Press. Only once this edit is saved does it take Now's place, Settle |
| A fact | It and its value light together, Arrive | Sinks, Press | What it is now stays put, and what it becomes takes a plate, Settle. The first change scrolls into view, as the list keeps its height, and an edge fades while there is more past it |
| A value that changes again | None | None | Only its words or picture swap, up to 4px the way the number went, Arrive |
| Suggestion card | None | None | Slides in, Arrive. Turned down, it lifts away, Arrive, and fades, Settle. Out of date, its clear parts turn milky together, Settle. Above a record it lifts away instead, unless it holds edits that aren't saved, is still saving, or says why that failed |
| Picture chooser | Cell rises, Arrive | Cell sinks, Press | The chosen cell's mark slides, Land |
| A refused value | None | None | The reason arrives under it, Arrive, and the rows below make room. No shake, no flash |
| Menus, dialogs, palette | None | None | Open with Arrive, close with Press |
| Side panel, emulator, activity log | None | None | Slide from their own edge with Arrive while the chat makes room |
| The map filling the window | None | None | The panel grows over the game while the chat and the editor glide to float on it, all with one Settle, and back the same way. In a narrow window, where the panel lies over the chat, the chat fades out under it and then in where it floats. What you look at stays in the middle. The chat keeps what you were reading at the top, or stays at its end. A window too small to show more this way doesn't offer it |
| Someone picked on a map | None | None | A copy of their sprite shrinks into their name in the editor, Arrive, and is gone. It is only a drawing, and is taken away at once when the pick or the window changes, when their name moves, and when motion is reduced |
| A change on a map that ends | None | None | Saved, the project's colour fills whoever it was with the 10° edge, then the ghost and path fade. Discarded, they walk back along the path while it fades. All Settle, and nothing waits for it |
| What the agent reads on a map | None | None | A thin ring comes round them and goes when the turn ends, Arrive. Someone else gets a new ring, and nothing pulses |
| A suggestion on a map | The one pointed at gets bright, Arrive | None | Its outline and path come, and go once it is out of date or expired, Arrive. New values on its card put it on another square at once. The map stays where it is, and nothing waits for it |
| Panels being resized | Handle lights, Arrive | Follows the pointer exactly | Double-click reset, Land |
| The whole window | None | None | Project colour flows across everything, Settle |
| Forms, text, byte grid, the game | None | None | Never animated |

Three rules keep a movement from getting in the way:

- The page is in its new state before anything moves. Only the drawing catches up, so typing, saving and focus never wait.
- What leaves is only a drawing. It can't be pressed, focused or read out.
- Old words are gone before new ones show in the same place.

Four movements belong to Cartridge:

- **Fill.** A suggestion slides out of the value it would change. Approve it, colour fills it, the seam closes and it slides home. The new number travels with it.
- **Layer.** A revision is laid on top. Older layers thin out and their rows move with them. Inside the cartridge, the stack spreads so each layer can be picked.
- **Carry.** The controller is whoever is playing. It lifts, one 10° line crosses it and takes the colour away or brings it back, and it lands. Press the round key or drag it. Settle for the line, Land for the lift.
- **Seat.** The cartridge lifts when a newer revision exists, and presses in to load it. Its other moments are listed under "The cartridge is the project".

With reduced motion, everything goes straight to its end state.

## The map

The map is the game's art that you also work on. Here, and only here, marks are drawn over the art, because a place can't be shown on a frame.

**The camera.**

- There is one camera and one spring. A new target bends the movement under way and never restarts it.
- It rests only at half-step zooms, so pixels stay sharp.
- It moves only when you ask or when it is following. The agent moves it only while Follow agent is on. Otherwise a small arrow at the map's edge points to what it means, and a line over the map names it. Another map is only named.
- **Whole map** fits the map. **Follow change** fits the old place, the new place and the sight line in the space no panel covers, and dims the rest. Now and After are one picture, so switching between them moves only the person. In a review it fits everyone the suggestion changes on this map. It waits while someone is dragged, comes no closer than 3x, and is off with nobody picked and no review. A map still on its way when someone is grabbed stops there until they are let go. Turned off where only the whole map fits the change, it gives way to Whole map. Moving or zooming by hand turns following off until you ask again.

**The agent on the map.** It never changes who is picked. While you follow it, the map makes the smallest move that brings what it means into view, at the zoom you have. Whole map stays whole, and Follow change holds. It moves nothing while you have changes that aren't saved, drag, or rest the pointer on the map, and opens no other map while someone is picked. What would replace the map panel or its map, so a record, a panel or another map, waits while the pointer is anywhere over that panel. In full window it waits over the chat too, as that moves when full window ends. Fingers count until the last one is lifted and the click of its tap has come. Moving the map yourself pauses following until **Back to agent**, your next message or the agent opening the map again after you closed it. The map says so only when there is something to go back to. **Back to agent** goes to the place that line names. With no place to name, the line names the record or panel it opens instead. If you keep editing when asked, the pause and the way back stay. What the agent meant stays after its turn, and goes with your next message or a new chat. The line that names it lets the pointer through to the map, except on its button.

A thin, round ring marks what it last read. A pick is a box, a path is dotted and a suggestion is dashed, so each has its own shape as well as its colour.

**Ghost and path.** A moved person leaves a ghost on the old square, joined to the new one by a dotted path. They say what changed, so they stay with motion off. On a save or approval, colour fills first, then the ghost and path leave. On a discard, the person goes back along the path.

**A suggestion on a map** is a clear, dashed outline where it would put someone, with the ghost and path. The ghost is how they would look there, as they still stand on the old square. The point of the path is empty, where that of your own change is filled. Someone who changes without moving is outlined where they stand, and someone it takes away is struck out. It goes around every other box on that square, and two on one square lie around each other. However many there are, no more than two boxes are drawn there, and the button of whoever it is about says how many ask for the same. It arrives with Arrive, as its card arrives in the chat. Several are all drawn, bright for the one you point at or review and faint for the rest. Pointing at the person counts as much as at the outline, and everyone in one suggestion lights together. Pointing at someone on a card, or having the keyboard there, gives their outline on the map a wider line too, and pointing at them on the map puts a line around them on the card. In a review of several, whoever is shown has the wider line. An outline opens its review with a click, or with a drag that also moves it. Whoever is under it comes first, except that a drag in a review always takes the reviewed one, and nobody else. With several on one square, each click opens the next, and a double click stays with the first. A second finger puts back whoever is being dragged and zooms instead. The finger that stays after that moves the map. Approve pressed while an outline is held only puts it back, so nothing is saved that the map doesn't show. While it is being saved or rejected, its outlines stay where they are. An out-of-date one leaves the map, and its card says why. What you save yourself is never drawn as one.

**One place to approve.** While a review is open on the map, the suggestion's card in the chat and in Records folds to one line: "Reviewing on the map". Neither line has an Approve button. Closing the review brings them back, with any values you changed. **Show on map** on the card opens it, in the place of the editor. Whoever is picked stays picked and your own unsaved changes are set aside, with half-typed text and all, until it closes. Picking someone shows them as they are and ends it, with a line that says a suggestion is waiting. It also ends when the map closes or gives way to another tool or to a map you choose yourself. When the suggestion is settled, out of date or expired, it closes by itself and says why. What was half typed in it isn't kept. A drag, the arrow keys on the map and the number boxes all change the same values of the suggestion, and never your own unsaved ones. A drag changes them when it is dropped, and wins over a number that was being typed. Escape first ends a drag, then the review, then full window.

**Your own changes and a newer suggestion.** While your own changes wait behind a review, it says "Your changes are set aside". Approving asks first only if the suggestion removes a value you changed on the map, and names it. Any other change of yours stays unsaved on top of the new version, so it isn't asked about.

When a newer suggestion replaces the one under review, the review goes on with it. The outline slides from the old place to the new one with Land, and jumps there with reduced motion. The review says "This is a newer suggestion", and the old card becomes one line in the chat. If the newer one is on another map, the map stays and the review offers **Show on map**.

It doesn't go on by itself if you changed the older one and no message told the agent. Half-typed text and an outline you hold count too. Then the review says "A newer suggestion is ready", and **Keep this one** or **Take the newer one** takes the place of Reject and Approve. Both wait until you decide, also if you close the review, and a card in the chat or Records that you changed waits in the same way. Approving the older one saves what you see as one version, and then rejects the newer one. If the save fails, the newer one still waits. A message counts as told once its turn ends without failing.

**Several people in one suggestion.** A person and the record behind them are one, and a record two people share is listed with the first. A card shows three people before it folds. A review lists everyone at the top, map by map, and shows the values of one of them below. **Previous** and **Next** go through them, and so does a click or a drag on an outline. The arrow keys on the map move the one that is shown, and nobody while the map has no outline for them. Going on to someone else puts back an outline that is still held. Choosing someone on another map opens that map, and the review goes on there with everything you changed. Closing it goes back to whoever you had picked before, with your own unsaved changes. Half-typed text of yours can't come along to another map, so that asks first and says that only what is half typed is lost. The title counts people as the button does, and names someone it is all about. Someone whose map can't be drawn is still listed, and so is someone your edits put back, marked "no change". Under the map the list is one row that scrolls sideways, beside **Previous** and **Next**, so that the values of whoever is shown fit in view. On a small or low window only a slim row with **Reject** and **Approve** stays in view below them, and a value reached with Tab scrolls clear of it. Once more than one person changes, the button says how many: "Approve 3 people", with "and 1 record" for what belongs to nobody and "with edits" once you changed something. It always saves everything listed as one version.

**Pointing.** **Point** turns a click into a numbered marker on a person or a square, and a drag across squares into a dashed rectangular area, up to nine. By keyboard, arrow keys move a visible square cursor, Enter places a point or commits an area, and Shift with arrows stretches an area. While pointing is on the cursor is a cross, and clicks or drags never pick, move or open anyone. Scrolling, pinching and zoom buttons still move and zoom the map, and the agent leaves it alone. Escape cancels an active area drag or stretch first, then ends pointing before it closes anything else. A marker is a white disc with a dark edge, so it shows on any art. It hangs over someone's head and goes where they go, sits on the corner of a dashed area, or rests its tip in the middle of a square. Two on one square stand side by side. Pointing at a marker or area lights its number in the bar and composer, and the reverse. Right-click or the menu key on a person or mark offers **Ask about this** in a menu when the built-in agent is set up, picking them and moving to the message box. The markers are drawn over everything else, and nothing pulses.

The text of the message says which points there are: the number is written at the caret, and deleting it takes the marker away. Undo brings both back. Taking a point away on the map takes its number out of the text. Without the built-in agent, points are only on the map and stay until **Clear points**. The line that lists them is above the map, so it covers no square. Where the map covers the message, **Back to message** leads back to it.

**A small picture of the map** is at the top of a card in the chat, one for each map with someone it shows. It has the same outlines, ghosts and paths as the map, stands still, and changes only with the suggestion's values. Choosing it opens the review on that map, and once the suggestion is approved or out of date the same picture stays, but can't be opened. Its name says which map it is and who changes there. A map that can't be drawn has no picture, and the card works without it. A suggestion for nobody on a map has none.

With reduced motion, the camera and people jump to where they end up.

## Components

| kbui as it is | kbui, extended | New in Cartridge |
| --- | --- | --- |
| Button, Input, Select, Switch, Popover, NumberField | Clear and sealed states for any field | Core sample (revisions) |
| Tabs, Dialog, panel handle | Combobox, styled to match Select until kbui does | The cartridge, its dock and its five moments |
| Glass, for the command palette | | Look inside, with the spreading stack |
| | | Scheme picker |
| | | The controller |

Worth adding to kbui itself: the cast material, filled and clear, a token for a softer dark shadow, and single choice in ToggleGroup. Keep them in Cartridge until they have proved themselves here.

## Direct Action Naming & Tooltip Standard

Start actions with a verb. Write “Refresh”, “Find record” or “Reduce motion”. Use the plain word on screen: record, version, suggestion, restore, load. Names such as Seat, Offer and Core sample stay in this document and the code. Give every icon-only button an `aria-label` that names the action.

Use `ActionTooltip` (kbui’s `Tooltip`) for icons, shortcuts and reasons a feature is unavailable. Skip hints that repeat a clear label. Keep essential instructions visible. Check keyboard focus and hover, and avoid native `title` hints.

## Making something new

This document can't cover everything. Answer five questions in order.

1. **What is it?** To read: stone. To press: kbui's resin. A value or the game: cast. An unchanged value in Records: stone. On top of everything: kbui's glass.
2. **Is it decided?** Yes, or your own unsaved edit: the project's colour. Not yet: clear. Can't be changed: sealed. Too old: frosted.
3. **Is it the project itself?** Yes: the cartridge outline. No: four equal corners, picked by size from 4, 8, 14 and 24.
4. **How often does it happen?** Find its row in the movement table. That sets how far it moves and which spring.
5. **What does it say?** A name, a sentence or a count. Pick that voice, then say the state in words too.

Worked examples. Only the last needed new rules: compact rows, and state on a picture's frame.

| New thing | Answer |
| --- | --- |
| A saved moment in the game | It is the game, so it is cast in the window's shape. Not the whole project, so no ridges or contacts. It appears where it is and stays put. |
| The agent repaints map tiles | Undecided, so the tiles are clear. One approval is one line that crosses all of them together. |
| Comparing two revisions | Revisions are layers, so the stack parts where you choose. Settle. |
| A build fails | Nothing was loaded, so the cartridge stays up. Words say what to fix. |
| A record's outcome | What the record looks like in the game, on stone, with its values in rows below. Change one and it splits into Now and After at the same height. Frames and values are clear for the agent and filled for you. A team with pictures stands side by side. Anything else is facts: one line for each thing, its name once, then what it is now and after. A fact that stays the same is one quiet value with no arrow |
| A suggestion no record covers | The agent's sentence is the heading, and small text says Cartridge can't check it or the names. Numbers are facts in the well, "From the game". Parts that aren't numbers go below it, under "The agent also says". Bytes stay behind "Show bytes", closed at first |

Everyday states follow the same beliefs:

| State | Treatment |
| --- | --- |
| Empty | Stone, one sentence and the next action. No illustration |
| Loading, under a second | Nothing |
| Loading, longer | Words, with a real count when there is one. The 10° line shows progress only when the amount is known |
| Error, warning, success | kbui's colours as an outline, an icon and words. Never a filled block |
| Disabled | kbui's own. Never clear, because clear means the agent |
| Focus | kbui's ring in the project's colour |

Before it ships:

- Cover the colour. Can you still tell what state it is in?
- Cover the words. Can you still tell what it is?
- Turn motion off. Is anything lost?
- Put it beside the cartridge. Same light, same edge, same corners?
- Use it fifty times. Is it still out of your way?
- Did it need a new rule? Then change this document first, so the next person has it.

## Brand

**The mark** is the cartridge's outline with the window cut out and four ridges a side. Under 32px it drops the ridges. In the app it takes the project's colour: body on chalk, film on graphite. Everywhere else it is Cobalt, or one flat ink.

- Keep a quarter of its width clear on every side.
- Never smaller than 16px. Never tilted, outlined or mirrored.
- The name is set beside it in the Names voice, weight 800.
- No game's logo or art, and no console maker's name, logo or colours, goes with it.

The shape should feel familiar without being any real cartridge. Wide, ridged and gold-footed is the familiar part. The falling shoulders, the window and the live ridges are ours. Have someone check the mark before it is used publicly.

**How it talks.** Like a good workshop partner: says what happened, says what's next, then stops.

| Say | Not |
| --- | --- |
| Revision 9 is ready to load | Build completed successfully! |
| The agent suggests 14 | AI-powered recommendation |
| Back to r6, saved as r10 | Undo successful |
| This game isn't supported yet. You can still read and play it. | Error: unknown profile |
| Nothing is waiting | You're all caught up! |

## Where to hold back

1. One cartridge on screen. It moves from its dock to the middle and back. The iPhone's shelf is the only place a second one shows.
2. Cast a value only where it can change, and in Records only once it has. Labels, lists and tables stay on stone.
3. No sentences on resin. A name or a number, then stop.
4. Clear means the agent: what it reads or suggests, or its turn on the controller. Never disabled, never decoration.
5. Only the game's own art goes inside. It stays on the user's machine and never enters this repository.
6. Everything must work flat, as solid colour, when WebGL is missing.

## Approaches considered

| | Trade-off |
| --- | --- |
| **kbui plus a small cast layer (recommended)** | Keeps kbui's behaviour and accessibility. Adds three small shaders to maintain, one each for castings, the dock and the controller. |
| kbui with only a colour change | Least work. Looks like any other kbui app. |
| A separate Cartridge component set | Most freedom. Rebuilds focus, dialog and select behaviour kbui already has. |

## Tickets

| Ticket | Change |
| --- | --- |
| CRT-029 | Now "Adopt kbui 0.15 and the Cartridge theme": tokens, the colour rules and eight schemes, measurements, springs and Recursive. Needs ADR-0006 and a `THIRD_PARTY_LICENSES.md` entry. Moved from M3 to M2, ahead of CRT-009, 010, 011 and 023. |
| CRT-033, new | The cast material: its shader, five states and the flat fallback. M2, after CRT-029. |
| CRT-034, new | The cartridge and its dock. M2, after CRT-033. |
| CRT-035, new | Picking a scheme from the game's art, and the scheme picker. M2, after CRT-034. |
| CRT-036, new | The moments, driven by `StudioEvent`. M3, after CRT-034 and CRT-025. |
| CRT-037, new | The opened cartridge as project navigation, and the spreading stack. M3, after CRT-036. |
| CRT-009, CRT-011 | Suggested values are clear, approval fills them. |
| CRT-010, CRT-023 | Depend on CRT-029. Both stay on stone. |
| CRT-013 | Use the handoff slab for who is playing. |
| CRT-025 | Use the cartridge and its dock to load the latest revision, in place of the stale badge. Cmd+R still works. |
| CRT-028 | Use kbui's Dialog and Switch. |
| CRT-030 | Use kbui's panel handle. It works in percentages, so convert the pixel limits. |
| CRT-031 | Uses the four springs in place of its 110 to 180ms limit, with the surface table above as its acceptance list. Its limits on shaders and spring libraries now read: two small shaders, about 40 lines of spring code, no new dependency for either. |

CRT-011 covers the revision timeline. It should use the core sample or the spreading stack, not a third design.

## Checked

On one Mac, on the sample page only:

- Text on castings is at least 4.67:1 in all eight schemes, both themes, with the pointer's light on it. Text on clear glass is at least 6.4:1.
- 60 fps in a native macOS web view. Opening a project, offering, taking in, looking inside and spreading the stack had at most one frame over 25ms in a seven-second run. Switching schemes every 0.7s with the cartridge open ran at 55 to 59 fps, the worst frame 43ms.
- The two closest leads are 8.4 apart in OKLab (×100), Lagoon and Smoke. Simulated colour blindness brings the closest pair to 3.1 (red-blind), 2.3 (green-blind) and 3.7 (blue-blind), so a scheme is always named too.
- Neighbouring ridges differ by at least 1.44:1 in brightness in every scheme.
- 120 random fast clicks across the five moments: no errors, and it still worked correctly afterwards.
- Reversing a movement midway slows it and turns it round, with no jump.
- The moments, the parts and the stack work from the keyboard. Escape goes back one level, and focus returns to the cartridge.
- Reduced motion skips to the end state of all five moments.
- Corners, text sizes, weights and line heights were read back from the browser. All of Cartridge's are on the lists above.
- No sideways scrolling at 390, 720 or 1280px wide.

In Records and on suggestion cards, with made-up games:

- Text is at least 6.1:1 in all eight schemes on the dark theme. With the light values and chalk stone it is at least 4.9:1. The app itself only shows the dark theme.
- Changing one value 40 times, 70ms apart, on a record with six members: at most one frame over 25ms in Chromium at 60 fps. After followed within 110ms.
- The same in a macOS web view: After followed within 135ms and no frame took longer than 51ms. Low Power Mode held it to 30 fps, so 60 fps there is still to be checked.
- The result keeps its height when it splits, at 280, 380 and 480px, with two members and with six.
- A result with facts stays in view in windows 720px and taller, and leaves the values half of the pane. Its list gives way first and scrolls to the latest change, then its large picture. A team whose pictures alone take more than that scrolls away. Checked at 720, 800, 900 and 1000px, with 280 and 380px panels, mouse and touch.
- An answer that takes over a second is marked "updating…" and what it was is muted. A quicker one changes nothing on the way.

## Not checked

- Windows, a screen reader, and the flat fallback beyond a solid colour.
- The real emulator running beside castings.
- Making a scheme from real game art. The rule is written, not built.
- The eight schemes with colour-blind people. The numbers come from a simulation.
- Motion on the surfaces the page only describes: menus, dialogs, tabs and resizable panels.
- A 0.3s pause seen once when changing project colour in an earlier version. It did not come back in the last three runs, and its cause is unknown.
- Projects with very many revisions. The samples only went up to 12.

Cartridge UI is developed in lockstep with `@kb.ui/*` `0.15` (co-released cutting edge); `CRT-029` targets `@kb.ui/*` `0.15` directly rather than pinning `0.14.2`.
