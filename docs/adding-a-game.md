# Adding a game

Cartridge shows what an adapter tells it and draws the same screens for every game. You write one adapter. Records, chat cards and the agent's tools then work without any change.

A Gen 3 Pokémon game can use `Gen3Adapter`, so you write a profile in `src-tauri/profiles/` instead of code. Any other game needs a type that implements `GameAdapter` (`src-tauri/src/sdk/game.rs`).

Either way, Cartridge doesn't find it by itself. Add it to the `AdapterCatalog` in `src-tauri/src/lib.rs`. Load a profile there with `Gen3Adapter::from_toml`.

## Start with the smallest one

[`lamps.rs`](../src-tauri/tests/made_up/lamps.rs) is a whole adapter for a made-up game with two lamps and one value each. `src-tauri/tests/mcp_http.rs` runs it on every build. Copy it and change it.

It has the five things every adapter needs:

| Write this | So that |
| --- | --- |
| `match_rom` | Cartridge knows the game. Return `UNKNOWN_GAME` as the reason when it isn't yours. |
| `schemas` | Each kind of record has a name, and each value has a label. |
| `list_entities` | Records can list and find them by name. |
| `read_entity` | A record opens with its values. |
| `stage_edit` | A change becomes bytes. Refuse a bad value in words, such as "must be 0 to 3". |

## Then add what the game has

Everything here is optional, and each part works without the others. [`boats.rs`](../src-tauri/tests/made_up/boats.rs) has names, a title, pictures 32 dots wide and 48 tall, members and notes, and [`adding_a_game.rs`](../src-tauri/tests/adding_a_game.rs) takes it from names to an approved change. Emerald's profile has limits and groups too.

| Give this | A person sees | Without it |
| --- | --- | --- |
| Names: `name_list`, and `names` on the value | Words to choose from, such as "Warm" | The number |
| Title: `outcome.main.title` in `view_entity` | Now and After, headed by the title | With `outcome` but a blank title, the record's name in the list. With no `outcome`, only the values, each with its old value beside the new one |
| Picture: `picture`, and `outcome.main.picture` | The picture in Now and After. Any size works | The title alone |
| Members: `outcome.members` | A row for each one, with its own picture and details | The title and picture alone |
| Notes: `notes` | A sentence under the value it is about, and a button if it makes an offer | Nothing |
| Limits: `limits` in `view_entity` | A tighter range for this record, and why | The range in `constraints` |
| Groups: `group` and `short_label` on the value | Values under headings, with shorter labels | One list with full labels |

If a name or picture can't be read, leave that one out. The record still opens.

## Choose the words

Use the game's own words, and keep labels to one to three words. A `label` must make sense alone, as in "Party size". A `short_label` sits under its group's heading, so don't repeat the heading: "Size" under "Party".

## A game with no adapter

It can still be played. Its bytes can be read, and an agent can suggest changes to them. Records shows the reason `match_rom` gave, then what still works.
