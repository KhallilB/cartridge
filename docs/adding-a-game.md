# Adding a game

Cartridge shows what an adapter tells it and draws the same screens for every game. You write one adapter. Records, chat cards and the agent's tools then work without any change.

A Gen 3 Pokémon game can use `Gen3Adapter`, so you write a profile in `src-tauri/profiles/` instead of code. Any other game needs a type that implements `GameAdapter` (`src-tauri/src/sdk/game.rs`).

Only Game Boy Advance games open for now, so the game has to be a `.gba` file.

Either way, Cartridge doesn't find an adapter by itself. Add it to the `AdapterCatalog` in `src-tauri/src/lib.rs`. Load a profile there with `Gen3Adapter::from_toml`.

## Start with the smallest one

[`lamps.rs`](../src-tauri/tests/made_up/lamps.rs) is a whole adapter for a made-up game with two lamps and one value each. `src-tauri/tests/mcp_http.rs` runs it on every build. Copy it and change it.

It has the five things every adapter needs:

| Write this | So that |
| --- | --- |
| `match_rom` | Cartridge knows the game. Return `UNKNOWN_GAME` as the reason when it isn't yours. Match what no edit changes, such as the game code, never the whole file's hash: every saved version is matched again. |
| `schemas` | Each kind of record has a name, and each value has a label. |
| `list_entities` | Records can list and find them by name. |
| `read_entity` | A record opens with its values. |
| `stage_edit` | A change becomes bytes. Refuse a bad value in words, such as "must be 0 to 3". |

## Then add what the game has

Everything here is optional, and each part works without the others. [`boats.rs`](../src-tauri/tests/made_up/boats.rs) has names, a title, pictures 32 dots wide and 48 tall, members and notes, and [`adding_a_game.rs`](../src-tauri/tests/adding_a_game.rs) takes it from names to an approved change. [`guild.rs`](../src-tauri/tests/made_up/guild.rs) has stats instead of a team, some below zero. [`crew.rs`](../src-tauri/tests/made_up/crew.rs) adds repeating members with `MemberSchema`, gear slots, scaled numbers, a bitset, a gapless skills list with details, worked-out readiness, unavailable states, and a growable crew. [`racing.rs`](../src-tauri/tests/made_up/racing.rs) has no team or stats screen at all: a driver and car with an ordered parts list, negative `I8`/`I16`/`I32` handling numbers, a 16-bit bitfield flag, and worked-out lap balance. Emerald's profile has limits and groups too.

| Give this | A person sees | Without it |
| --- | --- | --- |
| Names: `name_list`, and `names` on the value | Words to choose from, such as "Warm" | The number |
| Name details: `detail` on `NameEntry` | Secondary text in pickers, and searchable via `entity_names` `query` | The name alone |
| Title: `outcome.main.title` in `view_entity` | Now and After, headed by the title | With `outcome` but a blank title, the record's name in the list. With no `outcome`, only the values, each with its old value beside the new one |
| Picture: `picture`, and `outcome.main.picture` | The picture in Now and After. Any size works | The title alone |
| Members: `outcome.members` | A team side by side when they have pictures. One line for each when they don't | The title and picture alone |
| Repeating members: `members` (`MemberSchema`) on `EntitySchema`, `member_group`, and `OutcomePiece.summary` | One open member at a time when a member has more than two values, lists, derived values, or unavailable fields, with sub-groups in `groups` order and a one-line `summary` when closed | Flat rows grouped by member |
| Notes: `notes` | A sentence under the value it is about, and a button if it makes an offer | Nothing |
| Limits: `limits` in `view_entity` | A tighter range for this record, and why | The range in `constraints` |
| Groups: `group` and `short_label` on the value | Values under headings, with shorter labels | One list with full labels |
| Availability: `availability` (`FieldAvailability`) in `view_entity` | Muted matte-stone rows with your plain `reason` for `CanBeStored` or `NotStored` values; edits are refused | Every present value is treated as `Stored` |
| Worked-out values: `derived` (`DerivedValue`) in `view_entity` | A quiet matte-stone block that updates live in Now and After, with `decided_by` (`ValueOrigin`) links | Nothing |

If a name or picture can't be read, leave that one out. The record still opens.

## Choose a kind for each value

| In the game | Use |
| --- | --- |
| A number | `U8`, `U16` or `U32`. `I8`, `I16` or `I32` if it can go below zero, as a bonus of -5 or a suspension offset of -42,000 does |
| A number that stands for something | The same, with `names` on the value. Names are for numbers from 0 up |
| A number on a wider stored scale | `ScaledInt` (`storage`, `raw_max`, `display_max`). Read both `raw` and `display` (`None` if `raw > raw_max`); callers send `display` and unchanged raw bytes stay untouched |
| Yes or no | `Bool`. Each flag in a byte or 16/32-bit word is a value of its own |
| Several flags in one word | `Bitset` (`bits`, with optional `min_selected` and `max_selected`). Undeclared bits stay untouched |
| An ordered list of choices or numbers | `List` (`item_type`, `item_constraints`, `min_len`, `max_len`, plus optional `empty_value`, `gapless`, `unique`). Nested lists aren't allowed |
| One of a few words | `Enum` |
| Words | `Text` |
| An address, or bytes nobody has worked out | `Pointer` or `Bytes` |

Give every number a `min` and `max`. Cartridge checks them for people and agents before `stage_edit` sees the value. A number with `names` stops at its list's last entry, or the game would read past its own list. Set `readonly` on a value nobody should change, and Cartridge refuses to change it. If a record sets its own range in `limits`, Cartridge checks that one instead, as the record is saved. A change that would loosen a limit doesn't loosen it for the other values changed with it, and one that would tighten a limit tightens it for them. A value the record already holds is never out of range, but a change that only puts such values back is refused, as it changes nothing.

