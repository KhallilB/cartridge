//! A newer suggestion takes the place of one that is still waiting, or nothing changes at all.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::broadcast::Receiver;
use tokio::sync::Barrier;

use super::entities::tests::TempDir;
use crate::adapters::gba_platform::GbaPlatformAdapter;
use crate::adapters::gen3_engine::tests::synthetic_emerald_fixture;
use crate::persistence::store::{ProjectStore, Proposal};
use crate::runtime::entities::{register_entity_commands, AdapterCatalog};
use crate::runtime::events::{EventBus, StudioEvent};
use crate::runtime::project::register_project_commands_with_adapters;
use crate::runtime::registry::{
    register_core_commands_with_adapters, CallerKind, CommandContext, CommandRegistry, RuntimeError,
};
use crate::runtime::writer::{
    MustOpen, ProjectWriter, ProposalDraft, DEFAULT_PROPOSAL_TTL_SECS as ONE_DAY,
};
use crate::sdk::PlatformAdapter;

type Answer = Result<Value, RuntimeError>;

const TOOLS: [&str; 2] = ["entity_propose", "entity_batch_propose"];

/// As the app runs it: every new version must open, and time is ours to move.
struct Studio {
    reg: CommandRegistry,
    ctx: CommandContext,
    now: Arc<AtomicI64>,
    _dir: TempDir,
}

impl Studio {
    async fn open(label: &str) -> Self {
        let dir = TempDir::new(label);
        let (rom, adapter) = synthetic_emerald_fixture();
        let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
        let rule = Arc::new(MustOpen(Arc::clone(&platform)));
        let store = ProjectStore::open(&dir.0, rule).expect("open store");
        let (events, now) = (EventBus::default(), Arc::new(AtomicI64::new(100)));
        let clock = Arc::clone(&now);
        let clock = Arc::new(move || clock.load(Ordering::SeqCst));
        let writer = ProjectWriter::spawn_with_clock(store, events.clone(), clock).expect("writer");
        for project in ["p1", "p2"] {
            let made = writer.create_project(project, "Test game", &rom).await;
            made.expect("create project");
        }
        let catalog = AdapterCatalog::new(vec![Arc::new(adapter)]);
        let mut reg = CommandRegistry::new();
        register_core_commands_with_adapters(&mut reg, Arc::clone(&platform), catalog.clone())
            .expect("register core");
        register_project_commands_with_adapters(&mut reg, Arc::clone(&platform), catalog.clone())
            .expect("register project");
        register_entity_commands(&mut reg, platform, catalog).expect("register entities");
        let ctx = CommandContext {
            caller: CallerKind::Ui,
            active_capabilities: Default::default(),
            writer,
            events,
        };
        Self {
            reg,
            ctx,
            now,
            _dir: dir,
        }
    }

    async fn call(&self, command: &str, params: Value) -> Answer {
        self.reg.dispatch(command, params, &self.ctx).await
    }

    async fn suggest(&self, id: &str, rev: i64, level: u8, replaces: Option<&Value>) -> Answer {
        self.call(TOOLS[0], params(TOOLS[0], id, rev, level, replaces))
            .await
    }

    /// The id of a new suggestion made for this version.
    async fn waiting(&self, id: &str, rev: i64, level: u8) -> Value {
        let made = self.suggest(id, rev, level, None).await.expect("suggest");
        made["id"].clone()
    }

    async fn approve(&self, id: &Value) -> Answer {
        let target = json!({"project_id": "p1", "proposal_id": id});
        self.call("changes_commit", target).await
    }

    async fn all_in(&self, project: &str) -> Vec<Proposal> {
        let all = self.ctx.writer.list_proposals(project).await;
        all.expect("list")
    }

    async fn stored(&self, id: &Value) -> Proposal {
        let id = id.as_str().expect("id");
        let one = self.ctx.writer.get_proposal("p1", id).await;
        one.expect("stored")
    }

    async fn latest(&self) -> i64 {
        let project = self.ctx.writer.get_project("p1").await;
        project.expect("project").head_rev
    }
}

/// Trainer 1 starts at level 15.
fn params(tool: &str, id: &str, rev: i64, level: u8, replaces: Option<&Value>) -> Value {
    let mut edit = json!({
        "schema_id": "trainers", "entity_id": "1",
        "fields": {"party_0_lvl": {"kind": "u8", "value": level}}
    });
    if tool == TOOLS[1] {
        edit = json!({ "edits": [edit] });
    }
    edit["project_id"] = json!("p1");
    edit["request_id"] = json!(id);
    edit["expected_revision"] = json!(rev);
    if let Some(old) = replaces {
        edit["replaces"] = old.clone();
    }
    edit
}

