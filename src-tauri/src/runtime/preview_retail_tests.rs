//! `change_preview` against the real game. Nothing here keeps a copy of it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

use serde_json::{json, Value};

use super::preview_tests::{check_against_saving, other_values, trainer, Studio};
use super::{preview_records, RecordPreview};
use crate::adapters::gba_platform::GbaPlatformAdapter;
use crate::adapters::gen3_engine::tests::{has_own_moves, is_protected, retail_emerald, stored_in};
use crate::adapters::gen3_engine::Gen3Adapter;
use crate::runtime::edit_reasons::{listed_names, record_names};
use crate::runtime::entities::{
    reject_overlapping_patches, AdapterCatalog, EntityEditItem, MatchedRevision,
};
use crate::runtime::names::RecordNames;
use crate::runtime::registry::RuntimeError;
use crate::runtime::staged_edits::{check_for_suggesting, CHANGES_NOTHING};
use crate::runtime::writer::apply_patches;
use crate::sdk::{
    BaseProvenance, BytePatch, CapabilityDescriptor, EntityId, FieldDescriptor, FieldType,
    FieldValue, GameAdapter, PlatformAdapter, ProfileMatch, RecordView, StagedEdit,
};

/// The real game as a project would open it, plus what tells a right change from a wrong one.
struct RetailGame {
    rom: Vec<u8>,
    adapter: Arc<Gen3Adapter>,
    trainers: Vec<RecordView>,
}

impl RetailGame {
    fn open() -> Self {
        let (rom, adapter) = retail_emerald();
        let count = adapter.profile().tables.records["trainers"].count;
        let ids: Vec<EntityId> = (0..count).map(|id| id.to_string().into()).collect();
        let trainers: Result<_, _> = adapter.view_entities(&rom, "trainers", &ids).collect();
        let trainers = trainers.expect("every trainer reads");
        Self {
            rom,
            adapter: Arc::new(adapter),
            trainers,
        }
    }

    fn fields(&self) -> &[FieldDescriptor] {
        let schema = self.adapter.schemas().iter().find(|s| s.id == "trainers");
        &schema.expect("trainers").fields
    }

    fn revision(&self) -> MatchedRevision {
        let base_sha256 = self.adapter.profile().base_sha256.clone();
        let base = BaseProvenance {
            sha256: &base_sha256,
            rom: &self.rom,
        };
        MatchedRevision {
            rev: 0,
            capabilities: self.capabilities(&self.rom, base),
            rom: self.rom.clone(),
            base_rom: None,
            base_sha256,
            adapter: Arc::clone(&self.adapter) as Arc<dyn GameAdapter>,
            profile_id: String::new(),
        }
    }

    /// Fails if a project could no longer open this ROM's records.
    fn capabilities(&self, rom: &[u8], base: BaseProvenance<'_>) -> Vec<CapabilityDescriptor> {
        let header = GbaPlatformAdapter::new().probe_header(rom).expect("header");
        match self.adapter.match_rom_with_base(&header, rom, Some(base)) {
            ProfileMatch::Matched { capabilities, .. } => capabilities,
            ProfileMatch::DowngradedToLayer1 { reason } => panic!("no longer opens: {reason}"),
        }
    }

    fn named(&self, name: &str) -> usize {
        let name = FieldValue::Text(name.into());
        let is_named = |view: &RecordView| view.record.fields["trainer_name"] == name;
        self.trainers.iter().position(is_named).expect("trainer")
    }

    fn number(&self, id: usize, field: &str) -> usize {
        match self.trainers[id].record.fields[field] {
            FieldValue::U8(v) => v.into(),
            FieldValue::U16(v) => v.into(),
            ref other => panic!("{field} is {other:?}"),
        }
    }

