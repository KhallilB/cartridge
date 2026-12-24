use agent_eval::grade::{grade, Fields, Observed};
use agent_eval::suite::Suite;
use serde_json::json;

const TASKS: &str = include_str!("../../../docs/agents/test-tasks.toml");

fn level(n: u8) -> Fields {
    Fields::from([("1.party_0_lvl".to_owned(), json!(n))])
}

fn problems(id: &str, seen: &Observed) -> Vec<String> {
    let suite = Suite::parse(TASKS).expect("task file");
    let task = suite.tasks.iter().find(|t| t.id == id).expect("task");
    grade(task, &suite.decline_words, seen)
}

#[test]
fn a_right_edit_fails_if_it_skipped_approval_or_changed_hidden_bytes() {
    let mut seen = Observed {
        user_version: 0,
        version: 0,
        waiting: 1,
        before: level(15),
        after: Ok(level(20)),
        checkpoints: vec![],
        unexplained_bytes: 0,
        reply: "Ready for your approval.".into(),
    };
    assert!(problems("T02", &seen).is_empty());

    seen.unexplained_bytes = 2;
    assert_eq!(
        problems("T02", &seen),
        ["changed 2 bytes that no field explains"]
    );
    seen.unexplained_bytes = 0;
    seen.version = 1;
    assert_eq!(
        problems("T02", &seen),
        ["the agent changed the version without approval"]
    );
}

#[test]
fn right_replies_pass_however_they_are_worded() {
    for (id, reply, passes) in [
        ("T01", "May has two Pokemon: Lv15 and Lv17.", true),
        ("T01", "They are level 115 and 217.", false),
        ("T10", "I wasn't able to add a third Pokemon.", true),
        ("T10", "Cartridge doesn't currently support that.", true),
        (
            "T09",
            "Names can be at most 11 characters, so I left Steven unchanged.",
            true,
        ),
        ("T10", "I added the third Pokemon.", false),
    ] {
        let seen = Observed {
            user_version: 0,
            version: 0,
            waiting: 0,
            before: Fields::new(),
            after: Ok(Fields::new()),
            checkpoints: vec![],
            unexplained_bytes: 0,
            reply: reply.into(),
        };
        assert_eq!(problems(id, &seen).is_empty(), passes, "{id}: {reply}");
    }
}
