# Show what a change does: record outcomes

Date: 2026-12-22. Status: approved by the owner, once the wireframe was made sleeker. That pass changed the layout sections below.

Items marked **(call)** were decided by the author of this document, not by the owner.

## Intent

When a value changes, you should see what it points to and what the result looks like, before anything is saved. It should look and work the same whether you make the change in the Records panel or the agent suggests it in the chat. It must work from what the game's adapter describes, so no screen knows about Pokémon.

Today the Records panel shows trainer SAWYER as large boxes of raw numbers: Trainer Class `2`, Trainer Sprite `0`, Encounter Music / Gender `11`. The chat's suggestion card shows the same raw numbers. Neither tells you that `2` means Hiker, or what the trainer will look like.

What the owner asked for, in order:

1. Show the sprite before and after, with the changed values.
2. Make it intuitive and game-agnostic, for editing by hand, and let the agent show an interactive before and after.
3. In the Records panel, for your edits or the agent's, show the outcome based on what the record's values map to.

## What success looks like

Open SAWYER in Records:

- The top shows the trainer's picture, "HIKER SAWYER", and Geodude at level 21. Selecting any of them opens the value behind it.
- Class reads "Hiker". Its number, `2`, is under Technical details.
- Choosing Black Belt splits the top into **Now** and **After** at once. The picture stays the Hiker, and a note offers the Black Belt picture.
- Nothing is saved until Save.

Ask the agent to "turn Sawyer into a fighter":

- A card appears in the chat with the same pictures, names and controls, with a light edge instead of a filled colour.
- You can change its values before approving, and After follows.

## Goals

- One block, the result with its values, is used in the Records panel, the chat card, and the suggestion bar inside Records.
- Every value with a known meaning shows its name. Raw numbers are one step away, under Technical details.
- After is worked out by the same code that saves the change, so it can't disagree with the saved result.
- Suggestions covering several records keep each record and value. Today they only say "Changes 5 bytes in 3 places".
- The built-in agent and outside agents (Claude Code, Codex) both get this with no extra setup.

## Non-goals

- Showing how much harder a fight gets, or any play result. This shows how a change looks.
- Importing or drawing new art (`CRT-055`, `CRT-066`).
- Growing a party past its current size (`CRT-052`).
- Editing raw bytes by hand. The Bytes panel stays read-only. **(call)**
- Comparing several alternatives in one card. The agent can make separate suggestions. **(call)**
- Records other than trainers in the first version. Maps and map events are read-only today.
- Trainer items, AI settings, held items and moves. They aren't in the profile today.

## Anti-goals

It has failed, even if it works, when:

- A picture or name is shown that the app couldn't verify in this game file.
- After shows something that saving doesn't produce.
- A screen, the runtime or an agent tool contains a Pokémon-specific rule.
- The panel gets slower or taller to use than today's.

## Constraints

- Only `src-tauri/src/runtime/` changes project state. Previewing changes nothing.
- `src-tauri/src/sdk/` depends only on `serde` and `std`.
- Pokémon layouts live in `profiles/*.toml`. Profiles reject unknown keys, so new keys need matching code.
- No retail art, game text or ROMs in the repository. Short labels written for a profile, like today's field labels, are allowed. **(call)** Tests use clean-room fixtures.
- The look follows `docs/design-language.md`. The changes it needs are listed below.
- The adapter contract and profile format change, so this needs **a new ADR** before code. It extends ADR-0003 and must fit ADR-0010.

## Approaches

### How the before and after is created

| Way | Trade-off |
| --- | --- |
| **1. The agent names the change, Cartridge draws it** (chosen) | Now and After come from the game file. The agent can only show layouts Cartridge supports. |
| 2. The agent arranges ready-made parts | More freedom, more to build, and results vary by model. |
| 3. The agent writes its own page | Could show a result that isn't true, and runs agent-written code in the app. |

Way 1 was recommended twice. The owner approved the panel after being told the design assumed it.

### How it looks

- **One block in both places** (chosen): the result, then the values that make it. The Records panel stacks them. The chat card puts them side by side when there is room.
- **A different layout for the chat card**, with one row per changed subject. This was the earlier choice. In the wireframe it meant learning two layouts for one job, and its edges didn't line up.
- One picture with a switch was dropped because it never shows both at once.

## How it works

### 1. A value says what it points to

A field can carry a link. There are four kinds, and all are optional:

| Link | Means | Emerald example |
| --- | --- | --- |
| Name list | Each number has a name | Class `2` is Hiker. Species `74` is Geodude |
| Picture | Each number has a picture | Sprite `0` is the Hiker picture |
| Record | It names another record | An NPC's trainer. Uses the existing `EntityRef` type |
| Part | It is some bits of a stored number | Bit 7 of the music byte is gender. The rest is music |

One field can have both a name list and a picture.

**Name lists** come from the game file where it holds them (class names, species names). Otherwise the profile supplies them. Music names and gender come from the profile. Trainer pictures have no names in the game file, so the profile supplies short labels. **(call)**

**Names and pictures come from the version being shown**, not from the original game. If an imported patch renamed Hiker, you see the new name, because that is what the game will show. **(call)**

**Capitals.** Emerald stores names in capitals. A profile can ask for a list to be shown in title case, which gives "Hiker" in the lists as in the approved mockup. Only names that are entirely capitals are changed. Outcome titles keep the game's own capitals, as in "HIKER SAWYER". Agents get the same names the screen shows. **(call)**

**Unreadable letters.** The current text reader silently drops letters it doesn't know, which would show a wrong name. For name lists it must either read the letter (♂, ♀, PK, MN) or treat that one name as unknown.

**Parts** appear as separate fields. `encounter_music_gender` becomes `encounter_music` and `gender`. When both change together they must produce one patch for the shared byte, and changing one must leave the other's bits alone. The old field stays readable but can't be edited, and sits under "Technical details". That keeps older suggestions and the Changes panel working: they show its raw name and number, and an older suggestion can still be approved as it is. **(call)**

**Repeated names.** Emerald has two classes called Cooltrainer and many unused species called "?". A list adds the number to any name that appears more than once, as in "Cooltrainer (48)". **(call)**

**A number not in its list** shows as the number with "Unknown". It is kept unless changed.

### 2. A record says what it adds up to

A table can describe its outcome: a main subject, and a list of members. Each has an optional picture, a title and short detail lines. Every piece lists the fields that drive it, so the panel can highlight it.

For Emerald trainers:

- **Main:** picture from Trainer Sprite, title from class name then trainer name.
- **Members:** one per party slot, with the species picture, species name and "Lv 21".

The profile declares this. The adapter fills it in. The screen only draws it.

**Notes** are short facts about the change, also declared in the profile. The first one appears when the class changed and the picture didn't: "Still the Hiker picture." A note never blocks saving.

A note can offer one value to use instead, as in "Use Black Belt". The adapter works it out by counting: the picture most trainers of that class have in this version of the game. With no trainers of that class, or a tie, the note has no offer. **(call)**

### 3. Limits come from this record, not only the table

Party Size allows 1 to 6 today, and Save then fails for anything above the current size. The adapter must report this record's real limit and the reason. For SAWYER that is a maximum of 1, "Parties can't grow yet". The limit is the party's current size, even if you made it smaller earlier.

If only one choice is possible, show it as text with the reason.

### 4. Previewing a change

A new read-only command, `change_preview`, takes a project, the expected version, and one or more record edits. It takes the same edits as `entity_batch_propose`.

For each record it returns the values, outcome and limits before and after, plus notes and any reason the edit can't be made.

- It stages the edits with the existing adapter code, applies them to a copy in memory, and reads the record back. Nothing is stored and no suggestion is made.
- With no edits for a record it returns only the current state, so opening a record uses the same command.
- It can read any saved version, not only the latest. An approved, out-of-date or older card is worked out again from the version it was made for, so outcomes are never stored with suggestions. **(call)** Making a suggestion still needs the latest version, as today.
- An edit that can't be made returns the reason for that record. The screen keeps the last good After and shows the reason beside the value.
- The screen asks after a short pause in typing or dragging, and ignores answers that arrive out of order. Aim for After to update within 150 ms of the last change. **(call)** Reading, hashing and verifying the game happens on every call today and may cost more than the copy, so check a version once and remember the result. Measure this early in step 3.

**Pictures travel separately.** The preview names each picture. A second read-only command returns its pixels as binary, following ADR-0004's zero-JSON approach. It takes many pictures at once, because opening the picture chooser needs 93 and each call reads the whole game. The app caches by game version and picture. Agents get the picture's name, not its pixels, and the picture command isn't offered to them. **(call)** It can't be an ordinary registry command, because those return JSON.

### 5. Suggestions keep their detail

Suggestions made with `entity_batch_propose` will also store the list of record edits, next to the byte patches. This is an added optional field, so suggestions already stored still open. The patches remain what gets saved.