**Two values in one byte or word.** `stage_edit` gets every change to a record at once. Start from the byte or 16/32-bit word in the game, put each change into it, and return one patch (as `racing.rs` does for its 16-bit flags word). Two patches for one byte would lose a change.

**Values that only make sense together.** Offer one value with a name for each choice that works, such as "Copper hook, 28 days", and write all of its bytes. Don't leave people to find the pairs that crash the game.

## Say what a change does

`view_entity` is called for the game as it is and as it would be. Return what a player would notice, worked out from the bytes, not the bytes themselves. A trade that gives 28 Nerve and a bonus of 6 is "34". The bonus is already in the values below, so a detail that only repeats it says nothing new.

- **A team or stats.** Members with pictures are shown as a team, side by side and numbered, because their order matters. Members without pictures are shown as facts: `Pace 35 → 7`. The title is what the stat is called, the first detail is how much there is of it, and any others are smaller beside it.
- **A main piece with two or more details** shows them as facts too.
- **`label`** on a detail says what its text is about: `label` "Pace", `text` "35". Use it whenever the text means little alone. "Lasts 28 days" needs none. Leave it out of a stat's first detail, as its title already says it.
- **`field`** on a part is the value that pressing it opens. It is also how Now and After are matched, so give it whenever one value is behind the part. A label is used next, then its place. A stat's title can leave `field` out or give the same one as its first detail. With a different one, the title counts as a value of its own, as the name of a team's member can be.
- **`names` in the same view** holds the name of each named value in the record (for a named `List`, join the chosen names with `", "`). Return it as well as `name_list`: agents and suggestions read it.
- **`notes`** gets the game with the change already made. What was there before is only in the `before` record.

## Repeating members, honest states, and worked-out values

- **Repeating members (`MemberSchema`).** Put `members` on `EntitySchema` with `label`, `item_label`, `min_count`, `max_count`, optional `count_field`, and `groups` in the order you want sub-groups shown. Give each member field its `member` index and `member_group`. Simple 1–2 value members stay flat; richer members automatically use a one-open-at-a-time accordion.
- **Three honest states (`FieldAvailability`).** Omit stored fields from `RecordView.availability` (they default to `Stored`). Report a field the game supports but this record's layout doesn't store yet as `CanBeStored { reason, enable_action }`, and a value the binary format never stores as `NotStored { reason }`. Screens draw both on matte stone, and previews and proposals refuse edits to them with your `reason`.
- **Worked-out values (`DerivedValue`).** Return computed facts in `RecordView.derived` with a stable `id`, `label`, `value`, optional `items`, optional `member` and `group`, plain `reason`, and `decided_by` origins (`ValueOrigin::Field` to focus a field on this record, or `ValueOrigin::Record` to jump to another record). Because `view_entity` runs on both the old and new bytes, worked-out values update live in Now and After.

Both [`crew.rs`](../src-tauri/tests/made_up/crew.rs) and [`racing.rs`](../src-tauri/tests/made_up/racing.rs) exercise these contracts end to end in [`adding_a_game.rs`](../src-tauri/tests/adding_a_game.rs) and [`otherGames.test.tsx`](../src/outcome/otherGames.test.tsx).

## Say where values are stored

`locate_fields` gets some places in the game and returns the values stored there, with their records. An agent that compares two versions then reads "Pace bonus, from -5 to -7". You can leave it out: changes are then listed as bytes, and everything else still works.

Leave out a place you aren't sure of. Set `stored` to false for bytes that can change a value but don't hold it, such as one that turns it off.

To test it, change some values, save, and compare the two versions with `rom_diff`. Each value should be in `fields.changes`, and `fields.unnamed` should be empty. [`adding_a_game.rs`](../src-tauri/tests/adding_a_game.rs) does this for two numbers below zero in [`guild.rs`](../src-tauri/tests/made_up/guild.rs).

## Choose the words

Use the game's own words, and keep labels to one to three words. A `label` must make sense alone, as in "Party size". A `short_label` sits under its group's heading, so don't repeat the heading: "Size" under "Party".

If two names in a list are the same, Cartridge puts each one's number after it, "Courier (2)", for people and agents alike. Give the plain name, "Courier", in both `name_list` and `names`, and never add the number yourself.

In an outcome, a part that opens the value and says just its name gets the number too. Any other words there are yours, so tell two such choices apart yourself. If both say "Trade Courier", changing one to the other looks like no change.

## A game with no adapter

It can still be played. Its bytes can be read, and an agent can suggest changes with `changes_propose`. It has to say in one sentence what a person will notice, and name each part it changes. When a part is one whole number, Cartridge reads what it is now from the game and shows it before and after. Parts that aren't numbers are listed apart, as what the agent says. It can't check the sentence or the names, and says so. A name can't have an arrow in it, as it would look like something Cartridge read. The bytes stay behind "Show bytes".

Once a game has an adapter, `changes_propose` refuses a change to any value people can edit in a record, and names the value. That includes a value the record doesn't have yet, if `stage_edit` can add it. If it can't, bytes may add the value, but only within its limits. Bytes may also take a value away. No suggestion of any kind is taken if the adapter wouldn't recognise the game after it, as that would take every record away. Nothing more is needed for that than the adapter itself.

Without an adapter, Records shows the reason `match_rom` gave, then what still works.
