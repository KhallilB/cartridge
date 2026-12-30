//! What each saved version is called, for a person and an agent alike.

#[path = "made_up/harbour.rs"]
mod harbour;

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use cartridge_lib::adapters::gba_platform::GbaPlatformAdapter;
use cartridge_lib::homebrew_fixture::build_homebrew_rom;
use cartridge_lib::persistence::bps::create_bps;
use cartridge_lib::persistence::store::{NewProposal, ProjectStore};
use cartridge_lib::runtime::entities::{register_entity_commands, AdapterCatalog};
use cartridge_lib::runtime::events::EventBus;
use cartridge_lib::runtime::project::register_project_commands_with_adapters;
use cartridge_lib::runtime::registry::{
    register_core_commands_with_adapters, CallerKind, CommandContext, CommandRegistry, RiskLevel,
    RuntimeError,
};
use cartridge_lib::runtime::writer::{PatchDraft, ProjectWriter};
use cartridge_lib::sdk::PlatformAdapter;
use serde_json::{json, Value};

use harbour::{harbour_rom, HarbourAdapter, Reading, LOOSE_AT};

struct Studio {
    dir: PathBuf,
    registry: CommandRegistry,
    person: CommandContext,
    platform: Arc<dyn PlatformAdapter>,
    catalog: AdapterCatalog,
    reading: Arc<Reading>,
}

fn new_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cartridge-names-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

impl Studio {
    async fn open(tag: &str, rom: &[u8]) -> Self {
        let dir = new_dir(tag);
        let mut store = ProjectStore::open_unchecked(&dir).expect("open store");
        store.create_project("p1", tag, rom).expect("project");
        Self::with_store(dir, store)
    }

    fn with_store(dir: PathBuf, store: ProjectStore) -> Self {
        let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
        let adapter = HarbourAdapter::new();
        let reading = Arc::clone(&adapter.reading);
        let catalog = AdapterCatalog::new(vec![Arc::new(adapter)]);
        let mut registry = CommandRegistry::new();
        register_core_commands_with_adapters(&mut registry, Arc::clone(&platform), catalog.clone())
            .expect("register core");
        register_project_commands_with_adapters(
            &mut registry,
            Arc::clone(&platform),
            catalog.clone(),
        )
        .expect("register project");
        register_entity_commands(&mut registry, Arc::clone(&platform), catalog.clone())
            .expect("register records");
        let events = EventBus::default();
        let writer = ProjectWriter::spawn(store, events.clone()).expect("spawn writer");
        Self {
            dir,
            registry,
            person: CommandContext {
                caller: CallerKind::Ui,
                active_capabilities: BTreeSet::new(),
                writer,
                events,
            },
            platform,
            catalog,
            reading,
        }
    }

    async fn try_call(&self, command: &str, mut params: Value) -> Result<Value, RuntimeError> {
        params["project_id"] = json!("p1");
        self.registry.dispatch(command, params, &self.person).await
    }

    async fn call(&self, command: &str, params: Value) -> Value {
        let answer = self.try_call(command, params).await;
        answer.unwrap_or_else(|e| panic!("{command}: {e}"))
    }

    async fn head(&self) -> i64 {
        let project = self.person.writer.get_project("p1").await;
        project.expect("project").head_rev
    }

    /// Suggests it for the latest version, then approves it.
    async fn save(&self, command: &str, mut params: Value) {
        let head = self.head().await;
        params["request_id"] = json!(format!("r{head}"));
        params["expected_revision"] = json!(head);
        let suggested = self.call(command, params).await;
        let approve = json!({"proposal_id": suggested["id"]});
        self.call("changes_commit", approve).await;
    }

    async fn edit(&self, edits: Value) {
        self.save("entity_batch_propose", json!({"edits": edits}))
            .await;
    }

    async fn restore(&self, rev: i64) {
        let head = self.head().await;
        let id = format!("back-{head}");
        self.save(
            "changes_revert_propose",
            json!({"id": id, "target_revision": rev}),
        )
        .await;
    }