The Changes panel lists changed fields by reading committed suggestions. It must read the new detail too and show names. **(call)**

Suggestions with no record detail say what will be different in the game. This is what unknown games get.

- The agent has to give one sentence for what a person will notice, and a name for each part. The card says Cartridge can't check them.
- A part marked as a number shows as a fact, Now → After. Now is read from the game and After from the bytes to be saved, never from the agent's words. Other parts go in a group of their own, "The agent also says", with their name and "Changes". None can be edited in the card. **(call)**
- "Show bytes" starts closed. It holds the bytes before and after, up to 64, with a count of the rest.
- A suggestion saved before this says "This suggestion doesn't say what it changes."
- If the bytes would change a value people can edit in a record, the agent is told which one and pointed to `entity_propose`. If they would stop Cartridge from recognising the game, they are refused as well.
- A suggestion for a version that doesn't exist is refused, whatever kind it is.
- The agent's words can't hold arrows in a name, characters that turn text around, or only characters nobody can see. Older ones that do are kept apart from Cartridge's own words.
- A card stays in its place in the chat once it is approved or turned down, even if it was waiting when the project opened.

### 6. The agent

**No separate "show" tool.** Making a suggestion already puts an interactive card in the chat and changes nothing, so the existing suggest tools do the showing. **(call)** This is simpler than the "show this change" tool described earlier in the conversation.

The agent gains:

- **`change_preview`**, so it can check names, limits and notes before suggesting.
- **Names in the records it reads**, so it can answer "what class is Sawyer?" and choose by name.
- **Short guidance**, given to the built-in agent as instructions and to outside agents through MCP's `instructions` field. Both use one shared text. Neither gets any today.

The guidance says, in this order:

1. When someone asks for a change, or what a change would look like, preview it, then suggest it. The app shows the before and after.
2. Put related changes in one suggestion.
3. Use the names the tools return. Don't guess what a number means.
4. Say in one sentence what will look different. Don't repeat the card's values.
5. If a note or limit applies, say so.

## What you see

Both places use the same block: the result, then the values that make it. The wireframe in `wireframes/record-outcomes/` shows it working.

### The result

- **Before any change** there is one picture, with "Select anything to change it" above it. **(call)**
- **After a change** the same space splits into Now → After. Its height stays the same, so nothing below it moves.
- **Selecting a part opens its value.** The picture opens the picture chooser, the title opens Class, and so on. Pointing at a part highlights its value, and pointing at a value highlights its part. Keyboard focus does the same. **(call)**
- In After, changed parts are bright and unchanged parts are grey.

### The values

- Every row is 36 px high: the label, then a control that reaches the right edge. All four kinds of control share the same text edge and arrow.
- An unchanged value has no box until you point at it or focus it.
- A changed value shows its old value inside the control, as "↺ Hiker". Selecting that puts it back. It sits inside so that the buttons never move while you use them. **(call)**
- Focusing a searchable value selects its text, so typing starts a new search.
- Lists of more than about 15 choices can be searched.
- Pictures are chosen from a grid of pictures, not a list of names. **(call)**
- A note sits under the value it is about.
- Groups and their order come from the profile. A limit that leaves no choice goes in the group's heading ("1 of 1, can't grow yet") instead of taking a row.

### Records panel

```
‹ SAWYER                Trainer 1 · Original
┌───────────────────────────────────────────┐
│     Now             →          After      │
│  [ picture ]                [ picture ]   │
│  HIKER SAWYER            BLACK BELT SAWYER│
│  ▪ Geodude  Lv 21        ▪ Geodude  Lv 21 │
└───────────────────────────────────────────┘
In battle
  Class     [ Black Belt         ↺ Hiker  ▾ ]
  Picture     Hiker                       ▾
              Still the Hiker picture. Use Black Belt
When they spot you
  Music       Hiker                       ▾
  Gender      Male                        ▾
Party                  1 of 1, can't grow yet
  Species     Geodude                     ▾
  Level       21                         − +

Technical details                         ▾
─────────────────────────────────────────────
1 change, not saved        Discard  [ Save ]
```

- The footer stays in view. Discard and Save appear only when something has changed.
- Technical details, closed at first, holds the raw numbers, Party Flags in words, the Party Pointer and the raw music/gender number. **(call)**
- The result stays in view when there is room, and scrolls away in a short window. **(call)**
- A record type with no outcome shows only its values.
- If the agent has a suggestion waiting for this record, it appears above the values as it does today, using the same block. If it covers other records too, they are all shown, with this one first, because Approve saves the whole suggestion. **(call)**
- Approving a suggestion while you have unsaved edits asks first, as today, because the new version resets them.