    /// As a request sends them, so the values are read from JSON too.
    fn as_sent(edits: &[StagedEdit]) -> Vec<EntityEditItem> {
        let as_sent = |edit: &StagedEdit| {
            let fields = edit.changes.iter();
            EntityEditItem {
                schema_id: edit.schema_id.clone(),
                entity_id: edit.id.to_string(),
                fields: fields.map(|(f, v)| (f.clone(), json!(v))).collect(),
            }
        };
        edits.iter().map(as_sent).collect()
    }

    fn preview(&self, edits: &[StagedEdit]) -> Result<Vec<RecordPreview>, RuntimeError> {
        preview_records(self.revision(), &Self::as_sent(edits))
    }

    /// What suggesting these edits would store.
    fn patches(&self, edits: &[StagedEdit]) -> Result<Vec<BytePatch>, RuntimeError> {
        let catalog = AdapterCatalog::new(vec![Arc::clone(&self.adapter) as Arc<dyn GameAdapter>]);
        let (game, platform) = (self.revision(), GbaPlatformAdapter::new());
        let asked = Self::as_sent(edits);
        let checked = check_for_suggesting(&game, &platform, &catalog, &asked, |_, why| why);
        checked.map(|(_, patches)| patches)
    }

    fn values_to_try(&self, id: usize, field: &FieldDescriptor) -> Vec<FieldValue> {
        if is_protected(&self.trainers[id].record, &field.name) {
            return Vec::new();
        }
        other_values(field, &self.trainers[id])
    }

    /// Previews up to 100 edits, saves them in memory, and compares everything that can differ.
    fn check(&self, edits: &[StagedEdit]) {
        let shown = self.preview(edits).expect("preview");
        assert_eq!(shown.len(), edits.len());

        let base_sha256 = &self.adapter.profile().base_sha256;
        let base = BaseProvenance {
            sha256: base_sha256,
            rom: &self.rom,
        };
        let patches = self.patches(edits).expect("saving accepts these too");
        reject_overlapping_patches(&patches).expect("no overlap");
        let mut saved = self.rom.clone();
        apply_patches(&mut saved, &patches).expect("save");
        self.capabilities(&saved, base);

        let mut names_before = RecordNames::new(&*self.adapter, &self.rom);
        let mut names_after = RecordNames::new(&*self.adapter, &saved);
        let mut may_change: BTreeMap<usize, u8> = BTreeMap::new();
        for (edit, shown) in edits.iter().zip(&shown) {
            let id: usize = edit.id.as_str().parse().expect("id");
            let what = format!("trainer {id}, {:?}", edit.changes);
            assert_eq!(shown.error, None, "{what}");
            let before = names_before.tell_apart(self.trainers[id].clone());
            assert_eq!(shown.before, before, "{what}");
            let after = shown.after.as_ref().expect("after");
            let read_back = self.adapter.view_entity(&saved, "trainers", &edit.id);
            let read_back = names_after.tell_apart(read_back.expect("reads back"));
            assert_eq!(after, &read_back, "{what}");
            assert_eq!(
                shown.notes,
                self.adapter
                    .notes(&saved, &shown.before.record, &after.record),
                "{what}"
            );

            let before = &shown.before.record.fields;
            for (field, value) in &after.record.fields {
                let expected = edit.changes.get(field).unwrap_or(&before[field]);
                if field != "encounter_music_gender" {
                    assert_eq!(value, expected, "{what}: {field}");
                }
            }
            for field in edit.changes.keys() {
                for (offset, bits) in stored_in(&self.trainers[id].record, field) {
                    *may_change.entry(offset).or_default() |= bits;
                }
            }
        }

        let pages = self.rom.chunks(4096).zip(saved.chunks(4096));
        for (page, (old, new)) in pages.enumerate().filter(|(_, (old, new))| old != new) {
            for (i, (old, new)) in old.iter().zip(new).enumerate() {
                let offset = page * 4096 + i;
                let allowed = may_change.get(&offset).copied().unwrap_or(0);
                assert_eq!((old ^ new) & !allowed, 0, "0x{offset:X} changed too");
            }
        }
    }