fn replaced_by(new: &Value) -> Option<String> {
    Some(format!("replaced_by:{}", new.as_str().expect("id")))
}

/// What was announced since the last look: each event's kind and suggestion.
fn announced(heard: &mut Receiver<StudioEvent>) -> Vec<(String, Value)> {
    let events = std::iter::from_fn(|| heard.try_recv().ok());
    events
        .map(|e| (e.kind.as_str().to_owned(), e.payload))
        .collect()
}

#[tokio::test]
async fn replacing_rejects_the_old_and_names_the_new_in_one_step() {
    let studio = Studio::open("replace-both").await;
    let outside = CallerKind::McpAgent {
        client_id: "c1".into(),
    };
    let built_in = CallerKind::EmbeddedAgent {
        provider: "test".into(),
    };
    for (tool, caller) in TOOLS.into_iter().zip([outside, built_in]) {
        let old = studio.waiting(&format!("old {tool}"), 0, 20).await;
        let new = params(tool, &format!("new {tool}"), 0, 30, Some(&old));
        let ctx = CommandContext {
            caller,
            ..studio.ctx.clone()
        };
        let new = studio.reg.dispatch(tool, new, &ctx).await.expect(tool);

        assert_eq!(new["status"], "pending", "{tool}");
        assert_eq!(new["reject_reason"], Value::Null, "{tool}");
        let target = json!({"project_id": "p1", "proposal_id": old});
        let old = studio.call("proposal_get", target).await.expect("old");
        assert_eq!(old["status"], "rejected", "{tool}");
        assert_eq!(old["reject_reason"], json!(replaced_by(&new["id"])));
    }
    let tools = studio.reg.list_commands(&Default::default());
    for tool in ["proposal_get", "proposal_list"] {
        let says = tools.iter().find(|t| t.name == tool);
        let says = &says.expect("listed").description;
        assert!(says.contains("replaced_by:"), "{says}");
    }
}

#[tokio::test]
async fn an_invalid_replacement_leaves_the_old_one_waiting() {
    let studio = Studio::open("replace-invalid").await;
    let old = studio.waiting("old", 0, 20).await;
    let before = studio.all_in("p1").await;
    let mut heard = studio.ctx.events.subscribe();

    for tool in TOOLS {
        let bad_edit = params(tool, "bad", 0, 0, Some(&old));
        let error = studio.call(tool, bad_edit).await.expect_err("level 0");
        assert_eq!(error.code(), "INVALID_PARAMS");
        assert!(error.to_string().contains("level"), "{error}");
        let old_version = params(tool, "bad", 7, 30, Some(&old));
        let error = studio.call(tool, old_version).await;
        assert_eq!(error.expect_err("version").code(), "REVISION_CONFLICT");
    }
    // A new title without its check value would keep the project from opening again.
    let locks = r#"{"kind":"byte_patches","patches":[{"offset":160,"bytes":[1]}]}"#;
    let harmless = r#"{"kind":"byte_patches","patches":[{"offset":2050,"bytes":[40]}]}"#;
    let taken = old.as_str().expect("id");
    for (id, patch_json, why) in [
        ("locks", locks, "couldn't be opened again"),
        (taken, harmless, "id was already used"),
    ] {
        let draft = ProposalDraft {
            id: id.into(),
            project_id: "p1".into(),
            request_id: "bad".into(),
            expected_revision: 0,
            patch_json: patch_json.into(),
            replaces: Some(taken.into()),
        };
        let error = studio.ctx.writer.propose(draft).await.expect_err(why);
        assert!(error.to_string().contains(why), "{error}");
    }

    assert_eq!(studio.all_in("p1").await, before);
    assert_eq!(announced(&mut heard), []);
}