### Chat card

```
SAWYER                                              Suggested
   Now        →       After        In battle
[ picture ]        [ picture ]       Class   [ Black Belt ↺ Hiker ▾ ]
HIKER SAWYER    BLACK BELT SAWYER    Picture [ Black Belt ↺ Hiker ▾ ]
▪ Geodude Lv 21  ▪ Machop Lv 28    Party
                                     Species [ Machop ↺ Geodude   ▾ ]
                                     Level   [ 28     ↺ 21      − + ]
─────────────────────────────────────────────────────────────
4 changes, nothing saved yet                  Reject [ Approve ]
```

- Only the values the suggestion changes are listed.
- Below 600 px of card width the values go under the result.
- Several records in one suggestion get one block each, under the record's name. More than three start folded, with a count.
- Changing a value turns Approve into "Approve with edits". This works as today, and now covers suggestions with several records.
- After approval the card stays as the record of what changed. "Now" becomes "Before", and values become plain filled labels with "was Hiker" at the right.
- An out-of-date suggestion can't be edited or approved, and says why.
- Open record stays on the card, as today. The wireframe leaves it out.

### Wording, colour and movement

- A light, colourless edge means the agent suggested it. The project's colour fill means saved, or your own edit. The footer says in words whether it is saved.
- On pictures, only the frame changes. The picture always sits on neutral grey, so its colours aren't shifted.
- Pictures are drawn at whole-number sizes with hard pixel edges.
- Pictures swap at once. Approving uses the existing Fill movement on values and frames.
- Pictures have text descriptions ("After: Black Belt"). Changes to After are announced politely, once the value settles.
- Everything works with WebGL missing and motion reduced.

**Components**, tried in a throwaway wireframe with the app's real ones:

| Part | Component |
| --- | --- |
| Number, short list | kbui `NumberField`, `Select`, using their existing `surfaceState`: `proposed` for the agent, `committed` for your edit |
| Long list | kbui `Combobox`. It needs the fixes below |
| Picture chooser | kbui `Popover` holding a grid of picture buttons |
| Result, value row, picture | New in Cartridge |

`Combobox` in kbui 0.15 has five faults the wireframe works around with local styles:

- It has no `surfaceState`.
- Its Clear button can't be turned off, and these values must always be set.
- Its small text and its arrow don't match `Select`'s.
- It shows a tick beside every option, not only the chosen one.
- It grows slightly while its list is open, which moves the rows below.

They are best fixed in kbui. The local styles work until then.

kbui tints `proposed` slightly. Here it must be colourless, because clear means the agent.

**Design language changes**, made in `docs/design-language.md` first:

- Values in the Records panel are compact rows on stone. A value takes the casting's colour only once it is changed.
- The rule for pictures above: state goes on the frame, never on or behind the art.
- A worked example for a record's outcome.

## When something can't be read

Never guess. Each link stands alone, so one failure doesn't hide the rest.

| Problem | What you see |
| --- | --- |
| A name list fails its check | The raw number, as today |
| A picture can't be read | The outcome without that picture |
| Both fail | A panel of plain values |
| The game isn't recognised | No Records, as today. Suggestions say what changes, in the agent's words, with numbers read from the game |
| Previewing fails | The reason, and After marked "Can't show this yet". The normal rules for Save still apply |

Name and picture tables need their own checks in the profile, like the existing signature checks. Their locations were confirmed on 2026-12-22 and are listed under "Facts this relies on".

These checks ask whether the table is where the profile says and has the right shape. They don't compare its contents with the original, so your own edits don't make it fail. **(call)**

They must also be separate from today's profile checks. If one of those fails, all Records disappear. If a name or picture check fails, only that link turns off.

## Order of work

Each step is useful alone and can be its own pull request or small stack.

1. **ADR and design language.** Links, outcomes, notes, profile format, and stored suggestion detail.
2. **Names and limits.** Links in the adapter contract, Emerald name lists, music and gender split, real limits, and compact rows in Records.
3. **Outcome without pictures.** `change_preview`, titles and party in Records and the chat card, suggestions with several records, and agent guidance.
4. **Pictures.** Trainer and species pictures. The tile decompression and palette code already in the Gen 3 map reader should move to the shared GBA layer and be reused.
5. **What changes, then bytes before and after** for suggestions without record detail.

