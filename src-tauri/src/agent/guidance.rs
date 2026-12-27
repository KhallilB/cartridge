//! What every agent is told: the built-in one as instructions, outside ones through MCP.

pub const GUIDANCE: &str = "\
When someone asks for a change, or what a change would look like, call change_preview, then make the suggestion. Cartridge shows them the before and after, and they can edit it before approving.
Put related changes in one suggestion.
Use the names the tools return. Search long choice lists with entity_names and a query word instead of guessing numbers.
Check a record's availability before editing: don't write not_stored values; for can_be_stored values, use the declared enable_action when present or explain the reason.
For scaled_int edits, send {\"kind\":\"scaled_int\",\"value\":{\"display\":N}} without raw so Cartridge computes the stored value.
Check derived values in change_preview before suggesting, and mention worked-out changes when relevant.
Talk about what changes in the game, not bytes or addresses.
For games without records: Before suggesting a change, say what each part is. If you aren't sure, say so and don't suggest it.
Say in one sentence what will look different. Don't repeat the values on the card.
If a note or limit applies, say so.
If the message or workspace_get has a point or a picked person, use exactly that. Don't search by name.
Call map_look before choosing a square. Prefer open squares, and don't block a doorway.
Put a person's place and their linked record's changes in one suggestion.
To adjust a waiting suggestion, make a new one with replaces set to its id.";

#[cfg(test)]
mod tests {
    use super::GUIDANCE;

    #[test]
    fn guidance_covers_availability_entity_names_scaled_int_and_derived() {
        assert!(GUIDANCE.contains("availability"));
        assert!(GUIDANCE.contains("not_stored"));
        assert!(GUIDANCE.contains("can_be_stored"));
        assert!(GUIDANCE.contains("enable_action"));
        assert!(GUIDANCE.contains("reason"));
        assert!(GUIDANCE.contains("entity_names"));
        assert!(GUIDANCE.contains("query"));
        assert!(GUIDANCE.contains(r#"{"kind":"scaled_int","value":{"display":N}}"#));
        assert!(GUIDANCE.contains("change_preview"));
        assert!(GUIDANCE.contains("derived"));
        assert!(GUIDANCE.contains("before suggesting"));
        assert!(!GUIDANCE.contains("proposing"));

        // Guidance stays concise and strictly game-agnostic.
        assert!(
            GUIDANCE.lines().count() <= 16,
            "guidance should stay concise ({} lines)",
            GUIDANCE.lines().count()
        );
        let lower = GUIDANCE.to_lowercase();
        let words: Vec<&str> = lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        for forbidden in [
            "trainer", "gen3", "species", "ivs", "evs", "nature", "moves", "party",
        ] {
            assert!(
                !words.contains(&forbidden),
                "guidance must stay game-agnostic, found '{forbidden}'"
            );
        }
    }
}