    /// A new value for every editable field of every trainer but the party size.
    fn every_value_but_size(&self) -> Vec<StagedEdit> {
        let first_other = |id: usize, field: &FieldDescriptor| {
            let value = self.values_to_try(id, field).into_iter().next()?;
            Some((field.name.clone(), value))
        };
        let edit = |id: usize| {
            let fields = self.fields().iter().filter(|f| f.name != "party_size");
            trainer_edit(id, fields.filter_map(|f| first_other(id, f)).collect())
        };
        (0..self.trainers.len()).map(edit).collect()
    }

    /// The same with one party member fewer, which leaves the last one out of reach.
    fn every_value_with_a_smaller_party(&self) -> Vec<StagedEdit> {
        let smaller = |(id, mut edit): (usize, StagedEdit)| {
            let size = u8::try_from(self.number(id, "party_size")).expect("size");
            let last = size.checked_sub(1).filter(|&n| n > 0)?;
            edit.changes
                .retain(|field, _| !field.starts_with(&format!("party_{last}_")));
            edit.changes
                .insert("party_size".into(), FieldValue::U8(last));
            Some(edit)
        };
        let edits = self.every_value_but_size().into_iter();
        edits.enumerate().filter_map(smaller).collect()
    }

    fn check_all(&self, edits: &[StagedEdit]) {
        edits.chunks(100).for_each(|some| self.check(some));
    }
}

fn trainer_edit(id: usize, changes: BTreeMap<String, FieldValue>) -> StagedEdit {
    StagedEdit {
        schema_id: "trainers".into(),
        id: id.to_string().into(),
        changes,
    }
}

#[test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
fn every_retail_trainer_and_field_previews_what_saving_produces() {
    let game = RetailGame::open();
    let (mut edits, mut pairs) = (0, 0);
    for field in game.fields() {
        let values: Vec<Vec<FieldValue>> = game
            .trainers
            .iter()
            .enumerate()
            .map(|(id, _)| game.values_to_try(id, field))
            .collect();
        let most = values.iter().map(Vec::len).max().unwrap_or(0);
        let in_field = values.iter().filter(|v| !v.is_empty()).count();
        pairs += in_field;
        for nth in 0..most {
            let nth_values = values.iter().enumerate().filter_map(|(id, values)| {
                let change = (field.name.clone(), values.get(nth)?.clone());
                Some(trainer_edit(id, BTreeMap::from([change])))
            });
            let some: Vec<StagedEdit> = nth_values.collect();
            game.check_all(&some);
            edits += some.len();
        }
        println!("{}: {in_field} trainers, up to {most} values", field.name);
    }
    let totals = (game.trainers.len(), pairs, edits);
    println!("trainers, trainer fields, edits: {totals:?}");
    assert_eq!(totals, (855, 8_470, 27_671));
}

#[test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
fn changing_every_field_of_a_retail_trainer_at_once_also_matches() {
    let game = RetailGame::open();
    let same_size = game.every_value_but_size();
    game.check_all(&same_size);
    let smaller = game.every_value_with_a_smaller_party();
    game.check_all(&smaller);
    let changes = |edits: &[StagedEdit]| edits.iter().map(|e| e.changes.len()).sum::<usize>();
    let totals = [&same_size, &smaller].map(|edits| (edits.len(), changes(edits)));
    println!("trainers and values, then with a smaller party: {totals:?}");
    assert_eq!(totals, [(855, 7_921), (549, 5_236)]);
}

fn level_reason(party_size: usize) -> String {
    match party_size {
        0 => "Party 1 level: there is no party to change".into(),
        _ => "Party 1 level: must be 1 to 100".into(),
    }
}

