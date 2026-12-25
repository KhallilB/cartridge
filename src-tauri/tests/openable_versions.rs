//! Every route to a new version, and the way back into a project that already has a bad one.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use cartridge_lib::adapters::gba_platform::GbaPlatformAdapter;
use cartridge_lib::homebrew_fixture::{build_homebrew_rom, compute_header_checksum};
use cartridge_lib::persistence::store::{ProjectStore, Proposal};
use cartridge_lib::runtime::entities::AdapterCatalog;
use cartridge_lib::runtime::events::EventBus;
use cartridge_lib::runtime::project::register_project_commands;
use cartridge_lib::runtime::registry::{CallerKind, CommandContext, CommandRegistry, RuntimeError};
use cartridge_lib::runtime::writer::{MustOpen, ProjectWriter, ProposalDraft};
use cartridge_lib::sdk::{ByteDiffHunk, PlatformAdapter, PlatformError, RomHeader};
use serde_json::{json, Value};

const TITLE: usize = 0xA0;
const CHECK_VALUE: usize = 0xBD;

struct Studio {
    dir: PathBuf,
    writer: ProjectWriter,
    platform: Arc<dyn PlatformAdapter>,
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Studio {
    async fn new(label: &str) -> Self {
        Self::start(label, true).await
    }

    /// As Cartridge was before it checked: nothing stops a version that can't be opened.
    async fn unchecked(label: &str) -> Self {
        Self::start(label, false).await
    }

    async fn start(label: &str, checked: bool) -> Self {
        let name = format!("cartridge-openable-{label}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
        let writer = writer_for(&dir, checked.then_some(&platform));
        writer
            .import_project("p1", "Homebrew", build_homebrew_rom())
            .await
            .expect("import");
        Self {
            dir,
            writer,
            platform,
        }
    }

    /// Opens the same library in a Cartridge that checks.
    fn update(&mut self) {
        self.writer = writer_for(&self.dir, Some(&self.platform));
    }

    async fn suggest(&self, id: &str, rev: i64, payload: Value) -> Result<Proposal, RuntimeError> {
        self.writer
            .propose(ProposalDraft {
                id: id.into(),
                project_id: "p1".into(),
                request_id: id.into(),
                expected_revision: rev,
                patch_json: payload.to_string(),
                replaces: None,
            })
            .await
    }

    async fn save(&self, id: &str, rev: i64, payload: Value) -> i64 {
        self.suggest(id, rev, payload).await.expect("suggest");
        self.approve(id).await.expect("approve")
    }

    async fn approve(&self, id: &str) -> Result<i64, RuntimeError> {
        Ok(self.writer.commit_proposal("p1", id).await?.rev)
    }

    async fn open(&self) -> Result<i64, RuntimeError> {
        let platform = Arc::clone(&self.platform);
        let catalog = AdapterCatalog::default();
        let opened = self.writer.open_project("p1", platform, catalog).await?;
        Ok(opened.0.head_rev)
    }

    async fn saved_copy(&self, rev: usize) -> PathBuf {
        let versions = self.writer.list_revisions("p1").await.expect("versions");
        let blobs = self.dir.join("blobs").join("sha256");
        blobs.join(&versions[rev].blob_sha256)
    }

    async fn way_back(&self) -> Option<i64> {
        let platform = Arc::clone(&self.platform);
        let found = self.writer.newest_openable("p1", platform).await;
        found.expect("find").1
    }

    fn saved_games(&self) -> usize {
        let blobs = self.dir.join("blobs").join("sha256");
        std::fs::read_dir(blobs).expect("blobs").count()
    }
}

fn writer_for(dir: &std::path::Path, check: Option<&Arc<dyn PlatformAdapter>>) -> ProjectWriter {
    let store = match check {
        Some(platform) => ProjectStore::open(dir, Arc::new(MustOpen(Arc::clone(platform)))),
        None => ProjectStore::open_unchecked(dir),
    };
    ProjectWriter::spawn(store.expect("open store"), EventBus::default()).expect("spawn writer")
}

fn bytes_at(offset: usize, bytes: &[u8]) -> Value {
    json!({"kind": "byte_patches", "patches": [{"offset": offset, "bytes": bytes}]})
}

/// Changes the game outside its header.
fn harmless() -> Value {
    let game = build_homebrew_rom();
    let last = game.len() - 1;
    bytes_at(last, &[game[last] ^ 1])
}

fn new_title() -> Value {
    bytes_at(TITLE, b"ZZ")
}

fn assert_refused<T: std::fmt::Debug>(answer: Result<T, RuntimeError>) {
    let error = answer.expect_err("must be refused");
    assert_eq!(error.code(), "INVALID_PARAMS");
    let why = error.to_string();
    assert!(why.contains("couldn't be opened again"), "{why}");
    assert!(why.contains("nothing was changed"), "{why}");
}

#[tokio::test]
async fn a_title_change_that_would_lock_the_project_is_refused_when_suggested() {
    let studio = Studio::new("suggested").await;

    assert_refused(studio.suggest("title", 0, new_title()).await);

    let waiting = studio.writer.list_proposals("p1").await.expect("list");
    assert!(waiting.is_empty());
    assert_eq!(studio.open().await.expect("open"), 0);
}

#[tokio::test]
async fn one_stored_before_the_check_is_refused_when_approved() {
    let mut studio = Studio::unchecked("approved").await;
    let stored = studio.suggest("title", 0, new_title()).await;
    stored.expect("stored without a check");
    studio.update();
    let games = studio.saved_games();

    assert_refused(studio.approve("title").await);

    let one = studio.writer.get_proposal("p1", "title").await;
    assert_eq!(one.expect("suggestion").status, "pending");
    assert_eq!(studio.saved_games(), games);
    assert_eq!(studio.open().await.expect("open"), 0);
}

#[tokio::test]
async fn a_title_change_with_its_check_value_is_saved_as_written() {
    let studio = Studio::new("whole").await;
    let mut wanted = build_homebrew_rom();
    wanted[TITLE..TITLE + 2].copy_from_slice(b"ZZ");
    let check_value = compute_header_checksum(&wanted);
    wanted[CHECK_VALUE] = check_value;

    let change = json!({"kind": "byte_patches", "patches": [
        {"offset": TITLE, "bytes": b"ZZ"},
        {"offset": CHECK_VALUE, "bytes": [check_value]},
    ]});
    assert_eq!(studio.save("title", 0, change).await, 1);

    let (_, saved) = studio.writer.read_revision_blob("p1", None).await.unwrap();
    assert_eq!(saved, wanted);
    assert_eq!(studio.open().await.expect("open"), 1);
}

#[tokio::test]
async fn going_back_to_a_version_that_does_not_open_is_refused() {
    let mut studio = Studio::unchecked("back").await;
    studio.save("title", 0, new_title()).await;
    let pin = studio.writer.pin_checkpoint("p1", 1, "Bad").await;
    let checkpoint = pin.expect("pin").id;
    let undo = json!({"kind": "revert_to_revision", "target_revision": 0});
    assert_eq!(studio.save("undo", 1, undo).await, 2);
    studio.update();

    let revert = json!({"kind": "revert_to_revision", "target_revision": 1});
    assert_refused(studio.suggest("revert", 2, revert).await);
    let rewind = json!({"kind": "checkpoint_rewind", "checkpoint_id": &checkpoint});
    assert_refused(studio.suggest("rewind", 2, rewind).await);
    assert_refused(studio.writer.undo_to_revision("p1", 1, 2).await);
    assert_refused(studio.writer.rewind_to_checkpoint("p1", &checkpoint).await);

    assert_eq!(studio.open().await.expect("open"), 2);
}

#[tokio::test]
async fn a_locked_project_names_the_version_that_opens_and_can_go_back_to_it() {
    let mut studio = Studio::unchecked("locked").await;
    studio.save("fine", 0, harmless()).await;
    studio.save("title", 1, new_title()).await;
    studio.save("more", 2, bytes_at(0xC1, &[2])).await;
    studio.update();
    studio.open().await.expect_err("locked");

    let mut commands = CommandRegistry::new();
    register_project_commands(&mut commands, Arc::clone(&studio.platform)).expect("commands");
    let user = CommandContext {
        caller: CallerKind::Ui,
        active_capabilities: BTreeSet::new(),
        writer: studio.writer.clone(),
        events: EventBus::default(),
    };
    let ask = json!({"project_id": "p1"});
    let found = Arc::new(commands)
        .dispatch("project_newest_openable", ask, &user)
        .await
        .expect("find");
    assert_eq!(found, json!({"head_rev": 3, "rev": 1}));

    let back = json!({"kind": "revert_to_revision", "target_revision": 1});
    assert_eq!(studio.save("back", 3, back).await, 4);
    assert_eq!(studio.open().await.expect("open"), 4);
    let versions = studio.writer.list_revisions("p1").await.expect("versions");
    assert_eq!(versions.len(), 5);
    assert_eq!(versions[4].blob_sha256, versions[1].blob_sha256);
}

#[tokio::test]
async fn asking_again_for_a_stored_suggestion_still_answers_with_it() {
    let mut studio = Studio::unchecked("again").await;
    let waiting = studio.suggest("waiting", 0, new_title()).await;
    studio.save("saved", 0, new_title()).await;
    studio.update();

    let again = studio.suggest("waiting", 0, new_title()).await;
    assert_eq!(again.expect("waiting"), waiting.expect("stored"));
    let again = studio.suggest("saved", 0, new_title()).await;
    assert_eq!(again.expect("saved").status, "committed");
}

#[tokio::test]
async fn no_way_back_is_offered_without_the_original_games_saved_copy() {
    let studio = Studio::unchecked("original").await;
    studio.save("fine", 0, harmless()).await;
    studio.save("title", 1, new_title()).await;
    assert_eq!(studio.way_back().await, Some(1));

    std::fs::remove_file(studio.saved_copy(0).await).expect("remove");
    assert_eq!(studio.way_back().await, None);
}

#[tokio::test]
async fn a_damaged_saved_copy_is_not_offered_as_the_way_back() {
    let studio = Studio::unchecked("damaged").await;
    studio.save("fine", 0, harmless()).await;
    studio.save("title", 1, new_title()).await;

    let copy = studio.saved_copy(1).await;
    let mut game = std::fs::read(&copy).expect("read");
    game[0xC1] ^= 1;
    std::fs::write(&copy, game).expect("damage");
    assert_eq!(studio.way_back().await, Some(0));
}

/// Counts how many games are looked at.
struct Counting(GbaPlatformAdapter, AtomicUsize);

impl PlatformAdapter for Counting {
    fn probe_header(&self, rom: &[u8]) -> Result<RomHeader, PlatformError> {
        self.1.fetch_add(1, Ordering::Relaxed);
        self.0.probe_header(rom)
    }

    fn read_region(&self, rom: &[u8], offset: usize, len: usize) -> Result<Vec<u8>, PlatformError> {
        self.0.read_region(rom, offset, len)
    }

    fn diff(&self, base: &[u8], modified: &[u8]) -> Result<Vec<ByteDiffHunk>, PlatformError> {
        self.0.diff(base, modified)
    }
}

#[tokio::test]
async fn a_game_saved_as_many_versions_is_looked_at_once() {
    let studio = Studio::unchecked("once").await;
    for rev in 0..6 {
        studio.save(&format!("title-{rev}"), rev, new_title()).await;
    }
    let platform = Arc::new(Counting(GbaPlatformAdapter::new(), AtomicUsize::new(0)));

    let found = studio.writer.newest_openable("p1", platform.clone()).await;

    assert_eq!(found.expect("find"), (6, Some(0)));
    assert_eq!(platform.1.load(Ordering::Relaxed), 2);
}
