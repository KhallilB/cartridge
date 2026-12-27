use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};

use crate::adapters::gen3_engine::tests::{
    synthetic_emerald_fixture, CLASS_NAMES_AT, SPECIES_NAMES_AT,
};
use crate::runtime::entities::tests::{build_runtime, TempDir};
use crate::runtime::registry::{CommandContext, CommandRegistry, RuntimeError};
use crate::sdk::{
    AdapterError, BytePatch, CapabilityDescriptor, CapabilityKind, EntityId, EntityRecord,
    EntitySchema, EntitySummary, FieldConstraints, FieldDescriptor, FieldDisplay, FieldType,
    FieldValue, GameAdapter, Outcome, OutcomeNote, OutcomePart, OutcomePiece, Picture,
    ProfileMatch, RecordView, RomHeader, ScaledIntValue, StagedEdit,
};

pub(crate) struct Studio {
    dir: TempDir,
    reg: Arc<CommandRegistry>,
    pub(crate) ctx: CommandContext,
}

impl Studio {
    pub(crate) async fn open(label: &str, rom: &[u8], adapter: Arc<dyn GameAdapter>) -> Self {
        let dir = TempDir::new(label);
        let (reg, ctx) = build_runtime(&dir.0, adapter);
        ctx.writer
            .create_project("p1", "Test game", rom)
            .await
            .expect("create project");
        Self { dir, reg, ctx }
    }

    async fn emerald(label: &str) -> Self {
        let (rom, adapter) = synthetic_emerald_fixture();
        Self::open(label, &rom, Arc::new(adapter)).await
    }

    async fn dungeon(label: &str, adapter: DungeonAdapter) -> Self {
        Self::open(label, &dungeon_rom(), Arc::new(adapter)).await
    }

    pub(crate) async fn call(&self, command: &str, params: Value) -> Result<Value, RuntimeError> {
        self.reg.dispatch(command, params, &self.ctx).await
    }

    pub(crate) async fn preview(&self, edits: Value) -> Value {
        self.call(
            "change_preview",
            json!({"project_id": "p1", "edits": edits}),
        )
        .await
        .expect("preview")
    }

    pub(crate) async fn propose(&self, rev: i64, edits: Value) -> Result<Value, RuntimeError> {
        let params = json!({
            "project_id": "p1", "request_id": format!("r{rev}"), "expected_revision": rev, "edits": edits
        });
        self.call("entity_batch_propose", params).await
    }

    pub(crate) async fn save(&self, rev: i64, edits: Value) {
        let proposal = self.propose(rev, edits).await.expect("propose");
        self.call(
            "changes_commit",
            json!({"project_id": "p1", "proposal_id": proposal["id"]}),
        )
        .await
        .expect("commit");
    }

    async fn stored(&self) -> (usize, usize, usize) {
        let blobs = self.dir.0.join("blobs").join("sha256");
        (
            self.ctx
                .writer
                .list_revisions("p1")
                .await
                .expect("revisions")
                .len(),
            self.ctx
                .writer
                .list_proposals("p1")
                .await
                .expect("proposals")
                .len(),
            fs::read_dir(blobs).expect("blob folder").count(),
        )
    }
}

fn u8_edit(schema: &str, id: &str, field: &str, value: u8) -> Value {
    json!({"schema_id": schema, "entity_id": id, "fields": {field: {"kind": "u8", "value": value}}})
}

pub(super) fn trainer(id: &str, field: &str, value: u8) -> Value {
    u8_edit("trainers", id, field, value)
}

/// Valid values for this field other than its current one. Empty when there is only one choice.
pub(super) fn other_values(field: &FieldDescriptor, view: &RecordView) -> Vec<FieldValue> {
    let Some(current) = view.record.fields.get(&field.name) else {
        return Vec::new();
    };
    if field.constraints.readonly || field.display.technical {
        return Vec::new();
    }
    if let FieldType::Text { max_len } = field.field_type {
        return vec![
            FieldValue::Text("Zed".into()),
            FieldValue::Text("Z".repeat(max_len)),
        ];
    }
    if let FieldValue::Bool(v) = *current {
        return vec![FieldValue::Bool(!v)];
    }
    if let FieldType::ScaledInt(spec) = field.field_type {
        let cur_display = match *current {
            FieldValue::ScaledInt(v) => v.display,
            _ => None,
        };
        let mut out = Vec::new();
        for d in [0, 15.min(spec.display_max), spec.display_max] {
            if Some(d) != cur_display {
                let candidate = FieldValue::ScaledInt(ScaledIntValue {
                    display: Some(d),
                    raw: spec.display_to_raw(d),
                });
                if !out.contains(&candidate) {
                    out.push(candidate);
                }
            }
        }
        return out;
    }
    if let FieldType::Bitset {
        ref bits,
        min_selected,
        ..
    } = field.field_type
    {
        let cur_mask = match *current {
            FieldValue::Bitset(m) => m,
            _ => 0,
        };
        let need = usize::from(min_selected.unwrap_or(1)).max(1);
        let first_mask: u32 = bits
            .iter()
            .take(need)
            .fold(0, |acc, f| acc | (1u32 << f.bit));
        let alt_mask: u32 = bits
            .iter()
            .rev()
            .take(need)
            .fold(0, |acc, f| acc | (1u32 << f.bit));
        let mut out = Vec::new();
        for m in [first_mask, alt_mask] {
            if m != cur_mask && !out.contains(&FieldValue::Bitset(m)) {
                out.push(FieldValue::Bitset(m));
            }
        }
        return out;
    }
    if let FieldType::List(ref spec) = field.field_type {
        let min_item = spec.item_constraints.min.unwrap_or(1);
        let max_item = spec.item_constraints.max.unwrap_or(min_item.max(1));
        let mk_item = |v: i64| match *spec.item_type {
            FieldType::U8 => FieldValue::U8(v.try_into().expect("u8")),
            FieldType::U16 => FieldValue::U16(v.try_into().expect("u16")),
            _ => panic!("unsupported list item type for {}", field.name),
        };
        let count = spec.min_len.max(1).min(spec.max_len);
        let first = FieldValue::List(vec![mk_item(min_item); count]);
        let second = FieldValue::List(vec![mk_item(max_item); count]);
        let mut out = Vec::new();
        for candidate in [first, second] {
            if &candidate != current && !out.contains(&candidate) {
                out.push(candidate);
            }
        }
        return out;
    }
    let (now, widest) = match *current {
        FieldValue::U8(v) => (i64::from(v), i64::from(u8::MAX)),
        FieldValue::U16(v) => (i64::from(v), i64::from(u16::MAX)),
        _ => panic!("no test values for {}", field.name),
    };
    let limit = view.limits.get(&field.name);
    let min = limit.map_or(field.constraints.min, |l| l.min).unwrap_or(0);
    let max = limit
        .map_or(field.constraints.max, |l| l.max)
        .unwrap_or(widest);
    let mut values = vec![min, max, (now + 1).min(max), (now - 1).max(min)];
    values.sort_unstable();
    values.dedup();
    values.retain(|v| *v != now);
    values
        .into_iter()
        .map(|v| match current {
            FieldValue::U8(_) => FieldValue::U8(v.try_into().expect("u8")),
            _ => FieldValue::U16(v.try_into().expect("u16")),
        })
        .collect()
}