#[test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
fn every_retail_trainer_refuses_what_saving_refuses() {
    let game = RetailGame::open();
    let base_sha256 = &game.adapter.profile().base_sha256;
    let base = BaseProvenance {
        sha256: base_sha256,
        rom: &game.rom,
    };
    let u8_value = |v: usize| FieldValue::U8(v.try_into().expect("u8"));
    let mut by_size: BTreeMap<usize, usize> = BTreeMap::new();
    for id in 0..game.trainers.len() {
        *by_size.entry(game.number(id, "party_size")).or_default() += 1;
    }
    println!("trainers by party size: {by_size:?}");
    let expected = [
        (0, 1),
        (1, 305),
        (2, 318),
        (3, 135),
        (4, 36),
        (5, 25),
        (6, 35),
    ];
    assert_eq!(by_size, expected.into());

    // A full party has no limit of its own, so the field's answers.
    const FULL_PARTY: &str = "Party size: must be 1 to 6";
    const ONLY_MEMBER: &str = "Party size: 1 of 1, can't grow yet";
    /// What is tried, on which field and with what value, and the reason, all by party size.
    type Case = (
        &'static str,
        fn(usize) -> (String, usize),
        fn(usize) -> String,
    );
    let cases: [Case; 8] = [
        (
            "one more member",
            |n| ("party_size".into(), n + 1),
            |n| match n {
                0 => "Party size: No party".into(),
                1 => ONLY_MEMBER.into(),
                6 => FULL_PARTY.into(),
                _ => format!("Party size: Can't grow past {n} yet"),
            },
        ),
        (
            "size 0",
            |_| ("party_size".into(), 0),
            |n| match n {
                0 => "Party size: there is no party to change".into(),
                1 => ONLY_MEMBER.into(),
                n => format!("Party size: must be 1 to {n}"),
            },
        ),
        ("level 0", |_| ("party_0_lvl".into(), 0), level_reason),
        ("level 101", |_| ("party_0_lvl".into(), 101), level_reason),
        (
            "a member past the last",
            |n| (format!("party_{n}_lvl"), 50),
            |n| match n {
                0 => "Party 1 level: there is no party to change".into(),
                6 => "This record has no value called 'party_6_lvl'".into(),
                _ => format!("Party {} level: the party has only {n}", n + 1),
            },
        ),
        (
            "gender 2",
            |_| ("gender".into(), 2),
            |_| "Gender: must be 0 to 1".into(),
        ),
        (
            "music 14",
            |_| ("encounter_music".into(), 14),
            |_| "Encounter music: must be 0 to 13".into(),
        ),
        (
            "an unknown field",
            |_| ("shoe_size".into(), 1),
            |_| "This record has no value called 'shoe_size'".into(),
        ),
    ];
    let mut refused = 0;
    for (what, change, reason) in &cases {
        let edits: Vec<StagedEdit> = (0..game.trainers.len())
            .map(|id| {
                let (field, value) = change(game.number(id, "party_size"));
                trainer_edit(id, BTreeMap::from([(field, u8_value(value))]))
            })
            .collect();
        for some in edits.chunks(100) {
            let saving = game
                .adapter
                .stage_each_with_base(&game.rom, some, Some(base))
                .expect("staged");
            let shown = game.preview(some).expect("preview");
            for (shown, saving) in shown.iter().zip(saving) {
                let id: usize = shown.entity_id.as_str().parse().expect("id");
                let size = game.number(id, "party_size");
                assert!(saving.is_err(), "{what}: saving accepts trainer {id}");
                assert_eq!(shown.before.record, game.trainers[id].record);
                assert!(
                    shown.after.is_none() && shown.notes.is_empty(),
                    "{what} {id}"
                );
                assert_eq!(shown.error.as_deref(), Some(&*reason(size)), "{what} {id}");
                refused += 1;
            }
        }
    }
    println!("{refused} edits refused, {} kinds", cases.len());
    assert_eq!(refused, 6_840);

    // Too big to be a level at all, beside an edit that works.
    for id in 1..game.trainers.len() {
        let level = |id: usize, level: u32| EntityEditItem {
            schema_id: "trainers".into(),
            entity_id: id.to_string(),
            fields: [("party_0_lvl".into(), json!({"kind": "u8", "value": level}))].into(),
        };
        let next = id % 854 + 1;
        let new = if game.number(next, "party_0_lvl") == 50 {
            51
        } else {
            50
        };
        let edits = [level(id, 300), level(next, new)];
        let shown = preview_records(game.revision(), &edits).expect("preview");
        assert_eq!(shown[0].error, Some(level_reason(1)), "{id}");
        assert_eq!((&shown[0].after, &shown[1].error), (&None, &None), "{id}");
        assert!(shown[1].after.is_some(), "{id}");
    }

    for field in game
        .fields()
        .iter()
        .filter(|f| is_protected(&game.trainers[0].record, &f.name))
    {
        let value = other_values(field, &game.trainers[0]).remove(0);
        let edit = trainer_edit(0, BTreeMap::from([(field.name.clone(), value)]));
        let shown = game.preview(&[edit]).expect("preview").remove(0);
        let reason = "would overwrite a part Cartridge uses to recognise the game";
        assert_eq!(shown.error, Some(format!("{}: {reason}", field.label)));
        assert_eq!(shown.after, None);
    }
}

