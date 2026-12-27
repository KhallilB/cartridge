use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};

use crate::adapters::gba_platform::GbaPlatformAdapter;
use crate::adapters::gen3_engine::tests::{
    is_protected, retail_emerald, synthetic_emerald_fixture, CLASS_NAMES_AT, ROM_VERIFICATIONS,
};
use crate::homebrew_fixture::build_homebrew_rom;
use crate::persistence::store::ProjectStore;
use crate::runtime::entities::AdapterCatalog;
use crate::runtime::events::EventBus;
use crate::runtime::project::register_project_commands_with_adapters;
use crate::runtime::registry::{
    register_core_commands, CallerKind, CommandContext, CommandRegistry,
};
use crate::runtime::writer::{ProjectWriter, ProposalDraft};
use crate::sdk::{
    AdapterError, BaseProvenance, BytePatch, EntityId, EntityRecord, EntitySchema, EntitySummary,
    FieldConstraints, FieldDescriptor, FieldDisplay, FieldLocation, FieldType, FieldValue,
    GameAdapter, NameEntry, PlatformAdapter, ProfileMatch, RecordView, RomHeader, StagedEdit,
};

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
        let store = ProjectStore::open_unchecked(&dir).expect("open store");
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
            replaces: None,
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
async fn a_read_only_number_is_left_out_when_the_values_in_it_are_listed() {
    let mut studio = Studio::open(&synthetic_emerald_fixture().0).await;
    // Music and gender share one byte, which is also a read-only number of its own.
    studio.commit(&[(0x0400 + 40 + 2, &[0x83])]).await;
    let diff = studio.diff(0, 1).await;
    let changes = diff["fields"]["changes"].as_array().expect("changes");
    let fields: Vec<&Value> = changes.iter().map(|c| &c["field"]).collect();
    assert_eq!(fields, ["encounter_music", "gender"]);
    assert_eq!(diff["fields"]["unnamed"], json!([]));
}

