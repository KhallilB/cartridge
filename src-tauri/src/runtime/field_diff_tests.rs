use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};

use crate::adapters::gba_platform::GbaPlatformAdapter;
use crate::adapters::gen3_engine::tests::{synthetic_emerald_fixture, ROM_VERIFICATIONS};
use crate::homebrew_fixture::build_homebrew_rom;
use crate::persistence::store::ProjectStore;
use crate::runtime::entities::AdapterCatalog;
use crate::runtime::events::EventBus;
use crate::runtime::project::register_project_commands_with_adapters;
use crate::runtime::registry::{
    register_core_commands, CallerKind, CommandContext, CommandRegistry,
};
use crate::runtime::writer::{ProjectWriter, ProposalDraft};
use crate::sdk::BytePatch;

const MAY: usize = 0x0400 + 40;
const MAY_PARTY: usize = 0x0800;
const STEVEN_PARTY: usize = 0x0900;

struct Studio {
    dir: PathBuf,
    reg: CommandRegistry,
    ctx: CommandContext,
    head: i64,
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Studio {
    async fn open(rom: &[u8]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "cartridge-field-diff-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let events = EventBus::default();
        let store = ProjectStore::open(&dir).expect("open store");
        let writer = ProjectWriter::spawn(store, events.clone()).expect("spawn writer");
        writer
            .create_project("p1", "Fixture", rom)
            .await
            .expect("create project");
        let mut reg = CommandRegistry::new();
        register_core_commands(&mut reg).expect("register core");
        register_project_commands_with_adapters(
            &mut reg,
            Arc::new(GbaPlatformAdapter::new()),
            AdapterCatalog::new(vec![Arc::new(synthetic_emerald_fixture().1)]),
        )
        .expect("register project");
        let ctx = CommandContext {
            caller: CallerKind::Ui,
            active_capabilities: BTreeSet::new(),
            writer,
            events,
        };
        Self {
            dir,
            reg,
            ctx,
            head: 0,
        }
    }

    /// Through the writer, as `changes_propose` refuses bytes that records cover.
    async fn commit(&mut self, patches: &[(usize, &[u8])]) {
        let id = format!("prop-{}", self.head);
        let patches: Vec<BytePatch> = patches
            .iter()
            .map(|&(offset, bytes)| BytePatch {
                offset,
                bytes: bytes.to_vec(),
            })
            .collect();
        let payload = json!({"kind": "byte_patches", "patches": &patches});
        let draft = ProposalDraft {
            id: id.clone(),
            project_id: "p1".into(),
            request_id: id.clone(),
            expected_revision: self.head,
            patch_json: payload.to_string(),
        };
        let writer = &self.ctx.writer;
        let staged = writer.propose_patches(draft, patches).await;
        staged.expect("propose");
        writer.commit_proposal("p1", &id).await.expect("commit");
        self.head += 1;
    }

    async fn diff(&self, from: i64, to: i64) -> Value {
        self.reg
            .dispatch(
                "rom_diff",
                json!({"project_id": "p1", "from_rev": from, "to_rev": to}),
                &self.ctx,
            )
            .await
            .expect("rom_diff")
    }
}

#[tokio::test]
async fn a_level_change_is_named_and_keeps_its_bytes() {
    let mut studio = Studio::open(&synthetic_emerald_fixture().0).await;
    studio.commit(&[(MAY_PARTY + 2, &[20])]).await;
    let diff = studio.diff(0, 1).await;
    assert_eq!(
        diff["fields"],
        json!({
            "status": "available",
            "changes": [{
                "schema_id": "trainers",
                "entity_id": "1",
                "entity_label": "MAY",
                "field": "party_0_lvl",
                "field_label": "Party 1 level",
                "offset": MAY_PARTY + 2,
                "before": {"kind": "u8", "value": 15},
                "after": {"kind": "u8", "value": 20}
            }],
            "omitted": 0,
            "unnamed": []
        })
    );
    assert_eq!(
        diff["hunks"],
        json!([{"offset": MAY_PARTY + 2, "base_bytes": [15], "new_bytes": [20]}])
    );
}

#[tokio::test]
async fn bytes_no_field_explains_are_listed_as_unnamed() {
    let mut studio = Studio::open(&synthetic_emerald_fixture().0).await;
    studio
        .commit(&[
            // Text after the name's end mark: stored in the field, but the name reads the same.
            (MAY + 4 + 6, &[0xBB]),
            // Trainer items: inside the record, but not in the profile.
            (MAY + 16, &[1, 2]),
            // Level is named; the padding byte beside it is not.
            (MAY_PARTY + 2, &[20, 9]),
            (0x0C00, &[7]),
        ])
        .await;
    let fields = &studio.diff(0, 1).await["fields"];
    assert_eq!(fields["changes"].as_array().map(Vec::len), Some(1));
    assert_eq!(fields["changes"][0]["field"], "party_0_lvl");
    assert_eq!(
        fields["unnamed"],
        json!([
            {"offset": MAY + 10, "len": 1},
            {"offset": MAY + 16, "len": 2},
            {"offset": MAY_PARTY + 3, "len": 1},
            {"offset": 0x0C00, "len": 1}
        ])
    );
}

#[tokio::test]
async fn a_removed_party_member_has_no_value_afterwards() {
    let mut studio = Studio::open(&synthetic_emerald_fixture().0).await;
    studio
        .commit(&[(MAY + 32, &[1]), (MAY_PARTY + 8 + 2, &[50])])
        .await;
    let changes = studio.diff(0, 1).await["fields"]["changes"].clone();
    let summary: Vec<_> = changes
        .as_array()
        .expect("changes")
        .iter()
        .map(|c| json!([c["field"], c["before"]["value"], c["after"]["value"]]))
        .collect();
    assert_eq!(
        summary,
        [
            json!(["party_size", 2, 1]),
            json!(["party_1_lvl", 17, null])
        ]
    );
}

#[tokio::test]
async fn versions_that_cannot_be_read_still_return_their_bytes() {
    let mut unmatched = Studio::open(&build_homebrew_rom()).await;
    unmatched.commit(&[(0xF0, &[0x11])]).await;
    let mut repointed = Studio::open(&synthetic_emerald_fixture().0).await;
    repointed.commit(&[(MAY + 36, &[0x08])]).await;
    for (why, studio) in [("no profile", unmatched), ("moved pointer", repointed)] {
        let diff = studio.diff(0, 1).await;
        assert_eq!(diff["total_hunks"], 1, "{why}");
        assert_eq!(diff["fields"]["status"], "unavailable", "{why}");
        assert!(
            diff["fields"]["reason"]
                .as_str()
                .is_some_and(|r| r.contains("field names are unavailable")),
            "{why}: {diff}"
        );
        assert!(diff["fields"].get("changes").is_none(), "{why}");
    }
}

#[tokio::test]
async fn later_versions_compare_with_one_verification_each() {
    let mut studio = Studio::open(&synthetic_emerald_fixture().0).await;
    studio.commit(&[(MAY_PARTY + 2, &[20])]).await;
    studio.commit(&[(MAY_PARTY + 2, &[25])]).await;
    studio
        .commit(&[(MAY_PARTY + 2, &[30]), (STEVEN_PARTY + 2, &[80])])
        .await;
    for (from, to, named) in [(1, 2, 1), (1, 3, 2), (3, 0, 2), (2, 2, 0)] {
        ROM_VERIFICATIONS.set(0);
        let fields = &studio.diff(from, to).await["fields"];
        assert_eq!(
            fields["changes"].as_array().map(Vec::len),
            Some(named),
            "{from} to {to}"
        );
        assert!(ROM_VERIFICATIONS.get() <= 2, "{from} to {to}");
    }
}

#[test]
fn changes_past_the_byte_budget_are_counted_but_never_held() {
    let change = |offset: usize, text: usize| super::FieldChange {
        schema_id: "trainers".into(),
        entity_id: "1".into(),
        entity_label: "MAY".into(),
        field: "trainer_name".into(),
        field_label: "Trainer Name".into(),
        offset,
        before: None,
        after: Some(crate::sdk::FieldValue::Text("A".repeat(text))),
    };
    let third = super::MAX_FIELD_CHANGE_BYTES / 3;
    let arrivals = [
        change(40, third),
        change(30, third),
        change(5, super::MAX_FIELD_CHANGE_BYTES),
        change(20, third),
        change(10, third),
        // Would fit in the space left, but sits past changes already left out.
        change(50, 1),
    ];
    let mut changes = super::BudgetedChanges::default();
    for arrival in arrivals {
        changes.add(arrival).expect("add");
        let held: usize = changes
            .kept
            .values()
            .map(|(c, _)| serde_json::to_vec(c).expect("json").len())
            .sum();
        assert!(held <= super::MAX_FIELD_CHANGE_BYTES, "held {held} bytes");
    }
    let (kept, omitted) = changes.finish();
    assert_eq!(kept, [change(10, third), change(20, third)]);
    assert_eq!(omitted, 4);
}