#[tokio::test]
async fn a_saved_rejected_or_unknown_suggestion_cannot_be_replaced() {
    let studio = Studio::open("replace-closed").await;
    let rejected = studio.waiting("rejected", 0, 20).await;
    let saved = studio.waiting("saved", 0, 25).await;
    studio.approve(&saved).await.expect("approve");
    let reject = json!({"project_id": "p1", "proposal_id": rejected, "reason": "No"});
    let done = studio.call("changes_reject", reject).await;
    done.expect("reject");
    let before = studio.all_in("p1").await;
    let mut heard = studio.ctx.events.subscribe();

    for tool in TOOLS {
        // The last is the id the new one would get.
        for (old, code, why) in [
            (saved.clone(), "PROPOSAL_CONSUMED", "already approved"),
            (
                rejected.clone(),
                "PROPOSAL_CONSUMED",
                "The suggestion in replaces was already rejected, so nothing was suggested. Leave out replaces",
            ),
            (json!("nobody"), "NOT_FOUND", "no suggestion"),
            (json!("prop-2-p1-new"), "NOT_FOUND", "no suggestion"),
            (json!(" "), "INVALID_PARAMS", "replaces can't be empty"),
        ] {
            let new = params(tool, "new", 1, 30, Some(&old));
            let error = studio.call(tool, new).await.expect_err(why);
            assert_eq!(error.code(), code, "{tool} {old}");
            assert!(error.to_string().contains(why), "{error}");
        }
    }

    assert_eq!(studio.all_in("p1").await, before);
    assert_eq!(announced(&mut heard), []);
}

#[tokio::test]
async fn a_refused_replacement_names_the_newest_suggestion_and_what_became_of_it() {
    let studio = Studio::open("replace-chain").await;
    let first = studio.waiting("first", 0, 20).await;
    let second = studio.suggest("second", 0, 25, Some(&first)).await;
    let second = second.expect("second")["id"].clone();
    let third = studio.suggest("third", 0, 30, Some(&second)).await;
    let third = third.expect("third")["id"].clone();
    let refusal = |old: Value| {
        let studio = &studio;
        async move {
            let rev = studio.latest().await;
            let error = studio.suggest("late", rev, 35, Some(&old)).await;
            let error = error.expect_err("already replaced");
            assert_eq!(error.code(), "PROPOSAL_CONSUMED");
            error.to_string()
        }
    };
    let open = "The suggestion in replaces was already replaced by prop-2-p1-third, so nothing was suggested. That one is undecided, so put its id in replaces instead.";
    assert_eq!(refusal(first.clone()).await, open);
    assert_eq!(refusal(second.clone()).await, open);
    // It says what works: an expired one can be replaced too.
    studio.now.fetch_add(ONE_DAY, Ordering::SeqCst);
    assert_eq!(refusal(first.clone()).await, open);
    let fourth = studio.suggest("fourth", 0, 40, Some(&third)).await;
    let fourth = fourth.expect("as told")["id"].clone();

    studio.approve(&fourth).await.expect("approve");
    assert_eq!(
        refusal(first).await,
        "The suggestion in replaces was already replaced by prop-2-p1-fourth, which was approved, so nothing was suggested. Leave out replaces to suggest this on its own."
    );
}

#[tokio::test]
async fn a_suggestion_approved_with_edits_is_not_called_rejected() {
    let studio = Studio::open("replace-edited").await;
    let old = studio.waiting("old", 0, 20).await;
    let reject = json!({"project_id": "p1", "proposal_id": old, "reason": "Approved with edits"});
    let done = studio.call("changes_reject", reject).await;
    done.expect("settled as the app does");

    let error = studio.suggest("new", 0, 30, Some(&old)).await;
    let error = error.expect_err("already approved");
    assert_eq!(error.code(), "PROPOSAL_CONSUMED");
    assert_eq!(
        error.to_string(),
        "The suggestion in replaces was already approved with edits, so nothing was suggested. Leave out replaces to suggest this on its own."
    );
}

#[tokio::test]
async fn a_newer_suggestion_dropped_for_an_older_one_is_not_called_rejected() {
    let studio = Studio::open("replace-kept-older").await;
    let old = studio.waiting("old", 0, 20).await;
    let newer = studio.suggest("newer", 0, 25, Some(&old)).await;
    let newer = newer.expect("newer")["id"].clone();
    let reason = format!(
        "The older suggestion was approved with edits instead: {}",
        old.as_str().expect("old id")
    );
    let reject = json!({"project_id": "p1", "proposal_id": newer, "reason": reason});
    studio.call("changes_reject", reject).await.expect("reject");

    let direct = studio.suggest("after-newer", 0, 30, Some(&newer)).await;
    let direct = direct.expect_err("newer closed");
    assert_eq!(direct.code(), "PROPOSAL_CONSUMED");
    assert!(
        direct
            .to_string()
            .contains("the older suggestion was approved with edits"),
        "{direct}"
    );
    assert!(!direct.to_string().contains("already rejected"), "{direct}");

    let chained = studio.suggest("after-old", 0, 35, Some(&old)).await;
    let chained = chained.expect_err("old chain closed");
    assert_eq!(chained.code(), "PROPOSAL_CONSUMED");
    assert!(
        chained
            .to_string()
            .contains("the older suggestion was approved with edits"),
        "{chained}"
    );
}