/// Previews, saves and reads back each value in turn, each on top of the last. Returns how many.
pub(crate) async fn check_against_saving(
    studio: &Studio,
    adapter: &dyn GameAdapter,
    (schema_id, id): (&str, &str),
    values_per_field: usize,
) -> usize {
    let schema = adapter.schemas().iter().find(|s| s.id == schema_id);
    // Party size last, because a smaller party has fewer members to edit.
    let (size, others): (Vec<_>, Vec<_>) = schema
        .expect("schema")
        .fields
        .iter()
        .partition(|f| f.name == "party_size");
    let mut rev = 0;
    for field in others.into_iter().chain(size) {
        let open = studio
            .preview(json!([{"schema_id": schema_id, "entity_id": id, "fields": {}}]))
            .await;
        let view: RecordView =
            serde_json::from_value(open["records"][0]["before"].clone()).expect("view");
        let values = other_values(field, &view);
        for value in values.into_iter().take(values_per_field) {
            let edits =
                json!([{"schema_id": schema_id, "entity_id": id, "fields": {&field.name: value}}]);
            let preview = studio.preview(edits.clone()).await;
            let shown = &preview["records"][0];
            assert_eq!(shown["error"], Value::Null, "{}", field.name);
            assert_eq!(
                shown["after"]["record"]["fields"][&field.name],
                json!(value)
            );

            studio.save(rev, edits).await;
            rev += 1;
            let saved = studio
                .call(
                    "entity_get",
                    json!({"project_id": "p1", "schema_id": schema_id, "entity_id": id}),
                )
                .await
                .expect("entity_get");
            assert_eq!(saved["rev"], rev);
            for part in ["record", "names", "limits", "availability", "derived"] {
                assert_eq!(shown["after"][part], saved[part], "{} {part}", field.name);
            }
            // entity_get leaves the outcome out, so compare that with the saved version's own view.
            let reopened = studio
                .preview(json!([{"schema_id": schema_id, "entity_id": id, "fields": {}}]))
                .await;
            assert_eq!(
                shown["after"], reopened["records"][0]["before"],
                "{}",
                field.name
            );
        }
    }
    usize::try_from(rev).expect("count")
}

#[tokio::test]
async fn after_equals_what_saving_produces() {
    let studio = Studio::emerald("preview-saves").await;
    let (_, adapter) = synthetic_emerald_fixture();
    // Name, class, picture, bag items, double battle, AI flags, music, gender, two members' species/lvl/iv, party size.
    assert_eq!(
        check_against_saving(&studio, &adapter, ("trainers", "1"), 1).await,
        15
    );
}

#[tokio::test]
async fn preview_updates_derived_traits_in_after_when_renaming_trainer_or_toggling_double_battle() {
    use crate::adapters::gen3::derived::tests::derived_practice_fixture;
    use crate::sdk::{DerivedValue, ValueOrigin};

    let (rom, adapter) = derived_practice_fixture();
    let studio = Studio::open("preview-derived-live", &rom, Arc::new(adapter)).await;

    let find = |view: &RecordView, id: &str| -> DerivedValue {
        view.derived
            .iter()
            .find(|d| d.id == id)
            .cloned()
            .unwrap_or_else(|| panic!("missing derived '{id}' in {:?}", view.derived))
    };

    // Renaming REX -> RIA updates slot 0 (Style0 -> Style11) and slot 1 (Style13 -> Style10) live with decided_by links intact.
    let rename = studio
        .preview(json!([{
            "schema_id": "trainers",
            "entity_id": "1",
            "fields": {"trainer_name": {"kind": "text", "value": "RIA"}}
        }]))
        .await;
    let rec = &rename["records"][0];
    assert_eq!(rec["error"], Value::Null);
    let before: RecordView = serde_json::from_value(rec["before"].clone()).expect("before");
    let after: RecordView = serde_json::from_value(rec["after"].clone()).expect("after");
    assert_eq!(find(&before, "party_0_nature").value, "Style0");
    assert_eq!(find(&before, "party_1_nature").value, "Style13");
    let after_n0 = find(&after, "party_0_nature");
    let after_n1 = find(&after, "party_1_nature");
    assert_eq!(after_n0.value, "Style11");
    assert_eq!(after_n1.value, "Style10");
    assert!(after_n0.decided_by.contains(&ValueOrigin::Field {
        field: "trainer_name".into(),
        label: "Name".into(),
    }));
    assert!(after_n0.decided_by.contains(&ValueOrigin::Field {
        field: "double_battle".into(),
        label: "Double battle".into(),
    }));

    // Toggling double_battle false -> true updates salt 0x88 -> 0x80 (Style0 -> Style17) with decided_by intact.
    let double = studio
        .preview(json!([{
            "schema_id": "trainers",
            "entity_id": "1",
            "fields": {"double_battle": {"kind": "bool", "value": true}}
        }]))
        .await;
    let rec = &double["records"][0];
    assert_eq!(rec["error"], Value::Null);
    let before: RecordView = serde_json::from_value(rec["before"].clone()).expect("before");
    let after: RecordView = serde_json::from_value(rec["after"].clone()).expect("after");
    assert_eq!(find(&before, "party_0_nature").value, "Style0");
    let after_double_n0 = find(&after, "party_0_nature");
    assert_eq!(after_double_n0.value, "Style17");
    assert!(after_double_n0.decided_by.contains(&ValueOrigin::Field {
        field: "double_battle".into(),
        label: "Double battle".into(),
    }));

    // Attempting to preview an edit to a CanBeStored or NotStored field fails with its declared reason.
    let refused = studio
        .preview(json!([
            {
                "schema_id": "trainers",
                "entity_id": "1",
                "fields": {"party_0_held_item": {"kind": "u16", "value": 5}}
            },
            {
                "schema_id": "trainers",
                "entity_id": "2",
                "fields": {"party_0_evs": {"kind": "u8", "value": 10}}
            }
        ]))
        .await;
    assert_eq!(
        refused["records"][0]["error"],
        "Party 1 item: This layout does not store held items yet."
    );
    assert_eq!(
        refused["records"][1]["error"],
        "Party 1 EVs: Always 0 on normal trainers; changing them requires new game code."
    );
}