The feature isn't finished until step 4, because pictures were the first thing asked for.

Species pictures use the front picture's first frame. **(call)**

## Checks

- **Agrees with saving:** for each kind of field, After from a preview equals the record read back after saving the same edit.
- **Changes nothing:** a preview leaves versions, suggestions and stored files as they were.
- **Shared byte:** changing music keeps gender, changing gender keeps music, and changing both makes one patch.
- **Fails safely:** a damaged name or picture table gives raw numbers or no picture, never a wrong one.
- **Game-agnostic:** a small made-up, non-Pokémon adapter in tests gets names, a picture and an outcome with no change to screens or runtime.
- **Old suggestions:** ones stored before this change still open and can be approved.
- **After approval:** the card still shows the right Now and After once newer versions exist.
- **Renamed in a patch:** a project whose class names were changed shows the changed names.
- **Order:** a late answer to an older edit never replaces a newer After.
- **By hand:** SAWYER on a real Emerald 1.0 file, in both the Records panel and the chat, at 280, 380 and 480 px widths, by keyboard, and with motion reduced.

## Facts this relies on

Checked in the code on 2026-12-22, at the current `origin/main`:

- The profile lists trainer class, music/gender and sprite as plain numbers.
- `entity_batch_propose` stores no record detail. `entity_propose` does.
- The backend refuses to grow a party without moving it, but the panel offers up to 6.
- The Gen 3 map reader can already decompress tiles and decode palettes.
- The built-in agent sends no system instructions, and the MCP `initialize` reply has none.
- The Bytes panel is read-only.
- The Changes panel skips suggestions without record detail, so changes to several records are missing from its field list.
- The web side's field types don't include `EntityRef` yet.

Checked in a real English Emerald 1.0 file, read-only, on 2026-12-22. Every entry in each table had the expected shape, and the order matches `pret/pokeemerald`:

| Table | Location | Shape |
| --- | --- | --- |
| Class names | `0x30FCD4` | 66 names of 13 bytes, ending where trainers begin |
| Species names | `0x3185C8` | 412 names of 11 bytes, starting where trainers end |
| Trainer pictures, palettes | `0x305654`, `0x30593C` | 93 entries of 8 bytes, numbered in order |
| Species pictures, palettes | `0x30A18C`, `0x303678` | 412 entries of 8 bytes, numbered in order |

- Pictures are 64 by 64. A species picture holds two or more frames, so only the first 2,048 bytes are used.
- The size written in a picture's table entry is not reliable. Six trainer pictures and every species picture unpack to a different size.
- Most Hikers (22) use picture 0, and most Black Belts (20) use picture 11. Six classes have a tie, so their note has no offer.

Checked in `pret/pokeemerald`: SAWYER is class 2 (Hiker), picture 0 (Hiker), music 11 (Hiker), male, with one level 21 Geodude. Gender is bit 7 of the music byte.

## Room for the map work

Added after approval, at the request of the session working on the map. The owner has not reviewed it. The map has no approved design, and none of this is built here. Map events stay read-only in this version. The ADR should not rule these out:

| The map needs | Does it fit? |
| --- | --- |
| Links and outcomes on map events | Yes. The view types work for any record type. Map events have their own profile section, so it needs its own link settings later. |
| Small map sprites as well as battle pictures | Yes, as another picture set. They are stored differently, so each set names its format. This version has one format. Their location is not confirmed. |
| Fields that together mean a place, or a range around it | Yes, as a later optional part of an outcome. It covers several fields, so it can't be a link on one field. The four kinds of link are a starting list, not a closed one. |
| One outcome that covers two records | Yes. A part of an outcome can later name the record it comes from. With no name, it means this record. |
| Many small sprites in one call | Already covered: up to 128 pictures from one set, each with its own size. |

One rule is needed now: in a preview, every After is read once all the edits are applied. A record with no edits of its own still shows what the other edits do to it.

Left to the map work:

- Making map events editable.
- A character's trainer is stored today as two text values, not an `EntityRef`. The map screen reads those, so changing them must update it too.
- Several characters can share one trainer. Editing that trainer changes all of them, and the screen should say so.

## Left to the builder

- Exact type, field and file names, beyond `change_preview`.
- How the preview avoids copying the whole game file on every change, if it needs to.
- The pause length, cache size and how pictures are encoded.
- How to split each step into pull requests under the repository's size limit, and the ticket numbers.
