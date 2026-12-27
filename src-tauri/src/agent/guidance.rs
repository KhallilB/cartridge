//! What every agent is told: the built-in one as instructions, outside ones through MCP.

pub const GUIDANCE: &str = "\
When someone asks for a change, or what a change would look like, call change_preview, then make the suggestion. Cartridge shows them the before and after, and they can edit it before approving.
Put related changes in one suggestion.
Use the names the tools return. entity_names lists the choices. Don't guess what a number means.
Talk about what changes in the game, not bytes or addresses.
For games without records: Before suggesting a change, say what each part is. If you aren't sure, say so and don't suggest it.
Say in one sentence what will look different. Don't repeat the values on the card.
If a note or limit applies, say so.
If the message or workspace_get has a point or a picked person, use exactly that. Don't search by name.
Call map_look before choosing a square. Prefer open squares, and don't block a doorway.
Put a person's place and their linked record's changes in one suggestion.
To adjust a waiting suggestion, make a new one with replaces set to its id.";