#[tokio::test]
async fn previewing_changes_nothing() {
    let studio = Studio::emerald("preview-stores-nothing").await;
    let before = studio.stored().await;
    studio
        .preview(json!([
            trainer("1", "party_0_lvl", 40),
            trainer("2", "party_0_lvl", 0)
        ]))
        .await;
    assert_eq!(studio.stored().await, before);
}

#[tokio::test]
async fn one_bad_edit_does_not_hide_the_others() {
    let studio = Studio::emerald("preview-bad-edit").await;
    let edits = json!([
        trainer("1", "party_0_lvl", 40),
        trainer("2", "party_size", 2)
    ]);
    let preview = studio.preview(edits).await;
    let [good, bad] = &preview["records"].as_array().expect("records")[..] else {
        panic!("expected two records");
    };
    assert_eq!(
        good["after"]["record"]["fields"]["party_0_lvl"]["value"],
        40
    );
    assert_eq!(good["error"], Value::Null);
    assert_eq!(bad["before"]["record"]["fields"]["party_size"]["value"], 1);
    assert_eq!(bad["after"], Value::Null);
    assert_eq!(bad["notes"], json!([]));
    assert_eq!(bad["error"], "Party size: 1 of 1, can't grow yet");
}

#[tokio::test]
async fn a_refused_value_says_what_would_work() {
    let studio = Studio::emerald("preview-reasons").await;
    for (id, field, value, reason) in [
        (
            "1",
            "party_size",
            json!({"kind": "u8", "value": 0}),
            "Party size: must be 1 to 2",
        ),
        (
            "0",
            "party_size",
            json!({"kind": "u8", "value": 1}),
            "Party size: No party",
        ),
        (
            "1",
            "party_0_lvl",
            json!({"kind": "u8", "value": 101}),
            "Party 1 level: must be 1 to 100",
        ),
        (
            "1",
            "party_0_species",
            json!({"kind": "u16", "value": 412}),
            "Party 1 species: must be 1 to 411",
        ),
        (
            "1",
            "party_2_lvl",
            json!({"kind": "u8", "value": 5}),
            "Party 3 level: the party has only 2",
        ),
        (
            "1",
            "gender",
            json!({"kind": "u8", "value": 2}),
            "Gender: must be 0 to 1",
        ),
        (
            "1",
            "gender",
            json!({"kind": "u16", "value": 1}),
            r#"Gender: send gender as {"kind":"u8","value":1}"#,
        ),
        (
            "1",
            "party_ptr",
            json!({"kind": "pointer", "value": 1}),
            "Party pointer: can't be changed",
        ),
        (
            "1",
            "trainer_name",
            json!({"kind": "text", "value": "A".repeat(12)}),
            "Name: can have at most 11 characters",
        ),
        (
            "1",
            "trainer_name",
            json!({"kind": "text", "value": "A@B"}),
            "Name: can't use the character '@'",
        ),
        (
            "1",
            "nope",
            json!({"kind": "u8", "value": 1}),
            "This record has no value called 'nope'",
        ),
        // These never become a value at all: too big for a byte, or the wrong kind.
        (
            "1",
            "party_0_lvl",
            json!({"kind": "u8", "value": 300}),
            "Party 1 level: must be 1 to 100",
        ),
        (
            "1",
            "gender",
            json!({"kind": "u8", "value": -1}),
            "Gender: must be 0 to 1",
        ),
        (
            "1",
            "party_size",
            json!({"kind": "u8", "value": 300}),
            "Party size: Can't grow past 2 yet",
        ),
        (
            "1",
            "trainer_class",
            json!({"kind": "u8", "value": 300}),
            "Class: must be 0 to 65",
        ),
        (
            "1",
            "trainer_class",
            json!({"kind": "u8", "value": 66}),
            "Class: must be 0 to 65",
        ),
        (
            "1",
            "trainer_pic",
            json!({"kind": "u8", "value": 93}),
            "Picture: must be 0 to 92",
        ),
        (
            "1",
            "party_0_lvl",
            json!({"kind": "u8", "value": 1.5}),
            r#"Party 1 level: send party_0_lvl as {"kind":"u8","value":5}"#,
        ),
        (
            "1",
            "party_0_lvl",
            json!(40),
            r#"Party 1 level: send party_0_lvl as {"kind":"u8","value":40}"#,
        ),
        (
            "1",
            "party_0_lvl",
            json!(300),
            "Party 1 level: must be 1 to 100",
        ),
        (
            "1",
            "party_0_lvl",
            json!({"kind": "u16", "value": 200}),
            "Party 1 level: must be 1 to 100",
        ),
        // This trainer allows sizes 1 and 2, and trainer 0 allows none.
        (
            "1",
            "party_size",
            json!({"kind": "u8", "value": 1.5}),
            r#"Party size: send party_size as {"kind":"u8","value":2}"#,
        ),
        (
            "0",
            "party_size",
            json!({"kind": "u16", "value": 0}),
            "Party size: No party",
        ),
        // No number works for a member the party doesn't have.
        (
            "1",
            "party_2_lvl",
            json!({"kind": "u16", "value": 5}),
            "Party 3 level: the party has only 2",
        ),
        (
            "1",
            "party_0_species",
            json!({"kind": "u8", "value": 40}),
            r#"Party 1 species: send party_0_species as {"kind":"u16","value":40}"#,
        ),
        (
            "1",
            "trainer_name",
            json!({"kind": "text", "value": 5}),
            r#"Name: send trainer_name as {"kind":"text","value":"A"}"#,
        ),
        (
            "1",
            "trainer_name",
            json!({"kind": "enum", "value": "JO"}),
            r#"Name: send trainer_name as {"kind":"text","value":"JO"}"#,
        ),
        // Too long to suggest.
        (
            "1",
            "trainer_name",
            json!("A".repeat(20)),
            r#"Name: send trainer_name as {"kind":"text","value":"A"}"#,
        ),
        (
            "1",
            "party_ptr",
            json!({"kind": "pointer", "value": -1}),
            "Party pointer: can't be changed",
        ),
        (
            "1",
            "nope",
            json!({"kind": "u8", "value": 300}),
            "This record has no value called 'nope'",
        ),
    ] {
        let edits =
            json!([{"schema_id": "trainers", "entity_id": id, "fields": {field: value.clone()}}]);
        let shown = &studio.preview(edits.clone()).await["records"][0];
        assert_eq!(shown["error"], reason);
        assert_eq!(shown["after"], Value::Null, "{field}");

        let batch = studio.propose(0, edits).await.expect_err(field);
        // Trainer 0 has no name, so the record list numbers it.
        let name = if id == "0" { "#0" } else { "MAY" };
        assert_eq!(batch.to_string(), format!("{name}: {reason}"));
        let one = studio
            .call(
                "entity_propose",
                json!({
                    "project_id": "p1", "request_id": "one", "expected_revision": 0,
                    "schema_id": "trainers", "entity_id": id, "fields": {field: value}
                }),
            )
            .await
            .expect_err(field);
        assert_eq!(one.to_string(), reason);
        assert_eq!(
            (batch.code(), one.code()),
            ("INVALID_PARAMS", "INVALID_PARAMS")
        );
    }
}