#[tokio::test]
async fn bytes_no_field_explains_are_listed_as_unnamed() {
    let mut studio = Studio::open(&synthetic_emerald_fixture().0).await;
    studio
        .commit(&[
            // Text after the name's end mark: stored in the field, but the name reads the same.
            (MAY + 4 + 6, &[0xBB]),
            // Padding inside the record between double_battle and ai_flags, not in the profile.
            (MAY + 25, &[1, 2]),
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
            {"offset": MAY + 25, "len": 2},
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
        after: Some(FieldValue::Text("A".repeat(text - text / 2))),
        before_name: None,
        after_name: Some("A".repeat(text / 2)),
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

#[tokio::test]
async fn each_version_names_a_value_from_its_own_list() {
    let mut studio = Studio::open(&synthetic_emerald_fixture().0).await;
    // The third class becomes a second "Scout", then May goes from "Guard" to it.
    let scout = [0xCD, 0xBD, 0xC9, 0xCF, 0xCE, 0xFF];
    let third_class = CLASS_NAMES_AT + 2 * 13;
    studio
        .commit(&[(third_class, &scout), (MAY + 1, &[2])])
        .await;
    // A list with a name that never ends can't be read.
    studio
        .commit(&[(third_class, &[0xBB; 13]), (MAY + 1, &[0])])
        .await;
    for (from, to, names) in [
        (0, 1, json!(["Guard", "Scout (2)"])),
        (1, 0, json!(["Scout (2)", "Guard"])),
        (1, 2, json!(["Scout (2)", null])),
    ] {
        let diff = studio.diff(from, to).await;
        let change = &diff["fields"]["changes"][0];
        assert_eq!(change["field"], "trainer_class", "{from} to {to}: {diff}");
        let named = json!([change["before_name"], change["after_name"]]);
        assert_eq!(named, names, "{from} to {to}");
    }
}

/// Four people of two bytes each: a job with a name, and a mood that can go below zero.
#[derive(Default)]
struct CrewAdapter {
    lists_read: AtomicUsize,
}

const CREW_COUNT: usize = 4;
/// A job whose record can be read but not viewed.
const SMUDGED: u8 = 200;

impl GameAdapter for CrewAdapter {
    fn match_rom(&self, _: &RomHeader, _: &[u8]) -> ProfileMatch {
        unreachable!("the versions are already matched")
    }

    fn schemas(&self) -> &[EntitySchema] {
        static SCHEMAS: std::sync::OnceLock<Vec<EntitySchema>> = std::sync::OnceLock::new();
        SCHEMAS.get_or_init(|| {
            let field = |name: &str, field_type, names: Option<&str>| FieldDescriptor {
                name: name.into(),
                label: format!("Sailor {name}"),
                field_type,
                constraints: FieldConstraints::default(),
                display: FieldDisplay {
                    short_label: Some(name.into()),
                    group: Some("Sailor".into()),
                    names: names.map(Into::into),
                    ..FieldDisplay::default()
                },
            };
            vec![EntitySchema {
                id: "crew".into(),
                label: "Crew".into(),
                fields: vec![
                    field("job", FieldType::U8, Some("jobs")),
                    field("mood", FieldType::I8, None),
                ],
                operations: Vec::new(),
                creation_template: None,
                members: None,
            }]
        })
    }

    fn list_entities(&self, _: &[u8], _: &str) -> Result<Vec<EntitySummary>, AdapterError> {
        Ok(Vec::new())
    }

    fn read_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<EntityRecord, AdapterError> {
        let at = 2 * id.as_str().parse::<usize>().expect("id");
        Ok(EntityRecord {
            schema_id: schema_id.into(),
            id: id.clone(),
            fields: BTreeMap::from([
                ("job".into(), FieldValue::U8(rom[at])),
                ("mood".into(), FieldValue::I8(rom[at + 1].cast_signed())),
            ]),
        })
    }

    fn locate_fields(
        &self,
        _: &[u8],
        ranges: &[Range<usize>],
    ) -> Result<Vec<FieldLocation>, AdapterError> {
        let changed = (0..CREW_COUNT * 2).filter(|at| ranges.iter().any(|r| r.contains(at)));
        let field = |at: usize| FieldLocation {
            schema_id: "crew".into(),
            id: (at / 2).to_string().into(),
            entity_label: format!("Sailor {}", at / 2),
            field: ["job", "mood"][at % 2].into(),
            bytes: at..at + 1,
            stored: true,
        };
        Ok(changed.map(field).collect())
    }

    fn stage_edit(&self, _: &[u8], _: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        unreachable!("comparing changes nothing")
    }

    fn name_list(&self, _: &[u8], _: &str) -> Result<Vec<NameEntry>, AdapterError> {
        self.lists_read.fetch_add(1, Ordering::SeqCst);
        let jobs = (0..).zip(["Cook", "Lookout", "Cook"]);
        let named = jobs.map(|(value, name)| NameEntry {
            value,
            name: name.into(),
            detail: None,
        });
        Ok(named.collect())
    }

    fn view_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<RecordView, AdapterError> {
        let record = self.read_entity(rom, schema_id, id)?;
        let name = match record.fields["job"] {
            FieldValue::U8(SMUDGED) => {
                return Err(AdapterError::CodecError("the job is smudged".into()))
            }
            FieldValue::U8(job) => ["Cook", "Lookout", "Cook"].get(usize::from(job)),
            _ => None,
        };
        let named = name.map(|name| ("job".into(), (*name).into()));
        Ok(RecordView {
            names: named.into_iter().collect(),
            limits: BTreeMap::new(),
            outcome: None,
            record,
            shared: None,
            availability: BTreeMap::new(),
            derived: Vec::new(),
            member_capabilities: None,
        })
    }
}

#[test]
fn a_change_says_the_names_of_its_values_and_reads_each_list_once() {
    let adapter = CrewAdapter::default();
    let minus = |mood: i8| mood.cast_unsigned();
    let from = [0, minus(-5), 1, 0, 0, 0, 1, 0];
    let to = [2, 3, 0, 0, 9, 0, SMUDGED, 0];
    let hunks = GbaPlatformAdapter::new().diff(&from, &to).expect("diff");
    let diff = super::changed_fields(&adapter, &from, &to, &hunks).expect("compare");
    let diff = serde_json::to_value(diff).expect("json");
    let shown = |id: usize, field: &str, before: Value, after: Value| {
        let mut change = json!({
            "schema_id": "crew", "entity_id": id.to_string(),
            "entity_label": format!("Sailor {id}"),
            "field": field, "field_label": format!("Sailor {field}"),
            "offset": id * 2 + usize::from(field == "mood")
        });
        let kind = if field == "job" { "u8" } else { "i8" };
        for (side, value) in [("before", before), ("after", after)] {
            change[side] = json!({"kind": kind, "value": value[0]});
            if let Some(name) = value.get(1) {
                change[format!("{side}_name")] = name.clone();
            }
        }
        change
    };
    assert_eq!(
        diff,
        json!({
            "status": "available",
            "changes": [
                shown(0, "job", json!([0, "Cook (0)"]), json!([2, "Cook (2)"])),
                shown(0, "mood", json!([-5]), json!([3])),
                shown(1, "job", json!([1, "Lookout"]), json!([0, "Cook (0)"])),
                shown(2, "job", json!([0, "Cook (0)"]), json!([9])),
                // Its new name can't be read, but the change is still told.
                shown(3, "job", json!([1, "Lookout"]), json!([SMUDGED])),
            ],
            "omitted": 0,
            "unnamed": []
        })
    );
    // Once in each version.
    assert_eq!(adapter.lists_read.load(Ordering::SeqCst), 2);
}

/// Gives every trainer another value for one field at a time, and checks each change's names.
#[test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
fn every_named_retail_trainer_value_is_compared_by_name() {
    let (rom, adapter) = retail_emerald();
    let adapter = Arc::new(adapter);
    let catalog = AdapterCatalog::new(vec![Arc::clone(&adapter) as Arc<dyn GameAdapter>]);
    let platform = GbaPlatformAdapter::new();
    let base = BaseProvenance {
        sha256: &adapter.profile().base_sha256,
        rom: &rom,
    };
    let schema = adapter.schemas().iter().find(|s| s.id == "trainers");
    let fields = &schema.expect("trainers").fields;
    let count = adapter.profile().tables.records["trainers"].count;
    let read = |rom: &[u8]| -> Vec<EntityRecord> {
        let one = |id: usize| adapter.read_entity(rom, "trainers", &id.to_string().into());
        (0..count).map(|id| one(id).expect("trainer")).collect()
    };
    let trainers = read(&rom);
    let number = |record: &EntityRecord, field: &str| match record.fields.get(field) {
        Some(FieldValue::U8(v)) => Some(u32::from(*v)),
        Some(FieldValue::U16(v)) => Some(u32::from(*v)),
        _ => None,
    };

    let mut totals = Vec::new();
    for field in fields.iter().filter(|f| f.display.names.is_some()) {
        let list = field.display.names.as_deref().expect("list");
        let names = crate::runtime::names::name_list(&*adapter, &rom, list).expect(list);
        let names: BTreeMap<u32, String> = names.into_iter().map(|n| (n.value, n.name)).collect();
        let (min, max) = (field.constraints.min, field.constraints.max);
        let within = |v: &&u32| {
            let v = i64::from(**v);
            min.is_none_or(|min| v >= min) && max.is_none_or(|max| v <= max)
        };
        let values: Vec<u32> = names.keys().filter(within).copied().collect();
        let edit = |(id, trainer): (usize, &EntityRecord)| {
            let now = number(trainer, &field.name)?;
            if is_protected(trainer, &field.name) {
                return None;
            }
            // In turn, so between them they get every name.
            let turns = values.iter().cycle().skip(id % values.len());
            let new = *turns.take(2).find(|v| **v != now)?;
            let new = match field.field_type {
                FieldType::U8 => FieldValue::U8(new.try_into().expect("u8")),
                _ => FieldValue::U16(new.try_into().expect("u16")),
            };
            Some(StagedEdit {
                schema_id: "trainers".into(),
                id: trainer.id.clone(),
                changes: BTreeMap::from([(field.name.clone(), new)]),
            })
        };
        let edits: Vec<StagedEdit> = trainers.iter().enumerate().filter_map(edit).collect();
        let staged = adapter.stage_each_with_base(&rom, &edits, Some(base));
        let staged: Result<Vec<_>, _> = staged.expect("the real game").into_iter().collect();
        let mut saved = rom.clone();
        let patches = staged.expect("stage").concat();
        crate::runtime::writer::apply_patches(&mut saved, &patches).expect("save");

        let mut found: BTreeMap<String, [Option<String>; 2]> = BTreeMap::new();
        let mut next = Some(0);
        while let Some(start) = next {
            let page = platform.diff_bounded(&rom, &saved, start, 64, 4096);
            let page = page.expect("page");
            let diff = super::name_changes(&platform, &catalog, base, &rom, &saved, &page.hunks);
            let super::FieldDiff::Available {
                changes,
                omitted,
                unnamed,
            } = diff
            else {
                panic!("{diff:?}");
            };
            assert_eq!((omitted, unnamed), (0, Vec::new()), "{}", field.name);
            for change in changes.into_iter().filter(|c| c.field == field.name) {
                assert_eq!(change.field_label, field.label);
                found.insert(change.entity_id, [change.before_name, change.after_name]);
            }
            next = page.next_offset;
        }

        let named = |record: &EntityRecord| {
            let value = number(record, &field.name)?;
            names.get(&value).cloned()
        };
        let after = read(&saved);
        let expected: BTreeMap<String, [Option<String>; 2]> = trainers
            .iter()
            .zip(&after)
            .filter(|(before, after)| number(before, &field.name) != number(after, &field.name))
            .map(|(before, after)| (before.id.to_string(), [named(before), named(after)]))
            .collect();
        assert_eq!(found, expected, "{}", field.name);
        let shown = found.values().flat_map(|[_, after]| after);
        let shown = shown.collect::<BTreeSet<_>>().len();
        totals.push((field.name.as_str(), found.len(), shown));
    }
    // For each value: the trainers it changed on, and how many different names they got.
    assert_eq!(
        totals,
        [
            ("trainer_class", 854, 66),
            ("trainer_pic", 854, 93),
            ("encounter_music", 854, 14),
            ("gender", 854, 2),
            ("party_0_species", 854, 411),
            ("party_1_species", 549, 365),
            ("party_2_species", 231, 204),
            ("party_3_species", 96, 96),
            ("party_4_species", 60, 60),
            ("party_5_species", 35, 35),
        ]
    );
}