#[tokio::test]
async fn a_reason_that_leads_nowhere_is_a_plain_rejection() {
    let studio = Studio::open("replace-nowhere").await;
    for (id, reason) in [
        ("itself", "replaced_by:prop-2-p1-itself"),
        ("gone", "replaced_by:gone"),
    ] {
        let old = studio.waiting(id, 0, 20).await;
        let reject = json!({"project_id": "p1", "proposal_id": old, "reason": reason});
        studio.call("changes_reject", reject).await.expect("reject");
        let error = studio.suggest("new", 0, 30, Some(&old)).await;
        let error = error.expect_err(id).to_string();
        assert!(error.contains("already rejected"), "{error}");
    }
}

#[tokio::test]
async fn a_suggestion_in_another_project_cannot_be_replaced() {
    let studio = Studio::open("replace-elsewhere").await;
    let mut elsewhere = params(TOOLS[0], "old", 0, 20, None);
    elsewhere["project_id"] = json!("p2");
    let old = studio.call(TOOLS[0], elsewhere).await.expect("suggest");

    let error = studio.suggest("new", 0, 30, Some(&old["id"])).await;
    assert_eq!(error.expect_err("other project").code(), "NOT_FOUND");
    assert!(studio.all_in("p1").await.is_empty());
    let there = studio.all_in("p2").await;
    assert_eq!((there.len(), &*there[0].status), (1, "pending"));
}

#[tokio::test]
async fn an_expired_suggestion_can_be_replaced() {
    let studio = Studio::open("replace-expired").await;
    let old = studio.waiting("old", 0, 20).await;
    let newer = studio.waiting("newer", 0, 25).await;
    studio.now.fetch_add(ONE_DAY, Ordering::SeqCst);
    let expired = studio.approve(&old).await.expect_err("expired");
    assert_eq!(expired.code(), "PROPOSAL_EXPIRED");

    let new = studio.suggest("new", 0, 30, Some(&old)).await.expect("new");
    assert_eq!(
        studio.stored(&old).await.reject_reason,
        replaced_by(&new["id"])
    );

    // The next one is also made for an older version by now.
    studio.approve(&new["id"]).await.expect("approve");
    let last = studio.suggest("last", 1, 35, Some(&newer)).await;
    let last = last.expect("last")["id"].clone();
    assert_eq!(
        studio.stored(&newer).await.reject_reason,
        replaced_by(&last)
    );
    studio.approve(&last).await.expect("approve the newest");
}

#[tokio::test]
async fn retrying_a_replacement_returns_the_first_answer() {
    let studio = Studio::open("replace-retry").await;
    for (rev, tool) in (0..).zip(TOOLS) {
        let old = studio.waiting(&format!("old {tool}"), rev, 20).await;
        let new = params(
            tool,
            &format!("new {tool}"),
            rev,
            30 + rev as u8,
            Some(&old),
        );
        let first = studio.call(tool, new.clone()).await.expect("first");
        let before = studio.all_in("p1").await;
        let mut heard = studio.ctx.events.subscribe();

        let again = studio.call(tool, new.clone()).await.expect("again");
        assert_eq!(again, first, "{tool}");
        assert_eq!(studio.all_in("p1").await, before, "{tool}");
        assert_eq!(announced(&mut heard), [], "{tool}");

        // It is still the answer once the game has moved on.
        studio.approve(&first["id"]).await.expect("approve");
        let later = studio.call(tool, new).await.expect("later");
        assert_eq!(later["id"], first["id"], "{tool}");
    }
}