#[tokio::test]
async fn a_number_too_big_to_store_leaves_the_other_records_working() {
    let studio = Studio::emerald("preview-too-big-number").await;
    let edits = json!([
        trainer("1", "party_0_lvl", 40),
        {"schema_id": "trainers", "entity_id": "2", "fields": {
            "party_0_lvl": {"kind": "u8", "value": 300},
            "gender": {"kind": "u8", "value": 1}
        }}
    ]);
    let preview = studio.preview(edits).await;
    let records = &preview["records"];
    let level = &records[0]["after"]["record"]["fields"]["party_0_lvl"];
    assert_eq!(
        (&level["value"], &records[0]["error"]),
        (&json!(40), &Value::Null)
    );
    assert_eq!(records[1]["entity_id"], "2");
    assert_eq!(records[1]["before"]["names"]["gender"], "Male");
    assert_eq!(records[1]["after"], Value::Null);
    assert_eq!(records[1]["error"], "Party 1 level: must be 1 to 100");
}

#[tokio::test]
async fn a_wrong_kind_of_value_says_which_kind_is_needed() {
    let studio = Studio::dungeon("preview-kinds-needed", DungeonAdapter::default()).await;
    for (field, fits, plain, needed) in [
        ("lit", json!(false), json!(true), ["Lit", "bool", ""]),
        ("sign", json!("Exit"), json!("A"), ["Sign", "text", ""]),
        ("map", json!(300), json!(0), ["Map", "pointer", ""]),
        (
            "light",
            json!("sun"),
            json!("torch"),
            ["Light", "enum", ", one of: torch, sun"],
        ),
        (
            "mark",
            json!([1, 2]),
            json!([0, 0]),
            ["Mark", "bytes", ", always 2 bytes"],
        ),
        ("owner", json!("7"), json!("1"), ["Owner", "entity_ref", ""]),
    ] {
        let [label, kind, more] = needed;
        // The value alone, the wrong kind around it, and a value that can't be used.
        // The adapter refuses the last, and doesn't say what was sent.
        for (sent, shown) in [
            (fits.clone(), &fits),
            (json!({"kind": "u8", "value": fits}), &fits),
            (json!({"kind": "u8", "value": -1}), &plain),
            (json!({"kind": "u8", "value": 1}), &plain),
        ] {
            let edits = json!([{"schema_id": "rooms", "entity_id": "1", "fields": {field: sent}}]);
            let example = json!({"kind": kind, "value": shown});
            assert_eq!(
                studio.preview(edits).await["records"][0]["error"],
                format!("{label}: send {field} as {example}{more}")
            );
        }
    }
}

#[tokio::test]
async fn a_record_that_does_not_exist_fails_the_call_and_is_named() {
    let studio = Studio::emerald("preview-no-record").await;
    let edits = json!([
        trainer("1", "party_0_lvl", 40),
        trainer("99", "party_0_lvl", 40)
    ]);
    let params = json!({"project_id": "p1", "edits": edits});
    for err in [
        studio
            .call("change_preview", params)
            .await
            .expect_err("preview"),
        studio.propose(0, edits).await.expect_err("propose"),
    ] {
        assert_eq!(err.to_string(), "There is no record 99 in Trainers");
        assert_eq!(err.code(), "INVALID_PARAMS");
    }

    // A bad value doesn't hide that, and the record is still named once.
    for (field, value) in [
        ("party_0_lvl", json!({"kind": "u8", "value": 300})),
        ("party_0_lvl", json!(40)),
        ("nope", json!(40)),
    ] {
        let fields = json!({field: value});
        let edits = json!([
            trainer("1", "party_0_lvl", 40),
            {"schema_id": "trainers", "entity_id": "99", "fields": fields}
        ]);
        let one = json!({
            "project_id": "p1", "request_id": "one", "expected_revision": 0,
            "schema_id": "trainers", "entity_id": "99", "fields": fields
        });
        for err in [
            studio.propose(0, edits).await.expect_err("propose"),
            studio.call("entity_propose", one).await.expect_err("one"),
        ] {
            assert_eq!(err.to_string(), "There is no record 99 in Trainers");
        }
    }
}