#[tokio::test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
async fn retail_previews_match_a_saved_project() {
    let game = RetailGame::open();
    let sawyer = game.named("SAWYER");
    // Its members are twice as far apart as most.
    let custom_moves = (0..game.trainers.len())
        .find(|&id| has_own_moves(&game.trainers[id].record) && game.number(id, "party_size") > 1)
        .expect("a party with its own moves");
    for (id, expected) in [(sawyer, 7), (custom_moves, 10)] {
        let (rom, adapter) = retail_emerald();
        let studio = Studio::open("preview-retail", &rom, Arc::new(adapter)).await;
        let record = ("trainers", &*id.to_string());
        let saved = check_against_saving(&studio, &*game.adapter, record, 1).await;
        println!("trainer {id}: {saved} edits saved and read back");
        assert_eq!(saved, expected);
    }
}

#[test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
fn every_number_a_refusal_suggests_works_for_that_retail_trainer() {
    let game = RetailGame::open();
    let send = |some: &[(usize, Value)], field: &str| {
        let edit = |(id, value): &(usize, Value)| EntityEditItem {
            schema_id: "trainers".into(),
            entity_id: id.to_string(),
            fields: [(field.to_owned(), value.clone())].into(),
        };
        let edits: Vec<EntityEditItem> = some.iter().map(edit).collect();
        preview_records(game.revision(), &edits).expect("preview")
    };
    let (mut worked, mut no_choice) = (0, 0);
    let numbers = |f: &&FieldDescriptor| {
        !f.constraints.readonly && matches!(f.field_type, FieldType::U8 | FieldType::U16)
    };
    for field in game.fields().iter().filter(numbers) {
        let has_it = |id: &usize| {
            let record = &game.trainers[*id].record;
            record.fields.contains_key(&field.name) && !is_protected(record, &field.name)
        };
        let ids: Vec<usize> = (0..game.trainers.len()).filter(has_it).collect();
        for some in ids.chunks(100) {
            let wrong: Vec<_> = some
                .iter()
                .map(|id| (*id, json!({"kind": "text", "value": "x"})))
                .collect();
            let mut suggested = Vec::new();
            for (id, shown) in some.iter().zip(send(&wrong, &field.name)) {
                let error = shown.error.expect("text is not a number");
                match error.split_once(&format!("send {} as ", field.name)) {
                    Some((_, sent)) => {
                        suggested.push((*id, serde_json::from_str(sent).expect("json")));
                    }
                    None => {
                        assert!(game.number(*id, "party_size") < 2, "{id}: {error}");
                        no_choice += 1;
                    }
                }
            }
            if suggested.is_empty() {
                continue;
            }
            for ((id, value), shown) in suggested.iter().zip(send(&suggested, &field.name)) {
                // The number may be the one this trainer has.
                let has_it = value["value"] == game.number(*id, &field.name);
                let error = has_it.then(|| CHANGES_NOTHING.to_owned());
                assert_eq!(shown.error, error, "trainer {id}, {}: {value}", field.name);
                worked += 1;
            }
        }
    }
    println!("suggested numbers that work: {worked}; no other choice: {no_choice}");
    assert_eq!(no_choice, 306);
}