    async fn write(&self, words: &str, bytes: &[u8]) {
        let id = format!("bytes-{}", self.head().await);
        let patches = json!([{"name": "Tide", "offset": LOOSE_AT, "bytes": bytes}]);
        let params = json!({"id": id, "what_changes": words, "patches": patches});
        self.save("changes_propose", params).await;
    }

    async fn names(&self) -> Vec<String> {
        let versions = self.call("revision_list", json!({})).await;
        let versions = versions.as_array().expect("versions").iter();
        let name = |v: &Value| v["name"].as_str().expect("a name").to_owned();
        versions.map(name).collect()
    }

    async fn newest(&self) -> String {
        self.names().await.pop().expect("a version")
    }
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn guard(id: &str, fields: Value) -> Value {
    json!({"schema_id": "guards", "entity_id": id, "fields": fields})
}

fn class(id: &str, fields: Value) -> Value {
    json!({"schema_id": "classes", "entity_id": id, "fields": fields})
}

fn num(value: u8) -> Value {
    json!({"kind": "u8", "value": value})
}

fn words(value: &str) -> Value {
    json!({"kind": "text", "value": value})
}

#[tokio::test]
async fn a_version_is_called_by_what_changed_in_it() {
    let studio = Studio::open("records", &harbour_rom()).await;
    // The level is listed before the class, whatever order they were sent in.
    let several = json!({"class": num(1), "coins": {"kind": "i8", "value": -4}, "level": num(30)});
    let badge = json!({"badge": {"kind": "bytes", "value": [9, 9]}});
    for (edits, name) in [
        (
            json!([guard("0", json!({"level": num(21)}))]),
            "Pier Ada: Level 12 to 21",
        ),
        (
            json!([guard("0", several)]),
            "Tower Ada: Level 21 to 30 and 2 more",
        ),
        (
            json!([guard("0", json!({"class": num(0), "level": num(30)}))]),
            "Pier Ada: Class Tower to Pier",
        ),
        (
            json!([guard(
                "1",
                json!({"awake": {"kind": "bool", "value": true}})
            )]),
            "Tower Bram: Awake Off to On",
        ),
        (
            json!([
                guard("2", json!({"level": num(3)})),
                guard("0", json!({"level": num(3)})),
                class("1", json!({"name": words("Wall")}))
            ]),
            "Pier Cleo and 2 more",
        ),
        (json!([class("0", badge)]), "Pier: Badge changed"),
        (
            json!([class(
                "2",
                json!({"badge": {"kind": "bytes", "value": [1, 1]}})
            )]),
            "Record 2 in Classes: Badge changed",
        ),
    ] {
        studio.edit(edits).await;
        assert_eq!(studio.newest().await, name);
    }
    let one = json!({"schema_id": "guards", "entity_id": "1", "fields": {"level": num(10)}});
    studio.save("entity_propose", one).await;
    assert_eq!(studio.newest().await, "Wall Bram: Level 9 to 10");
}

#[tokio::test]
async fn records_with_the_same_name_get_their_numbers() {
    let studio = Studio::open("same", &harbour_rom()).await;
    let twin = json!({"class": num(0), "name": words("Ada")});
    for (edits, name) in [
        (
            json!([guard("1", twin)]),
            "Pier Ada (record 1 in Guards): Class Tower to Pier and 1 more",
        ),
        (
            json!([guard("0", json!({"level": num(21)}))]),
            "Pier Ada (record 0 in Guards): Level 12 to 21",
        ),
        (
            json!([guard("2", json!({"level": num(21)}))]),
            "Pier Cleo: Level 17 to 21",
        ),
    ] {
        studio.edit(edits).await;
        assert_eq!(studio.newest().await, name);
    }
}

#[tokio::test]
async fn a_record_whose_name_cant_be_seen_is_called_by_its_number() {
    let studio = Studio::open("unseen", &harbour_rom()).await;
    for (edits, name) in [
        (
            json!([class("0", json!({"name": words("\u{200e}")}))]),
            "Record 0 in Classes: Name changed",
        ),
        (
            json!([guard("0", json!({"name": words("\u{200b}")}))]),
            "Record 0 in Guards: Name changed",
        ),
        (
            json!([guard("0", json!({"level": num(21)}))]),
            "Record 0 in Guards: Level 12 to 21",
        ),
    ] {
        studio.edit(edits).await;
        assert_eq!(studio.newest().await, name);
    }
}

/// Every version's file but the original's is gone, so this only works without reading them.
#[tokio::test]
async fn a_change_in_an_agents_words_carries_on_to_the_next() {
    let studio = Studio::open("carried", &harbour_rom()).await;
    let level = |level| json!([guard("0", json!({"level": num(level)}))]);
    studio.edit(level(21)).await;
    studio.write("The tide comes in sooner", &[7]).await;
    studio.edit(level(22)).await;
    let versions = studio.call("revision_list", json!({})).await;
    for version in &versions.as_array().expect("versions")[1..] {
        let file = version["blob_sha256"].as_str().expect("file");
        fs::remove_file(studio.dir.join("blobs/sha256").join(file)).expect("remove");
    }
    let expected = [
        "The original game",
        "Pier Ada: Level 12 to 21",
        "The tide comes in sooner",
        "Pier Ada: Level 21 to 22",
    ];
    assert_eq!(studio.names().await, expected);
}

#[tokio::test]
async fn naming_waits_for_its_turn() {
    let studio = Studio::open("turns", &harbour_rom()).await;
    for level in 0..10 {
        let edit = json!([guard("0", json!({"level": num(level)}))]);
        studio.edit(edit).await;
    }
    studio.reading.most.store(0, Ordering::SeqCst);
    let (a, b, c) = tokio::join!(studio.names(), studio.names(), studio.names());
    assert!(a.len() == 11 && a == b && b == c);
    assert_eq!(studio.reading.most.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn renaming_a_class_later_leaves_older_versions_as_they_were() {
    let studio = Studio::open("renamed", &harbour_rom()).await;
    let level = |level| json!([guard("0", json!({"level": num(level)}))]);
    studio.edit(level(21)).await;
    studio
        .edit(json!([class("0", json!({"name": words("Quay")}))]))
        .await;
    studio.edit(level(22)).await;
    studio.restore(1).await;
    studio.edit(level(23)).await;
    let expected = [
        "The original game",
        "Pier Ada: Level 12 to 21",
        "Quay: Name Pier to Quay",
        "Quay Ada: Level 21 to 22",
        "Back to version 1",
        "Pier Ada: Level 21 to 23",
    ];
    assert_eq!(studio.names().await, expected);
}

#[tokio::test]
async fn an_agents_sentence_is_marked_as_its_own_words() {
    let studio = Studio::open("words", &harbour_rom()).await;
    studio.write("The tide comes in sooner", &[7]).await;
    studio
        .edit(json!([guard("0", json!({"level": num(13)}))]))
        .await;
    let agent = CommandContext {
        caller: CallerKind::McpAgent {
            client_id: "a".into(),
        },
        ..studio.person.clone()
    };
    let list = json!({"project_id": "p1"});
    let versions = studio.registry.dispatch("revision_list", list, &agent);
    let versions = versions.await.expect("versions");
    let told = |v: &Value| (v["name"].clone(), v["name_by_agent"].clone());
    let told: Vec<_> = versions
        .as_array()
        .expect("list")
        .iter()
        .map(told)
        .collect();
    let expected = [
        (json!("The original game"), json!(false)),
        (json!("The tide comes in sooner"), json!(true)),
        (json!("Pier Ada: Level 12 to 13"), json!(false)),
    ];
    assert_eq!(told, expected);
}

/// Suggestions from `authoring_reconcile` are stored as a sentence too, even those the person made.
#[tokio::test]
async fn the_persons_own_sentence_is_not_called_an_agents() {
    let studio = Studio::open("own-words", &harbour_rom()).await;
    // An id with its own words, as `authoring_reconcile` makes it from the request id.
    for (rev, request, id) in [
        (0, "edit-1-1", "prop-2-p1-edit-1-1"),
        (1, "lamp", "prop-2-p1-lamp"),
        (2, "undo-17-2", "prop-2-p1-undo-17-2"),
        (3, "edit-lamp", "prop-2-p1-edit-lamp"),
        (4, "r4", "edit-1-1"),
    ] {
        let suggestion = json!({
            "id": id, "request_id": request, "expected_revision": rev,
            "what_changes": format!("Change {rev}"),
            "patches": [{"name": "Tide", "offset": LOOSE_AT, "bytes": [rev + 7]}],
        });
        studio.call("changes_propose", suggestion).await;
        studio
            .call("changes_commit", json!({"proposal_id": id}))
            .await;
    }
    let versions = studio.call("revision_list", json!({})).await;
    let told = |v: &Value| (v["name"].clone(), v["name_by_agent"].clone());
    let told: Vec<_> = versions
        .as_array()
        .expect("list")
        .iter()
        .skip(1)
        .map(told)
        .collect();
    let by_agent = [false, true, false, true, true];
    let expected: Vec<_> = (0..5)
        .zip(by_agent)
        .map(|(rev, by_agent)| (json!(format!("Change {rev}")), json!(by_agent)))
        .collect();
    assert_eq!(told, expected);
}

#[tokio::test]
async fn going_back_says_to_where() {
    let studio = Studio::open("back", &harbour_rom()).await;
    let person = &studio.person;
    studio.write("One", &[1]).await;
    let pinned = person
        .writer
        .pin_checkpoint("p1", 1, "Before the storm")
        .await;
    let pinned = pinned.expect("checkpoint").id;
    studio.write("Two", &[2]).await;
    studio.restore(0).await;
    assert_eq!(studio.newest().await, "Back to the original game");
    studio
        .call("checkpoint_rewind", json!({"checkpoint_id": pinned}))
        .await;
    assert_eq!(studio.newest().await, "Back to version 1");
    studio.write("Two again", &[2]).await;
    let rewind = json!({"checkpoint_id": pinned});
    studio.save("checkpoint_rewind_propose", rewind).await;
    assert_eq!(studio.newest().await, "Back to version 1");
    let undone = person.writer.undo_to_revision("p1", 2, 6).await;
    undone.expect("undo");
    assert_eq!(studio.newest().await, "Back to version 2");
}

#[tokio::test]
async fn a_restored_checkpoint_is_the_version_it_was_saved_on() {
    let studio = Studio::open("pinned", &harbour_rom()).await;
    let writer = &studio.person.writer;
    let level = |level| json!([guard("0", json!({"level": num(level)}))]);
    studio.edit(level(21)).await;
    studio.edit(level(12)).await;
    let pinned = writer.pin_checkpoint("p1", 2, "Fair fight").await;
    let pinned = json!({"checkpoint_id": pinned.expect("checkpoint").id});
    studio.edit(level(30)).await;
    studio.call("checkpoint_rewind", pinned.clone()).await;
    assert_eq!(studio.newest().await, "Back to version 2");
    studio.edit(level(31)).await;
    let suggested = pinned.clone();
    studio.save("checkpoint_rewind_propose", suggested).await;
    assert_eq!(studio.newest().await, "Back to version 2");
    studio.edit(level(32)).await;
    studio.call("checkpoint_rewind", pinned).await;
    // Version 4 is the same game, but wasn't saved under this label yet. Times are in seconds.
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let again = writer.pin_checkpoint("p1", 4, "Fair fight").await;
    again.expect("checkpoint");
    assert_eq!(studio.newest().await, "Back to version 2");
}

#[tokio::test]
async fn a_restore_never_guesses_between_checkpoints_that_look_the_same() {
    let studio = Studio::open("twins", &harbour_rom()).await;
    let writer = &studio.person.writer;
    let level = |level| json!([guard("0", json!({"level": num(level)}))]);
    studio.edit(level(21)).await;
    let first = writer.pin_checkpoint("p1", 1, "Safe").await;
    let first = json!({"checkpoint_id": first.expect("checkpoint").id});
    studio.edit(level(12)).await;
    studio.edit(level(21)).await;
    writer
        .pin_checkpoint("p1", 3, "Safe")
        .await
        .expect("checkpoint");
    studio.edit(level(30)).await;
    // Only the label is stored, and both fit it.
    studio.call("checkpoint_rewind", first.clone()).await;
    assert_eq!(studio.newest().await, "Back to checkpoint \"Safe\"");
    studio.edit(level(31)).await;
    studio.save("checkpoint_rewind_propose", first).await;
    assert_eq!(studio.newest().await, "Back to version 1");
}

#[tokio::test]
async fn an_imported_patch_is_only_called_a_patch() {
    let studio = Studio::open("patch", &harbour_rom()).await;
    let mut changed = harbour_rom();
    changed[LOOSE_AT] ^= 1;
    let draft = PatchDraft {
        id: "patch-1".into(),
        project_id: "p1".into(),
        request_id: "patch-1".into(),
        source_rev: 0,
        expected_revision: 0,
        patch: create_bps(&harbour_rom(), &changed),
    };
    let writer = &studio.person.writer;
    let (platform, catalog) = (Arc::clone(&studio.platform), studio.catalog.clone());
    let staged = writer.propose_patch(draft, platform, catalog).await;
    staged.expect("suggest");
    writer.commit_proposal("p1", "patch-1").await.expect("save");
    studio
        .edit(json!([guard("1", json!({"level": num(8)}))]))
        .await;
    let expected = [
        "The original game",
        "Patch applied",
        "Tower Bram: Level 9 to 8",
    ];
    assert_eq!(studio.names().await, expected);
}

/// Saved before suggestions had to say what they change, or by a version of Cartridge unlike this one.
#[tokio::test]
async fn an_older_change_gets_a_plain_name_and_never_a_guess() {
    let records = json!([{"schema_id": "guards", "id": "0", "changes": {"level": num(13)}}]);
    let stored = [
        // One of these bytes is already there.
        (
            json!({"kind": "byte_patches", "patches": [{"offset": 0, "bytes": [250, 251, 252]}, {"offset": 9, "bytes": [250]}]}),
            "Changed 3 bytes",
        ),
        (
            json!({"kind": "byte_patches", "patches": [{"offset": 0, "bytes": [250, 251, 9]}]}),
            "Changed 1 byte",
        ),
        (
            json!({"kind": "byte_patches", "what_changes": " \u{200b}", "patches": [{"offset": 0, "bytes": [1, 2]}]}),
            "Changed 2 bytes",
        ),
        // This game has no records Cartridge can read.
        (
            json!({"kind": "byte_patches", "edits": records, "patches": [{"offset": 0, "bytes": [3]}]}),
            "Changed 1 record",
        ),
        (json!({"kind": "a_later_kind"}), "Saved change"),
        // The newest version with these bytes, as the checkpoint can't be found.
        (
            json!({"kind": "checkpoint_rewind", "checkpoint_id": "gone"}),
            "Back to version 5",
        ),
    ];
    let dir = new_dir("older");
    let mut store = ProjectStore::open_unchecked(&dir).expect("open store");
    let mut game = build_homebrew_rom();
    game[..12].copy_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 250, 0, 0]);
    store.create_project("p1", "Older", &game).expect("project");
    let mut expected = vec!["The original game"];
    for (rev, (patch, name)) in (0..).zip(&stored) {
        let id = format!("old-{rev}");
        let suggestion = NewProposal {
            id: id.clone(),
            project_id: "p1".into(),
            request_id: id.clone(),
            expected_revision: rev,
            patch_json: patch.to_string(),
            expires_at: 10,
            replaces: None,
        };
        store.propose(suggestion).expect("suggest");
        for patch in patch["patches"].as_array().into_iter().flatten() {
            let at = usize::try_from(patch["offset"].as_u64().expect("offset")).expect("offset");
            for (at, byte) in (at..).zip(patch["bytes"].as_array().expect("bytes")) {
                game[at] = u8::try_from(byte.as_u64().expect("byte")).expect("byte");
            }
        }
        store.commit_proposal("p1", &id, &game, 1).expect("save");
        expected.push(name);
    }
    let studio = Studio::with_store(dir, store);
    assert_eq!(studio.names().await, expected);
}

#[tokio::test]
async fn a_version_whose_game_file_is_lost_still_gets_a_name() {
    let studio = Studio::open("lost", &harbour_rom()).await;
    studio
        .edit(json!([guard("0", json!({"level": num(13)}))]))
        .await;
    fs::remove_dir_all(studio.dir.join("blobs")).expect("remove");
    let expected = ["The original game", "Changed 1 record"];
    assert_eq!(studio.names().await, expected);
}

#[tokio::test]
async fn a_long_history_comes_in_parts_that_join_up() {
    let studio = Studio::open("long", &harbour_rom()).await;
    for level in 0..230u8 {
        let edit = json!([guard("0", json!({"level": num(level)}))]);
        studio.edit(edit).await;
    }
    let revs = |list: &Value| -> Vec<i64> {
        let list = list.as_array().expect("list").iter();
        list.map(|v| v["rev"].as_i64().expect("rev")).collect()
    };
    let newest = studio.call("revision_list", json!({})).await;
    assert!(newest.to_string().len() <= 64 * 1024 + 2);
    let mut seen = revs(&newest);
    assert_eq!(seen.last(), Some(&230));
    assert_eq!(
        newest.as_array().expect("list").last().expect("last")["name"],
        "Pier Ada: Level 228 to 229"
    );
    while let Some(first) = seen.first().copied().filter(|rev| *rev > 0) {
        let older = json!({"before_rev": first});
        let older = studio.call("revision_list", older).await;
        assert_eq!(older[0]["name_by_agent"], false);
        seen.splice(0..0, revs(&older));
    }
    assert_eq!(seen, (0..=230).collect::<Vec<_>>());

    let few = json!({"limit": 2, "before_rev": 100});
    assert_eq!(revs(&studio.call("revision_list", few).await), [98, 99]);
    let none = studio.call("revision_list", json!({"before_rev": 0})).await;
    assert_eq!(none, json!([]));
    for (params, reason) in [
        (json!({"limit": 0}), "limit must be 1 to 200"),
        (json!({"limit": 201}), "limit must be 1 to 200"),
        (json!({"before_rev": -1}), "before_rev can't be below 0"),
    ] {
        let refused = studio.try_call("revision_list", params).await;
        assert_eq!(refused.expect_err("refused").to_string(), reason);
    }
}

#[tokio::test]
async fn long_names_make_a_part_shorter_and_keep_the_newest() {
    let studio = Studio::open("wide", &harbour_rom()).await;
    for n in 1..=90u8 {
        studio.write(&"\u{1F30A}".repeat(200), &[n]).await;
    }
    let versions = studio.call("revision_list", json!({})).await;
    assert!(versions.to_string().len() <= 64 * 1024 + 2);
    let versions = versions.as_array().expect("versions");
    assert!((40..90).contains(&versions.len()), "{}", versions.len());
    assert_eq!(versions.last().expect("newest")["rev"], 90);
}

#[tokio::test]
async fn agents_are_told_what_the_names_are() {
    let studio = Studio::open("told", &harbour_rom()).await;
    let commands = studio.registry.list_commands(&BTreeSet::new());
    let find = |name: &str| commands.iter().find(|c| c.name == name).expect("command");
    let list = find("revision_list");
    assert_eq!(list.risk, RiskLevel::ReadOnly);
    assert!(list.description.contains("name_by_agent"));
    let checkpoints = &find("checkpoint_list").description;
    assert!(checkpoints.contains("revision_list"));
    assert!(
        checkpoints.contains("Initial import"),
        "Cartridge names some itself"
    );
}