#[tokio::test]
async fn a_member_whose_name_repeats_shows_its_number_in_the_result_too() {
    let studio = Studio::emerald("preview-repeated-member").await;
    let (rom, _) = synthetic_emerald_fixture();
    let second = &rom[SPECIES_NAMES_AT + 11..SPECIES_NAMES_AT + 22];
    let renamed = json!({
        "id": "twin", "project_id": "p1", "request_id": "twin", "expected_revision": 0,
        "what_changes": "Two kinds of monster have the same name",
        "patches": [{"name": "Third name", "offset": SPECIES_NAMES_AT + 22, "bytes": second}]
    });
    studio
        .call("changes_propose", renamed)
        .await
        .expect("propose");
    let twin = json!({"project_id": "p1", "proposal_id": "twin"});
    studio.call("changes_commit", twin).await.expect("commit");

    let edit = json!({"schema_id": "trainers", "entity_id": "1", "fields": {
        "party_0_species": {"kind": "u16", "value": 1},
        "party_1_species": {"kind": "u16", "value": 2}
    }});
    let after = &studio.preview(json!([edit])).await["records"][0]["after"];
    let titles = |i: usize| after["outcome"]["members"][i]["title"]["text"].clone();
    assert_eq!([titles(0), titles(1)], ["Emberfox (1)", "Emberfox (2)"]);
}

#[tokio::test]
async fn a_damaged_name_table_leaves_numbers_in_a_preview() {
    let studio = Studio::emerald("preview-damaged-names").await;
    // Class 1's name never ends, so no class has a name.
    studio
        .call(
            "changes_propose",
            json!({
                "id": "names", "project_id": "p1", "request_id": "names", "expected_revision": 0,
                "what_changes": "Something in the test game changes",
                "patches": [{"name": "Test part", "offset": CLASS_NAMES_AT + 13, "bytes": vec![0xBB; 13]}]
            }),
        )
        .await
        .expect("propose");
    studio
        .call(
            "changes_commit",
            json!({"project_id": "p1", "proposal_id": "names"}),
        )
        .await
        .expect("commit");

    let shown = &studio
        .preview(json!([trainer("1", "trainer_class", 2)]))
        .await["records"][0];
    assert_eq!(shown["error"], Value::Null);
    assert_eq!(
        shown["after"]["record"]["fields"]["trainer_class"]["value"],
        2
    );
    for view in ["before", "after"] {
        assert_eq!(shown[view]["names"].get("trainer_class"), None);
        assert_eq!(shown[view]["names"]["gender"], "Male");
        assert_eq!(shown[view]["outcome"]["main"]["title"]["text"], "MAY");
    }
}

#[tokio::test]
async fn an_adapter_that_skips_or_adds_a_record_is_an_error() {
    for miscount in [-1, 1] {
        let adapter = DungeonAdapter {
            miscount,
            ..DungeonAdapter::default()
        };
        let studio = Studio::dungeon("preview-miscount", adapter).await;
        // Two groups, so a missing view can't be made up for by the next group.
        let edits = ["rooms", "halls"]
            .map(|kind| json!({"schema_id": kind, "entity_id": "1", "fields": {}}));
        let err = studio
            .call(
                "change_preview",
                json!({"project_id": "p1", "edits": edits}),
            )
            .await
            .expect_err("wrong number of records");
        assert_eq!(err.code(), "INTERNAL", "{miscount}");
    }
}

#[tokio::test]
async fn no_edits_returns_the_record_as_it_is() {
    let studio = Studio::emerald("preview-open").await;
    let preview = studio
        .preview(json!([{"schema_id": "trainers", "entity_id": "1", "fields": {}}]))
        .await;
    assert_eq!(preview["project_id"], "p1");
    assert_eq!(preview["rev"], 0);
    let record = &preview["records"][0];
    assert_eq!(record["schema_id"], "trainers");
    assert_eq!(record["entity_id"], "1");
    assert_eq!(
        record["before"]["outcome"]["main"]["title"]["text"],
        "GUARD MAY"
    );
    assert_eq!(record["after"], record["before"]);
    assert_eq!(record["notes"], json!([]));
    assert_eq!(record["error"], Value::Null);
}

#[tokio::test]
async fn edits_to_one_record_are_previewed_together() {
    let studio = Studio::emerald("preview-merge").await;
    let edits = json!([
        trainer("1", "encounter_music", 4),
        trainer("1", "gender", 1)
    ]);
    let preview = studio.preview(edits).await;
    assert_eq!(preview["records"].as_array().map(Vec::len), Some(1));
    let fields = &preview["records"][0]["after"]["record"]["fields"];
    assert_eq!(fields["encounter_music"]["value"], 4);
    assert_eq!(fields["gender"]["value"], 1);
}

#[tokio::test]
async fn records_of_several_kinds_keep_their_order() {
    let studio = Studio::dungeon("preview-kinds", DungeonAdapter::default()).await;
    let asked = [
        ("rooms", "0"),
        ("halls", "1"),
        ("halls", "3"),
        ("rooms", "2"),
    ];
    let edits = asked.map(|(kind, id)| json!({"schema_id": kind, "entity_id": id, "fields": {}}));
    let preview = studio.preview(json!(edits)).await;
    for (index, (kind, id)) in asked.into_iter().enumerate() {
        let shown = &preview["records"][index];
        assert_eq!(
            (&shown["schema_id"], &shown["entity_id"]),
            (&json!(kind), &json!(id))
        );
        let read = &shown["after"]["record"];
        assert_eq!(
            (&read["schema_id"], &read["id"]),
            (&json!(kind), &json!(id))
        );
    }
}

#[tokio::test]
async fn a_record_without_edits_shows_what_the_others_did() {
    let studio = Studio::dungeon("preview-linked", DungeonAdapter::default()).await;
    let edits = json!([
        u8_edit("rooms", "1", "monster", 2),
        {"schema_id": "rooms", "entity_id": "2", "fields": {}}
    ]);
    let preview = studio.preview(edits).await;
    let behind_the_door = |view: &str| {
        let room = &preview["records"][1][view];
        room["outcome"]["members"][0]["title"]["text"].clone()
    };
    assert_eq!(behind_the_door("before"), "Bat");
    assert_eq!(behind_the_door("after"), "Dragon");
}