#[tokio::test]
async fn a_reused_request_id_with_another_replaces_is_refused() {
    let studio = Studio::open("replace-reused").await;
    let old = studio.waiting("old", 0, 20).await;
    let other = studio.waiting("other", 0, 25).await;
    let new = studio.suggest("new", 0, 30, Some(&old)).await;
    new.expect("new");
    studio.waiting("alone", 0, 35).await;
    let before = studio.all_in("p1").await;

    for (id, level, replaces) in [
        ("new", 30, Some(&other)),
        ("new", 30, None),
        ("alone", 35, Some(&other)),
    ] {
        let error = studio.suggest(id, 0, level, replaces).await;
        let error = error.expect_err(id);
        assert_eq!(error.code(), "INVALID_PARAMS");
        assert!(error.to_string().contains("request_id"), "{error}");
    }
    assert_eq!(studio.all_in("p1").await, before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_first_of_two_replacements_wins() {
    let studio = Arc::new(Studio::open("replace-race").await);
    let old = studio.waiting("old", 0, 20).await;
    let start = Arc::new(Barrier::new(8));
    let racers: Vec<_> = (0..8u8)
        .map(|n| {
            let (studio, start, old) = (Arc::clone(&studio), Arc::clone(&start), old.clone());
            tokio::spawn(async move {
                start.wait().await;
                let id = format!("racer {n}");
                studio.suggest(&id, 0, 30 + n, Some(&old)).await
            })
        })
        .collect();
    let mut won = Vec::new();
    for racer in racers {
        match racer.await.expect("racer") {
            Ok(new) => won.push(new["id"].clone()),
            Err(error) => assert_eq!(error.code(), "PROPOSAL_CONSUMED"),
        }
    }

    assert_eq!(won.len(), 1);
    assert_eq!(studio.all_in("p1").await.len(), 2);
    assert_eq!(studio.stored(&won[0]).await.status, "pending");
    assert_eq!(
        studio.stored(&old).await.reject_reason,
        replaced_by(&won[0])
    );
}

#[tokio::test]
async fn a_replaced_suggestion_cannot_be_approved() {
    let studio = Studio::open("replace-approve").await;
    let old = studio.waiting("old", 0, 20).await;
    let new = studio.suggest("new", 0, 30, Some(&old)).await.expect("new");

    let error = studio.approve(&old).await.expect_err("replaced");
    assert_eq!(error.code(), "PROPOSAL_CONSUMED");
    assert_eq!(studio.latest().await, 0);
    studio.approve(&new["id"]).await.expect("the newer one");
    assert_eq!(studio.latest().await, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn approving_one_while_it_is_replaced_does_only_one_of_them() {
    let studio = Arc::new(Studio::open("replace-or-approve").await);
    for round in 0..20u8 {
        let rev = studio.latest().await;
        // Never the level it has, which would be refused as no change.
        let (old, new) = (format!("old {round}"), format!("new {round}"));
        let old = studio.waiting(&old, rev, 20 + round).await;
        let start = Arc::new(Barrier::new(2));
        let approving = {
            let (studio, start, old) = (Arc::clone(&studio), Arc::clone(&start), old.clone());
            tokio::spawn(async move {
                start.wait().await;
                // Suggesting reads the game first, so approving only comes second if it waits.
                if round % 2 == 1 {
                    tokio::time::sleep(Duration::from_millis(4)).await;
                }
                studio.approve(&old).await
            })
        };
        start.wait().await;
        let replaced = studio.suggest(&new, rev, 60 + round, Some(&old)).await;
        let approved = approving.await.expect("approving");

        let old = studio.stored(&old).await;
        match (approved, replaced) {
            (Ok(_), Err(error)) => {
                assert!(["PROPOSAL_CONSUMED", "REVISION_CONFLICT"].contains(&error.code()));
                assert_eq!(&*old.status, "committed");
                assert_eq!(studio.latest().await, rev + 1);
            }
            (Err(error), Ok(new)) => {
                assert_eq!(error.code(), "PROPOSAL_CONSUMED");
                assert_eq!(old.reject_reason, replaced_by(&new["id"]));
                assert_eq!(studio.latest().await, rev);
            }
            both => panic!("round {round}: {both:?}"),
        }
    }
}

#[tokio::test]
async fn replacing_announces_the_new_one_then_the_old() {
    let studio = Studio::open("replace-events").await;
    let old = studio.waiting("old", 0, 20).await;
    let mut heard = studio.ctx.events.subscribe();
    let new = studio.suggest("new", 0, 30, Some(&old)).await.expect("new");

    let old = serde_json::to_value(studio.stored(&old).await).expect("json");
    assert_eq!(
        announced(&mut heard),
        [
            ("proposal.created".to_owned(), new),
            ("proposal.rejected".to_owned(), old)
        ]
    );
}