/// Saves up to 100 trainers as one suggestion, reads them back, and returns how many patches it had.
async fn save_as_one_suggestion(studio: &Studio, rev: usize, edits: &[StagedEdit]) -> usize {
    let stored = |proposal: &Value| -> Value {
        serde_json::from_str(proposal["patch_json"].as_str().expect("text")).expect("json")
    };
    let asked = |edit: &StagedEdit| json!({"schema_id": edit.schema_id, "entity_id": edit.id, "fields": edit.changes});
    let mut one_by_one = Vec::new();
    for edit in edits {
        let mut params = asked(edit);
        params["project_id"] = json!("p1");
        params["request_id"] = json!(format!("{rev}-{}", edit.id));
        params["expected_revision"] = json!(rev);
        let proposal = studio.call("entity_propose", params).await.expect("one");
        let patches = stored(&proposal)["patches"].as_array().cloned();
        one_by_one.extend(patches.expect("patches"));
    }

    let params = json!({
        "project_id": "p1", "request_id": format!("{rev}-all"), "expected_revision": rev,
        "edits": edits.iter().map(asked).collect::<Vec<_>>()
    });
    let proposal = studio.call("entity_batch_propose", params).await;
    let proposal = proposal.expect("batch");
    let payload = stored(&proposal);
    assert_eq!(payload["edits"], json!(edits));
    assert_eq!(payload["patches"], json!(one_by_one));

    let ids: Vec<&EntityId> = edits.iter().map(|e| &e.id).collect();
    let read = json!({"project_id": "p1", "schema_id": "trainers", "entity_ids": ids});
    let before = studio.call("entity_get_batch", read.clone()).await;
    let params = json!({"project_id": "p1", "proposal_id": proposal["id"]});
    studio.call("changes_commit", params).await.expect("commit");
    let after = studio.call("entity_get_batch", read).await.expect("read");
    let before = before.expect("read before");
    assert_eq!(after["rev"], rev + 1);
    for (nth, edit) in edits.iter().enumerate() {
        let fields = after["records"][nth]["fields"].as_object();
        for (field, value) in fields.expect("fields") {
            let unchanged = &before["records"][nth]["fields"][field];
            let expected = edit
                .changes
                .get(field)
                .map_or(unchanged.clone(), |v| json!(v));
            // This byte is music and gender together, which are checked on their own.
            if field != "encounter_music_gender" {
                assert_eq!(value, &expected, "trainer {}: {field}", edit.id);
            }
        }
    }
    one_by_one.len()
}

#[tokio::test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
async fn a_retail_suggestion_for_100_trainers_keeps_and_saves_every_value() {
    let game = RetailGame::open();
    let (rom, adapter) = retail_emerald();
    let studio = Studio::open("suggest-retail", &rom, Arc::new(adapter)).await;
    let mut rev = 0;
    let mut totals = Vec::new();
    for edits in [
        game.every_value_but_size(),
        game.every_value_with_a_smaller_party(),
    ] {
        let mut patches = 0;
        for some in edits.chunks(100) {
            patches += save_as_one_suggestion(&studio, rev, some).await;
            rev += 1;
        }
        let values: usize = edits.iter().map(|e| e.changes.len()).sum();
        totals.push((edits.len(), values, patches));
    }
    println!("{rev} suggestions; trainers, values, patches: {totals:?}");
    assert_eq!(
        totals.iter().map(|t| (t.0, t.1)).collect::<Vec<_>>(),
        [(855, 7_921), (549, 5_236)]
    );
}