#[tokio::test]
async fn an_older_version_can_be_previewed() {
    let studio = Studio::emerald("preview-older").await;
    studio
        .save(0, json!([trainer("1", "party_0_lvl", 40)]))
        .await;
    for (rev, answered, level) in [(Some(0), 0, 15), (None, 1, 40)] {
        let mut params = json!({"project_id": "p1", "edits": [trainer("1", "party_1_lvl", 50)]});
        if let Some(rev) = rev {
            params["rev"] = json!(rev);
        }
        let preview = studio
            .call("change_preview", params)
            .await
            .expect("preview");
        assert_eq!(preview["rev"], answered);
        let after = &preview["records"][0]["after"]["record"]["fields"];
        assert_eq!(after["party_0_lvl"]["value"], level);
        assert_eq!(after["party_1_lvl"]["value"], 50);
    }
}

#[tokio::test]
async fn a_reply_over_one_mebibyte_says_ask_for_fewer() {
    let adapter = DungeonAdapter {
        name_len: 200_000,
        ..DungeonAdapter::default()
    };
    let studio = Studio::dungeon("preview-too-big", adapter).await;
    let rooms = |count: usize| {
        let edits = (0..count)
            .map(|id| json!({"schema_id": "rooms", "entity_id": id.to_string(), "fields": {}}));
        json!({"project_id": "p1", "edits": edits.collect::<Vec<_>>()})
    };
    assert!(studio.call("change_preview", rooms(2)).await.is_ok());
    // Before alone fits, so After has to count too.
    let err = studio
        .call("change_preview", rooms(4))
        .await
        .expect_err("over the limit");
    assert_eq!(err.code(), "INVALID_PARAMS");
    assert!(err.to_string().contains("ask for fewer"), "{err}");
}

#[tokio::test]
async fn too_few_or_too_many_edits_says_how_many_work() {
    let studio = Studio::emerald("preview-count").await;
    let edit = json!({"schema_id": "trainers", "entity_id": "0", "fields": {}});
    for count in [0, 101] {
        let edits = Value::from(vec![edit.clone(); count]);
        let preview = json!({"project_id": "p1", "edits": edits});
        for result in [
            studio.call("change_preview", preview).await,
            studio.propose(0, edits).await,
        ] {
            let err = result.expect_err("wrong number of edits");
            assert_eq!(err.code(), "INVALID_PARAMS");
            assert_eq!(err.to_string(), "Send 1 to 100 edits at a time");
        }
    }
}

#[tokio::test]
async fn works_for_a_game_that_is_not_pokemon() {
    let studio = Studio::dungeon("preview-dungeon", DungeonAdapter::default()).await;
    let preview = studio
        .preview(json!([u8_edit("rooms", "1", "monster", 2)]))
        .await;
    let room = &preview["records"][0];
    assert_eq!(room["before"]["names"]["monster"], "Bat");
    assert_eq!(room["after"]["names"]["monster"], "Dragon");
    assert_eq!(
        room["after"]["outcome"]["main"]["title"]["text"],
        "Room of the Dragon"
    );
    assert_eq!(
        room["notes"],
        json!([{"field": "monster", "text": "1 door leads here.", "offer": null}])
    );
}

#[tokio::test]
async fn edits_that_overlap_are_refused_by_name_and_the_rest_still_work() {
    let studio = Studio::dungeon("preview-overlap", DungeonAdapter::default()).await;
    // A flood writes this room and the next, so rooms 1 and 2 clash. Room 4 has a Bat too.
    let edits = json!([
        u8_edit("rooms", "1", "flood", 7),
        u8_edit("rooms", "2", "monster", 1),
        u8_edit("rooms", "4", "monster", 2)
    ]);
    let preview = studio.preview(edits.clone()).await;
    let shown = |index: usize, key: &str| preview["records"][index][key].clone();
    assert_eq!(
        shown(0, "error"),
        "This changes the same part of the game as Room of the Slime. Keep only one of them."
    );
    assert_eq!(
        shown(1, "error"),
        "This changes the same part of the game as Room of the Bat (record 1 in Rooms). Keep only one of them."
    );
    assert_eq!(
        (shown(0, "after"), shown(1, "after")),
        (Value::Null, Value::Null)
    );
    assert_eq!(shown(2, "error"), Value::Null);
    assert_eq!(shown(2, "after")["names"]["monster"], "Dragon");
    let err = studio.propose(0, edits).await.expect_err("overlap");
    assert_eq!(
        err.to_string(),
        "Room of the Bat (record 1 in Rooms) and Room of the Slime change the same part of the game. Keep only one of them."
    );

    // With no name for its monster, room 2 has no name of its own.
    studio
        .save(0, json!([u8_edit("rooms", "2", "monster", 9)]))
        .await;
    let edits = json!([
        u8_edit("rooms", "1", "flood", 7),
        u8_edit("rooms", "2", "monster", 0)
    ]);
    assert_eq!(
        studio.preview(edits).await["records"][0]["error"],
        "This changes the same part of the game as record 2 in Rooms. Keep only one of them."
    );
}

#[tokio::test]
async fn what_saving_refuses_is_never_shown_as_working() {
    let studio = Studio::dungeon("preview-refusals", DungeonAdapter::default()).await;
    for (field, reason) in [
        ("nothing", "This changes nothing"),
        ("past_the_end", "This change doesn't fit in the game file"),
        (
            "twice",
            "Two of these changes write to the same part of the game. Keep only one of them.",
        ),
    ] {
        let edits = json!([u8_edit("rooms", "1", field, 2)]);
        let shown = &studio.preview(edits.clone()).await["records"][0];
        assert_eq!(shown["error"], reason);
        assert_eq!(shown["after"], Value::Null, "{field}");
        let err = studio.propose(0, edits).await.expect_err(field);
        assert_eq!(err.to_string(), format!("Room of the Bat: {reason}"));
    }

    let locked = DungeonAdapter {
        locked: true,
        ..DungeonAdapter::default()
    };
    let studio = Studio::dungeon("preview-locked", locked).await;
    let edits = json!([
        u8_edit("rooms", "1", "monster", 2),
        {"schema_id": "rooms", "entity_id": "2", "fields": {}}
    ]);
    let preview = studio.preview(edits.clone()).await;
    let records = &preview["records"];
    assert_eq!(
        records[0]["error"],
        "These records can't be changed: sealed by magic"
    );
    assert_eq!(records[0]["after"], Value::Null);
    assert_eq!(records[1]["after"], records[1]["before"]);
    assert!(studio.propose(0, edits).await.is_err());
}