#[tokio::test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
async fn a_refusal_names_each_retail_trainer_apart_from_the_others() {
    let game = RetailGame::open();
    let all = game.trainers.iter();
    let listed = listed_names(&*game.adapter, &game.rom, ["trainers"]);
    let names = record_names(
        game.adapter.schemas(),
        &listed,
        all.map(|v| ("trainers", v.record.id.as_str(), Some(v))),
    );
    let numbered = names.iter().filter(|n| n.ends_with(" in Trainers)"));
    let numbered = numbered.count();
    let distinct: BTreeSet<&String> = names.iter().collect();
    let nameless = names.iter().filter(|n| n.starts_with('#'));
    let nameless = nameless.count();
    println!(
        "trainers, sharing a name, nameless: {:?}",
        (names.len(), numbered, nameless)
    );
    assert_eq!(distinct.len(), 855);
    assert_eq!(names[0], "#0");
    assert_eq!(nameless, 1);

    let (rom, adapter) = retail_emerald();
    let studio = Studio::open("refuse-retail", &rom, Arc::new(adapter)).await;
    let sawyer = game.named("SAWYER");
    let others = (1..100).filter(|id| *id != sawyer);
    let mut edits: Vec<Value> = others
        .map(|id| trainer(&id.to_string(), "party_0_lvl", 50))
        .collect();
    edits.push(trainer(&sawyer.to_string(), "party_0_lvl", 101));
    let params =
        json!({"project_id": "p1", "request_id": "bad", "expected_revision": 0, "edits": edits});
    let start = Instant::now();
    let refused = studio.call("entity_batch_propose", params).await;
    println!("one bad level in {}: {:.1?}", edits.len(), start.elapsed());
    assert_eq!(
        refused.expect_err("level 101").to_string(),
        "SAWYER: Party 1 level: must be 1 to 100"
    );
}

/// Run with `--release`; a debug build is several times slower.
#[tokio::test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
async fn time_retail_previews() {
    let game = RetailGame::open();
    let sawyer = game.named("SAWYER").to_string();
    let (rom, adapter) = retail_emerald();
    let studio = Studio::open("preview-timing", &rom, Arc::new(adapter)).await;
    let hundred = |field: &str, value: u8| -> Value {
        (1..=100)
            .map(|id| trainer(&id.to_string(), field, value))
            .collect()
    };
    let open = json!([{"schema_id": "trainers", "entity_id": sawyer, "fields": {}}]);
    for version in ["the original", "an edited version"] {
        for (what, edits) in [
            ("open SAWYER", open.clone()),
            ("one level", json!([trainer(&sawyer, "party_0_lvl", 50)])),
            ("one class", json!([trainer(&sawyer, "trainer_class", 10)])),
            ("100 levels", hundred("party_0_lvl", 50)),
            ("100 classes", hundred("trainer_class", 10)),
        ] {
            let mut times = Vec::new();
            for _ in 0..10 {
                let start = Instant::now();
                studio.preview(edits.clone()).await;
                times.push(start.elapsed());
            }
            times.sort_unstable();
            println!(
                "{version}, {what}: median {:.1?}, slowest {:.1?}",
                times[5], times[9]
            );
        }
        for (what, edits) in [
            (
                "suggest one level",
                json!([trainer(&sawyer, "party_0_lvl", 50)]),
            ),
            ("suggest 100 levels", hundred("party_0_lvl", 51)),
        ] {
            let mut times = Vec::new();
            for time in 0..10 {
                let suggestion = json!({
                    "project_id": "p1", "request_id": format!("{version} {what} {time}"),
                    "expected_revision": i64::from(version != "the original"), "edits": edits
                });
                let start = Instant::now();
                let staged = studio.call("entity_batch_propose", suggestion).await;
                times.push(start.elapsed());
                staged.expect("suggest");
            }
            times.sort_unstable();
            println!(
                "{version}, {what}: median {:.1?}, slowest {:.1?}",
                times[5], times[9]
            );
        }
        if version == "the original" {
            studio
                .save(0, json!([trainer("2", "party_0_lvl", 50)]))
                .await;
        }
    }
}