#[tokio::test]
async fn a_record_that_cannot_be_read_afterwards_says_why() {
    let studio = Studio::dungeon("preview-unreadable", DungeonAdapter::default()).await;
    let edits = json!([
        u8_edit("rooms", "1", "monster", UNREADABLE),
        u8_edit("rooms", "4", "monster", 2)
    ]);
    let preview = studio.preview(edits).await;
    let records = &preview["records"];
    assert_eq!(records[0]["after"], Value::Null);
    assert_eq!(
        records[0]["error"],
        "Can't read this record after the change: Monster: is a blur"
    );
    assert_eq!(records[1]["after"]["names"]["monster"], "Dragon");
}

const UNREADABLE: u8 = 200;
const ROOMS_AT: usize = 0x200;
const ROOM_COUNT: usize = 6;
const MONSTERS: [&str; 3] = ["Slime", "Bat", "Dragon"];

/// Six rooms of two bytes: the monster in it, and the room its door leads to.
fn dungeon_rom() -> Vec<u8> {
    let mut rom = vec![0u8; 0x1000];
    rom[0xBD] = 0xE7; // Checksum of an empty header.
    for (room, bytes) in [[0, 5], [1, 0], [0, 1], [2, 4], [1, 3], [0, 0]]
        .iter()
        .enumerate()
    {
        rom[ROOMS_AT + room * 2..][..2].copy_from_slice(bytes);
    }
    rom
}

/// A made-up game whose rooms show what is behind their door.
#[derive(Default)]
pub(crate) struct DungeonAdapter {
    /// Pads each monster's name to this length.
    pub(crate) name_len: usize,
    pub(crate) reads: AtomicUsize,
    pub(crate) locked: bool,
    /// How many views too many (or too few) each read of several records gives.
    pub(crate) miscount: isize,
    pub(crate) knows_only_the_original: bool,
}

impl DungeonAdapter {
    pub(crate) fn rom() -> Vec<u8> {
        dungeon_rom()
    }

    fn monster(&self, value: u8) -> Option<String> {
        let name = MONSTERS.get(usize::from(value))?;
        Some(format!(
            "{name}{}",
            " ".repeat(self.name_len.saturating_sub(name.len()))
        ))
    }

    fn room_of(value: Option<&FieldValue>) -> u8 {
        match value {
            Some(FieldValue::U8(v)) => *v,
            other => panic!("expected a byte, got {other:?}"),
        }
    }
}

impl GameAdapter for DungeonAdapter {
    fn match_rom(&self, _: &RomHeader, rom: &[u8]) -> ProfileMatch {
        if self.knows_only_the_original && rom != dungeon_rom() {
            return ProfileMatch::DowngradedToLayer1 {
                reason: "another dungeon".into(),
            };
        }
        let cap = |kind, available| CapabilityDescriptor {
            kind,
            available,
            reason: (!available).then(|| "sealed by magic".into()),
        };
        ProfileMatch::Matched {
            profile_id: "dungeon".into(),
            title: "Dungeon".into(),
            capabilities: vec![
                cap(CapabilityKind::EntityRead, true),
                cap(CapabilityKind::EntityEdit, !self.locked),
            ],
        }
    }

    fn schemas(&self) -> &[EntitySchema] {
        static SCHEMAS: std::sync::OnceLock<Vec<EntitySchema>> = std::sync::OnceLock::new();
        SCHEMAS.get_or_init(|| {
            let field = |name: &str, label: &str, field_type| FieldDescriptor {
                name: name.into(),
                label: label.into(),
                field_type,
                constraints: FieldConstraints {
                    // `stage_edit` would write a door all the same.
                    readonly: name == "door",
                    ..FieldConstraints::default()
                },
                display: FieldDisplay::default(),
            };
            vec![EntitySchema {
                id: "rooms".into(),
                label: "Rooms".into(),
                fields: vec![
                    field("monster", "Monster", FieldType::U8),
                    field("door", "Door", FieldType::U8),
                    field("lit", "Lit", FieldType::Bool),
                    field("sign", "Sign", FieldType::Text { max_len: 8 }),
                    field("map", "Map", FieldType::Pointer),
                    field(
                        "light",
                        "Light",
                        FieldType::Enum {
                            variants: vec!["torch".into(), "sun".into()],
                        },
                    ),
                    field("mark", "Mark", FieldType::Bytes { len: 2 }),
                    field(
                        "owner",
                        "Owner",
                        FieldType::EntityRef {
                            target_schema: "rooms".into(),
                        },
                    ),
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
        self.reads.fetch_add(1, Ordering::SeqCst);
        let room = id
            .as_str()
            .parse::<usize>()
            .ok()
            .filter(|r| *r < ROOM_COUNT);
        let at = ROOMS_AT
            + 2 * room.ok_or_else(|| AdapterError::UnknownEntity {
                schema_id: schema_id.into(),
                id: id.clone(),
            })?;
        if rom[at] == UNREADABLE {
            return Err(AdapterError::ConstraintViolation {
                field: "monster".into(),
                message: "is a blur".into(),
            });
        }
        Ok(EntityRecord {
            schema_id: schema_id.into(),
            id: id.clone(),
            fields: BTreeMap::from([
                ("monster".into(), FieldValue::U8(rom[at])),
                ("door".into(), FieldValue::U8(rom[at + 1])),
            ]),
        })
    }

    fn view_entity(
        &self,
        rom: &[u8],
        schema_id: &str,
        id: &EntityId,
    ) -> Result<RecordView, AdapterError> {
        let record = self.read_entity(rom, schema_id, id)?;
        let monster = self.monster(Self::room_of(record.fields.get("monster")));
        let behind = usize::from(Self::room_of(record.fields.get("door")));
        let piece = |text: String| OutcomePiece {
            picture: None,
            title: OutcomePart {
                text,
                field: None,
                label: None,
            },
            details: Vec::new(),
            summary: None,
        };
        let seen = self.monster(rom[ROOMS_AT + behind * 2]);
        Ok(RecordView {
            outcome: monster.as_ref().map(|name| Outcome {
                main: piece(format!("Room of the {}", name.trim())),
                members: seen.iter().map(|name| piece(name.trim().into())).collect(),
                place: None,
                linked: None,
                link_problem: None,
            }),
            names: monster.map(|m| ("monster".into(), m)).into_iter().collect(),
            limits: BTreeMap::new(),
            record,
            shared: None,
            availability: BTreeMap::new(),
            derived: Vec::new(),
            member_capabilities: None,
        })
    }

    fn view_entities<'a>(
        &'a self,
        rom: &'a [u8],
        schema_id: &'a str,
        ids: &'a [EntityId],
    ) -> Box<dyn Iterator<Item = Result<RecordView, AdapterError>> + 'a> {
        let given = ids.len().saturating_add_signed(self.miscount);
        let ids = ids.iter().cycle().take(given);
        Box::new(ids.map(move |id| self.view_entity(rom, schema_id, id)))
    }

    fn notes(&self, rom: &[u8], before: &EntityRecord, after: &EntityRecord) -> Vec<OutcomeNote> {
        if before.fields.get("monster") == after.fields.get("monster") {
            return Vec::new();
        }
        let leads_here =
            |room: &usize| rom[ROOMS_AT + room * 2 + 1].to_string() == after.id.as_str();
        let doors = (0..ROOM_COUNT).filter(leads_here).count();
        vec![OutcomeNote {
            field: "monster".into(),
            text: format!("{doors} door leads here."),
            offer: None,
        }]
    }

    /// Two dots each: one of the monster's own colour, one clear. The dragon's is cut short.
    fn picture(&self, _: &[u8], set: &str, id: u32) -> Result<Picture, AdapterError> {
        let red = u8::try_from(id).ok().filter(|_| set == "monsters");
        let red = red.filter(|&red| usize::from(red) < MONSTERS.len());
        let red = red.ok_or_else(|| AdapterError::UnknownPicture {
            set: set.into(),
            id,
        })?;
        let dots = [red, 0, 0, 255, 0, 0, 0, 0];
        Ok(Picture {
            width: 2,
            height: 1,
            rgba: dots[..if red == 2 { 4 } else { 8 }].to_vec(),
        })
    }

    fn stage_edit(&self, _: &[u8], edit: &StagedEdit) -> Result<Vec<BytePatch>, AdapterError> {
        let at = ROOMS_AT + 2 * edit.id.as_str().parse::<usize>().expect("room");
        let mut patches = Vec::new();
        for (field, value) in &edit.changes {
            let value = Self::room_of(Some(value));
            let mut write =
                |offset: usize, bytes: Vec<u8>| patches.push(BytePatch { offset, bytes });
            match field.as_str() {
                "monster" => write(at, vec![value]),
                "door" => write(at + 1, vec![value]),
                "flood" => write(at, vec![value; 4]),
                "twice" => {
                    write(at, vec![value]);
                    write(at, vec![value]);
                }
                "past_the_end" => write(0x1000, vec![value]),
                "nothing" => {}
                other => {
                    return Err(AdapterError::TypeMismatch {
                        field: other.into(),
                        expected: "something else",
                    })
                }
            }
        }
        Ok(patches)
    }
}

#[tokio::test]
async fn preview_reverse_usage_stays_within_budget_and_degrades_on_broken_table() {
    use std::time::Instant;

    use crate::adapters::gba_platform::GbaPlatformAdapter;
    use crate::adapters::gen3::reverse_usage::tests::build_large_usage_fixture;
    use crate::adapters::gen3_engine::Gen3Adapter;
    use crate::sdk::PlatformAdapter;

    let (rom, adapter, facility_at) = build_large_usage_fixture();
    let studio = Studio::open("preview-reverse-usage", &rom, Arc::new(adapter)).await;

    let start = Instant::now();
    let res = studio
        .preview(json!([u8_edit("species", "1", "base_hp", 99)]))
        .await;
    let elapsed = start.elapsed();

    let rec = &res["records"][0];
    assert_eq!(
        rec["before"]["shared"]["text"],
        "Used by 214 trainers, 177 facility sets"
    );
    assert_eq!(
        rec["after"]["shared"]["text"],
        "Used by 214 trainers, 177 facility sets"
    );
    assert_eq!(
        rec["before"]["shared"]["records"]
            .as_array()
            .expect("records")
            .len(),
        391
    );
    assert!(
        elapsed.as_millis() < 150,
        "change_preview with reverse usage took {} ms (budget 150 ms)",
        elapsed.as_millis()
    );

    // Corrupt facility_sets on a fresh ROM so its shape_check fails; preview still works and omits it.
    let (mut broken_rom, base_adapter, _) = build_large_usage_fixture();
    broken_rom[facility_at..facility_at + 2].copy_from_slice(&999u16.to_le_bytes());
    let mut profile = base_adapter.profile().clone();
    profile.base_sha256 = GbaPlatformAdapter
        .probe_header(&broken_rom)
        .expect("header")
        .sha256;
    let broken_adapter = Gen3Adapter::from_profile(profile).expect("adapter");
    let broken_studio = Studio::open(
        "preview-reverse-usage-degraded",
        &broken_rom,
        Arc::new(broken_adapter),
    )
    .await;

    let degraded = broken_studio
        .preview(json!([u8_edit("species", "1", "base_hp", 99)]))
        .await;
    assert_eq!(
        degraded["records"][0]["before"]["shared"]["text"],
        "Used by 214 trainers"
    );
    assert_eq!(
        degraded["records"][0]["after"]["shared"]["text"],
        "Used by 214 trainers"
    );
}
