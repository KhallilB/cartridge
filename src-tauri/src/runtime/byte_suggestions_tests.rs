use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{json, Value};

use super::{can_be_seen, why_use_records};
use crate::adapters::gba_platform::GbaPlatformAdapter;
use crate::adapters::gen3_engine::tests::{
    is_protected, retail_emerald, synthetic_emerald_fixture,
};
use crate::adapters::gen3_engine::{Gen3Adapter, GBA_ROM_BASE_ADDR};
use crate::persistence::bps::create_bps;
use crate::practice_fixture::build_practice_game_for_authoring;
use crate::runtime::edit_reasons::{listed_names, record_names};
use crate::runtime::entities::tests::{build_runtime, TempDir};
use crate::runtime::entities::AdapterCatalog;
use crate::runtime::registry::{CommandContext, CommandRegistry, RuntimeError};
use crate::runtime::writer::{apply_patches, PatchDraft};
use crate::sdk::{
    BaseProvenance, BytePatch, EntityId, FieldValue, GameAdapter, PlatformAdapter, RecordView,
    StagedEdit,
};

/// In no record.
const LOOSE_AT: usize = 0x0F00;
const MAY_AT: usize = 0x0428;
const MAY_PARTY_AT: usize = 0x0800;
const STEVEN_PARTY_AT: usize = 0x0900;

struct Studio {
    _dir: TempDir,
    reg: Arc<CommandRegistry>,
    ctx: CommandContext,
}

impl Studio {
    async fn open(label: &str) -> Self {
        let (rom, adapter) = synthetic_emerald_fixture();
        Self::with_game(label, &rom, adapter).await
    }

    async fn with_game(label: &str, rom: &[u8], adapter: Gen3Adapter) -> Self {
        let dir = TempDir::new(label);
        let (reg, ctx) = build_runtime(&dir.0, Arc::new(adapter));
        let created = ctx.writer.create_project("p1", "Test game", rom).await;
        created.expect("create project");
        Self {
            _dir: dir,
            reg,
            ctx,
        }
    }

    async fn call(&self, command: &str, mut params: Value) -> Result<Value, RuntimeError> {
        params["project_id"] = json!("p1");
        self.reg.dispatch(command, params, &self.ctx).await
    }

    /// A suggestion for version 0, with `changed` laid over one that works.
    async fn suggest(&self, id: &str, changed: Value) -> Result<Value, RuntimeError> {
        let mut params = json!({
            "id": id, "request_id": id, "expected_revision": 0,
            "what_changes": "The door opens sooner", "patches": [part("Door timer", LOOSE_AT, &[7])]
        });
        for (key, value) in changed.as_object().expect("object") {
            params[key] = value.clone();
        }
        self.call("changes_propose", params).await
    }

    async fn refusal(&self, changed: Value) -> String {
        let error = self.suggest("refused", changed.clone()).await;
        let error = error.expect_err(&changed.to_string());
        assert_eq!(error.code(), "INVALID_PARAMS");
        error.to_string()
    }
}

fn part(name: &str, offset: usize, bytes: &[u8]) -> Value {
    json!({"name": name, "offset": offset, "bytes": bytes})
}

#[tokio::test]
async fn a_byte_suggestion_has_to_say_what_it_changes() {
    let studio = Studio::open("bytes-words").await;
    let named = |name: Value| json!({"patches": [part("Door timer", LOOSE_AT, &[7]), {"name": name, "offset": LOOSE_AT + 8, "bytes": [1]}]});
    let numbered = |more: Value| {
        let mut patch = part("Door timer", LOOSE_AT, &[1, 2, 3]);
        for (key, value) in more.as_object().expect("object") {
            patch[key] = value.clone();
        }
        json!({"patches": [patch]})
    };
    let no_words =
        "what_changes can't be empty. Say in one plain sentence what the person will notice in the game.";
    let long_words = "what_changes must be one line of at most 200 characters";
    let no_name = "Patch 2 needs a name for what it is in the game, such as 'Lives at the start'";
    let long_name = "Patch 2: name must be one line of at most 60 characters";
    for (changed, reason) in [
        (json!({"what_changes": null}), no_words),
        (json!({"what_changes": " \n "}), no_words),
        (json!({"what_changes": "é".repeat(201)}), long_words),
        (json!({"what_changes": "One\nTwo"}), long_words),
        (json!({"what_changes": "One\u{2028}Two"}), long_words),
        (named(json!(null)), no_name),
        (named(json!("  ")), no_name),
        (named(json!("é".repeat(61))), long_name),
        (named(json!("One\rTwo")), long_name),
        (
            numbered(json!({"number": true})),
            "Patch 1: a number has 1, 2 or 4 bytes, and this has 3. Send the whole number, or leave number out.",
        ),
        (
            numbered(json!({"can_be_negative": true})),
            "Patch 1: can_be_negative is only for a number. Set number to true as well, or leave it out.",
        ),
    ] {
        assert_eq!(studio.refusal(changed.clone()).await, reason, "{changed}");
    }
    let stored = studio.ctx.writer.list_proposals("p1").await.expect("list");
    assert!(stored.is_empty());
}

#[tokio::test]
async fn the_words_are_kept_beside_the_patches_that_get_saved() {
    let studio = Studio::open("bytes-kept").await;
    let mut timer = part(" Door timer ", LOOSE_AT, &[0xFE, 0xFF]);
    timer["number"] = json!(true);
    timer["can_be_negative"] = json!(true);
    let patches = json!([timer, part(&"é".repeat(60), LOOSE_AT + 8, &[1, 2, 3])]);
    let words = "é".repeat(200);
    let changed = json!({"what_changes": format!(" {words} "), "patches": patches});
    let suggestion = studio.suggest("kept", changed).await.expect("suggest");
    let stored: Value =
        serde_json::from_str(suggestion["patch_json"].as_str().expect("text")).expect("json");
    assert_eq!(
        stored,
        json!({
            "kind": "byte_patches",
            "patches": [
                {"offset": LOOSE_AT, "bytes": [0xFE, 0xFF]},
                {"offset": LOOSE_AT + 8, "bytes": [1, 2, 3]}
            ],
            "what_changes": words,
            "parts": [
                {"name": "Door timer", "number": true, "can_be_negative": true},
                {"name": "é".repeat(60), "number": false, "can_be_negative": false}
            ]
        })
    );
    let one = json!({"proposal_id": "kept"});
    let detail = studio.call("proposal_get", one.clone()).await.expect("get");
    assert_eq!(detail["patch_summary"]["what_changes"], words);
    assert_eq!(detail["patch_summary"]["parts"], stored["parts"]);

    studio.call("changes_commit", one).await.expect("commit");
    let read = json!({"offset": LOOSE_AT, "len": 12});
    let saved = studio.call("rom_read_region", read).await.expect("read");
    assert_eq!(
        saved["bytes"],
        json!([0xFE, 0xFF, 0, 0, 0, 0, 0, 0, 1, 2, 3, 0])
    );
}

#[tokio::test]
async fn a_byte_suggestion_for_a_records_value_is_refused_by_name() {
    let studio = Studio::open("bytes-records").await;
    let level = part("Level", MAY_PARTY_AT + 2, &[40]);
    let member = part("First member", MAY_PARTY_AT + 2, &[40, 0, 1, 0]);
    let other = part("Level", STEVEN_PARTY_AT + 2, &[50]);
    let loose = part("Door timer", LOOSE_AT, &[7]);
    let one = "This changes Party 1 level on MAY. Suggest it with entity_propose, so the person sees it before and after.";
    for (patches, reason) in [
        (json!([level]), one),
        (json!([loose, level]), one),
        (
            json!([member]),
            "This changes Party 1 species on MAY and 1 more value. Suggest them with entity_propose, so the person sees them before and after.",
        ),
        (
            json!([other, member]),
            "This changes Party 1 species on MAY and 2 more values. Suggest them with entity_batch_propose, so the person sees them before and after.",
        ),
        (
            json!([part("Name", MAY_AT + 4, &[0xBC])]),
            "This changes Name on MAY. Suggest it with entity_propose, so the person sees it before and after.",
        ),
        (
            json!([part("Party size", MAY_AT + 32, &[7])]),
            "After this, Cartridge couldn't read MAY. Suggest changes to it with entity_propose, so the person sees them before and after.",
        ),
    ] {
        let changed = json!({"patches": patches});
        assert_eq!(studio.refusal(changed).await, reason, "{patches}");
    }
    let stored = studio.ctx.writer.list_proposals("p1").await.expect("list");
    assert!(stored.is_empty());
}

#[tokio::test]
async fn bytes_that_change_no_editable_value_can_be_suggested() {
    let studio = Studio::open("bytes-allowed").await;
    for (id, patch) in [
        ("loose", part("Door timer", LOOSE_AT, &[7])),
        ("same-value", part("Level", MAY_PARTY_AT + 2, &[15, 9])),
    ] {
        let suggested = studio.suggest(id, json!({"patches": [patch]})).await;
        assert_eq!(suggested.expect(id)["status"], "pending");
    }
}

#[tokio::test]
async fn a_name_two_records_share_comes_with_its_number() {
    let studio = Studio::open("bytes-same-name").await;
    let renamed = json!({
        "request_id": "rename", "expected_revision": 0, "schema_id": "trainers", "entity_id": "2",
        "fields": {"trainer_name": FieldValue::Text("MAY".into())}
    });
    let renamed = studio
        .call("entity_propose", renamed)
        .await
        .expect("rename");
    let approve = json!({"proposal_id": renamed["id"]});
    studio
        .call("changes_commit", approve)
        .await
        .expect("commit");
    let level = part("Level", MAY_PARTY_AT + 2, &[40]);
    let reason = studio.refusal(json!({"expected_revision": 1, "patches": [level]}));
    assert_eq!(
        reason.await,
        "This changes Party 1 level on MAY (record 1 in Trainers). Suggest it with entity_propose, so the person sees it before and after."
    );
}

#[tokio::test]
async fn a_version_that_does_not_exist_cannot_skip_the_record_check() {
    let studio = Studio::open("bytes-future").await;
    let level = part("Level", MAY_PARTY_AT + 2, &[40]);
    let refused = studio.refusal(json!({"patches": [level]})).await;
    assert!(refused.starts_with("This changes Party 1 level on MAY."));

    let conflict = |answer: Result<Value, RuntimeError>| {
        let error = answer.expect_err("no such version");
        assert_eq!(error.code(), "REVISION_CONFLICT");
        assert_eq!(
            error.to_string(),
            "Expected version 1, but the current version is 0. Read the project again, then retry."
        );
    };
    let early = json!({"expected_revision": 1, "patches": [level]});
    conflict(studio.suggest("early", early).await);
    let fields = json!({"party_0_lvl": {"kind": "u8", "value": 40}});
    let record = json!({"schema_id": "trainers", "entity_id": "1", "fields": fields});
    for (command, mut params) in [
        ("entity_propose", record.clone()),
        ("entity_batch_propose", json!({"edits": [record]})),
        (
            "checkpoint_pin_propose",
            json!({"rev": 0, "label": "Start"}),
        ),
        (
            "changes_revert_propose",
            json!({"id": "revert", "target_revision": 0}),
        ),
    ] {
        params["request_id"] = json!(command);
        params["expected_revision"] = json!(1);
        conflict(studio.call(command, params).await);
    }

    // Once the version exists, nothing from before it did is waiting to be approved.
    let loose = studio.suggest("loose", json!({})).await.expect("loose");
    let approve = json!({"proposal_id": loose["id"]});
    studio
        .call("changes_commit", approve)
        .await
        .expect("commit");
    let stored = studio.ctx.writer.list_proposals("p1").await.expect("list");
    assert_eq!(stored.len(), 1);
    let early = json!({"expected_revision": 1, "patches": [level]});
    let refused = studio.refusal(early).await;
    assert!(refused.starts_with("This changes Party 1 level on MAY."));
}

#[tokio::test]
async fn a_name_cannot_look_like_a_reading() {
    let studio = Studio::open("bytes-arrows").await;
    for name in [
        "Coins at the start 10 \u{2192} 99",
        "Coins 10 -> 99",
        "Coins 10 => 99",
        "Coins 10 \u{21D2} 99",
        "Coins 10 \u{27F6} 99",
        "Coins 10 \u{279C} 99",
        "Coins 10 \u{27A1}\u{FE0F} 99",
        "Coins 10 \u{2B95} 99",
        "Coins 10 \u{1F872} 99",
        "Coins 99 <- 10",
        "Coins 10 > 99",
        "Coins 10 \u{2013}\u{FF1E} 99",
        "Coins 10 \u{FFEB} 99",
        "Coins 10 \u{25B6} 99",
        // Nobody sees what is between the two halves.
        "Coins 10 -\u{200B}> 99, Lives",
        "Coins 10 -\u{200D}> 99, Lives",
        "Coins 99 <\u{2060}- 10",
    ] {
        let changed = json!({"patches": [part(name, LOOSE_AT, &[7])]});
        assert_eq!(
            studio.refusal(changed).await,
            "Patch 1: name can't have an arrow in it. Name only what the part is, and set number to true so Cartridge shows it before and after.",
            "{name}"
        );
    }
    let allowed = [
        "Level 5 boss",
        "Coins 10-99",
        "<b>Boss</b>",
        "Door (left)",
        "\u{1F468}\u{200D}\u{1F469} house",
    ];
    for (nth, name) in allowed.into_iter().enumerate() {
        let changed = json!({"patches": [part(name, LOOSE_AT, &[7])]});
        studio.suggest(&nth.to_string(), changed).await.expect(name);
    }
}

#[tokio::test]
async fn words_have_to_be_seen_and_read_the_right_way_round() {
    let studio = Studio::open("bytes-unseen").await;
    let named = |name: &str| json!({"patches": [part(name, LOOSE_AT, &[7])]});
    for unseen in [
        "\u{200B}",
        "\u{3164}",
        "\u{FEFF}",
        "\u{2800}",
        " \u{200D}\u{FE0F} \u{E0041}",
    ] {
        assert_eq!(
            studio.refusal(json!({"what_changes": unseen})).await,
            "what_changes can't be empty. Say in one plain sentence what the person will notice in the game."
        );
        assert_eq!(
            studio.refusal(named(unseen)).await,
            "Patch 1 needs a name for what it is in the game, such as 'Lives at the start'"
        );
    }
    for turned in [
        "\u{202E}Lives",
        "Lives \u{2066}x",
        "Lives\u{200F}",
        "Li\u{061C}ves",
    ] {
        assert_eq!(
            studio.refusal(json!({"what_changes": turned})).await,
            "what_changes has a hidden character that changes the direction of text. Leave it out."
        );
        assert_eq!(
            studio.refusal(named(turned)).await,
            "Patch 1: name has a hidden character that changes the direction of text. Leave it out."
        );
    }
    // A family emoji, a red heart, and a Persian word that needs its joiner.
    for (nth, words) in [
        "The \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} house opens",
        "More \u{2764}\u{FE0F}",
        "\u{0645}\u{06CC}\u{200C}\u{062E}\u{0648}\u{0627}\u{0647}\u{0645}",
    ]
    .into_iter()
    .enumerate()
    {
        let changed = json!({"what_changes": words, "patches": [part(words, LOOSE_AT, &[7])]});
        let kept = studio
            .suggest(&nth.to_string(), changed)
            .await
            .expect(words);
        let stored: Value =
            serde_json::from_str(kept["patch_json"].as_str().expect("text")).expect("json");
        assert_eq!(stored["what_changes"], words);
    }
}

/// The card counts the same characters in `words.test.ts`.
#[test]
fn unseen_characters_are_the_ones_the_card_leaves_out() {
    let unseen = ('\0'..=char::MAX).filter(|c| !can_be_seen(*c));
    let sum = unseen.fold((0u32, 0u64), |(n, sum), c| {
        (n + 1, sum + u64::from(u32::from(c)))
    });
    assert_eq!(sum, (4262, 3_770_287_874));
}

#[tokio::test]
async fn a_value_two_records_share_is_suggested_on_one_of_them() {
    let (mut rom, adapter) = synthetic_emerald_fixture();
    // In this game, Steven has May's party from the start.
    let pointer_to = |at: usize| (0x0800_0000 + at as u32).to_le_bytes();
    let steven = pointer_to(STEVEN_PARTY_AT);
    let at = rom.windows(4).position(|four| four == steven);
    let at = at.expect("Steven's party pointer");
    rom.splice(at..at + 4, pointer_to(MAY_PARTY_AT));
    let header = GbaPlatformAdapter::new().probe_header(&rom).expect("probe");
    let mut profile = adapter.profile().clone();
    profile.base_sha256 = header.sha256;
    let adapter = Gen3Adapter::from_profile(profile).expect("adapter");
    let studio = Studio::with_game("bytes-shared", &rom, adapter).await;

    let level = part("Level", MAY_PARTY_AT + 2, &[40]);
    assert_eq!(
        studio.refusal(json!({"patches": [level]})).await,
        "This changes Party 1 level on MAY, which 1 more record shares. Suggest it with entity_propose on MAY alone, so the person sees it before and after."
    );
    // The advice works.
    let fields = json!({"party_0_lvl": {"kind": "u8", "value": 40}});
    let one = json!({"request_id": "one", "expected_revision": 0, "schema_id": "trainers", "entity_id": "1", "fields": fields});
    let one = studio.call("entity_propose", one).await.expect("propose");
    assert_eq!(one["status"], "pending");
}

#[tokio::test]
async fn bytes_that_make_the_game_unrecognised_are_refused() {
    let studio = Studio::open("bytes-game-code").await;
    // The game code and a diverted party pointer make the game unrecognised; valid upgrade flags redirect to entity_propose.
    for patch in [
        part("Title", 0xAC, &[0x58]),
        part(
            "Party pointer",
            0x0400 + 36,
            &(0x0800_0000u32 + MAY_PARTY_AT as u32).to_le_bytes(),
        ),
    ] {
        assert_eq!(
            studio.refusal(json!({"patches": [patch]})).await,
            "After this, Cartridge couldn't read or change any of this game's records. Leave out the part that does it."
        );
    }
    assert_eq!(
        studio
            .refusal(json!({"patches": [part("Held items", MAY_AT, &[2])]}))
            .await,
        "This changes Held items on MAY. Suggest it with entity_propose, so the person sees it before and after."
    );
}

/// What a list on a map holds once `more` is behind what it had, moved to empty space.
fn longer_list(rom: &[u8], events: usize, (count, pointer): (usize, usize), more: &[u8]) -> Value {
    let (count, pointer) = (events + count, events + pointer);
    let held = usize::from(rom[count]) * more.len();
    let at = u32::from_le_bytes(rom[pointer..pointer + 4].try_into().expect("four bytes"));
    let at = at.saturating_sub(GBA_ROM_BASE_ADDR) as usize;
    let list = [&rom[at..at + held], more].concat();
    let free = GBA_ROM_BASE_ADDR + 0x5020;
    json!({"patches": [
        part("How many", count, &[rom[count] + 1]),
        part("Where", pointer, &free.to_le_bytes()),
        part("The list", 0x5020, &list),
    ]})
}

#[tokio::test]
async fn bytes_cant_add_anything_to_a_map() {
    let (rom, adapter) = build_practice_game_for_authoring();
    let studio = Studio::with_game("bytes-add-to-map", &rom, adapter).await;
    // Across at 999, and a number someone there already has.
    let mut person = rom[0x1218..0x1230].to_vec();
    person[4..6].copy_from_slice(&999u16.to_le_bytes());
    let to_nowhere = [1, 0, 1, 0, 0, 77, 1, 0];
    let trigger = rom[0x2068..0x2078].to_vec();
    let sign = [1, 0, 1, 0, 0, 0, 0, 0, 0x78, 0x20, 0, 8];
    for (what, events, list, more) in [
        ("person", 0x1060, (0, 4), &person[..]),
        ("door", 0x1060, (1, 8), &to_nowhere),
        ("trigger", 0x2020, (2, 12), &trigger),
        ("sign", 0x2020, (3, 16), &sign),
    ] {
        let why = studio.refusal(longer_list(&rom, events, list, more)).await;
        assert!(why.starts_with("This adds "), "{what}: {why}");
        let can_be_added = what != "sign";
        assert_eq!(
            why.contains("authoring_reconcile"),
            can_be_added,
            "{what}: {why}"
        );
    }
    let stored = studio.ctx.writer.list_proposals("p1").await.expect("list");
    assert!(stored.is_empty());
}

/// A door list laid on the start of a script that someone runs and that can't be read.
#[tokio::test]
async fn a_version_with_a_list_on_a_script_can_be_left_and_come_back() {
    let (rom, adapter) = build_practice_game_for_authoring();
    let catalog = AdapterCatalog::new(vec![Arc::new(adapter)]);
    let (_, adapter) = build_practice_game_for_authoring();
    let studio = Studio::with_game("list-on-script", &rom, adapter).await;
    let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
    let at = (GBA_ROM_BASE_ADDR + 0x5020).to_le_bytes();
    let patches = json!([
        part("Script", 0x1210, &at),
        part("Doors", 0x2028, &at),
        part("The list", 0x5020, &[0xE0, 0, 3, 0, 0, 0, 0, 0]),
    ]);
    // The words depend on which of these values a record covers.
    studio.refusal(json!({"patches": patches})).await;
    let stored = studio.ctx.writer.list_proposals("p1").await.expect("list");
    assert!(stored.is_empty());

    let mut broken = rom.clone();
    for patch in patches.as_array().expect("patches") {
        let patch: BytePatch =
            serde_json::from_value(json!({"offset": patch["offset"], "bytes": patch["bytes"]}))
                .expect("bytes");
        apply_patches(&mut broken, &[patch]).expect("fits");
    }
    let writer = &studio.ctx.writer;
    let draft = PatchDraft {
        id: "file".into(),
        project_id: "p1".into(),
        request_id: "file".into(),
        source_rev: 0,
        expected_revision: 0,
        patch: create_bps(&rom, &broken),
    };
    let staged = writer.propose_patch(draft, platform, catalog).await;
    staged.expect("a patch file isn't held to it");
    writer.commit_proposal("p1", "file").await.expect("saved");
    let point = writer.pin_checkpoint("p1", 1, "Broken").await.expect("pin");

    let is_known = || async {
        let listed = json!({"schema_id": "trainers"});
        studio.call("entity_search", listed).await.is_ok()
    };
    assert!(!is_known().await, "its records can't be trusted");
    writer.undo_to_revision("p1", 0, 1).await.expect("undo");
    assert!(is_known().await);
    let back = writer.rewind_to_checkpoint("p1", &point.id).await;
    let rev = back.expect("the version comes back").rev;
    assert!(!is_known().await);
    writer.undo_to_revision("p1", 0, rev).await.expect("undo");
    assert!(is_known().await);
}

/// Another value this field can hold, or `None` when it has none here.
fn another(view: &RecordView, field: &str) -> Option<FieldValue> {
    if is_protected(&view.record, field) {
        return None;
    }
    let limit = view.limits.get(field);
    let fixed = limit.is_some_and(|l| l.min == l.max);
    match view.record.fields.get(field)? {
        FieldValue::U8(v) if field == "gender" => Some(FieldValue::U8(1 - v)),
        FieldValue::U8(v) if !fixed => Some(FieldValue::U8(if *v == 1 { 2 } else { 1 })),
        FieldValue::U16(v) => Some(FieldValue::U16(if *v == 1 { 2 } else { 1 })),
        FieldValue::Text(_) => Some(FieldValue::Text("Zed".into())),
        _ => None,
    }
}

#[test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
fn bytes_that_change_any_retail_trainer_are_refused_by_name() {
    let (original, adapter) = retail_emerald();
    let mut patched = original.clone();
    let base = BaseProvenance {
        sha256: &adapter.profile().base_sha256,
        rom: &original,
    };
    let count = adapter.profile().tables.records["trainers"].count;
    let ids: Vec<EntityId> = (0..count).map(|id| id.to_string().into()).collect();
    let views: Result<Vec<_>, _> = adapter.view_entities(&original, "trainers", &ids).collect();
    let views = views.expect("every trainer reads");
    let schema = adapter.schemas().iter().find(|s| s.id == "trainers");
    let editable = schema.expect("trainers").fields.iter();
    let editable: Vec<_> = editable.filter(|f| !f.constraints.readonly).collect();
    let listed = listed_names(&adapter, &original, ["trainers"]);
    let all = views
        .iter()
        .map(|v| ("trainers", v.record.id.as_str(), None));
    let names = record_names(adapter.schemas(), &listed, all);

    // A different value of each trainer, so that together they cover every kind of value.
    let (mut alone, mut with_more, mut fields) = (0, 0, BTreeSet::new());
    for (nth, (view, name)) in views.iter().zip(&names).enumerate() {
        let from_here = editable.iter().cycle().skip(nth).take(editable.len());
        let mut choices = from_here.filter_map(|f| Some((*f, another(view, &f.name)?)));
        let Some((field, value)) = choices.next() else {
            println!("nothing to change on {name}");
            continue;
        };
        let edit = StagedEdit {
            schema_id: "trainers".into(),
            id: view.record.id.clone(),
            changes: [(field.name.clone(), value)].into(),
        };
        let patches = adapter.stage_edit_with_base(&original, &edit, Some(base));
        let patches = patches.unwrap_or_else(|e| panic!("{name}, {}: {e}", field.name));
        apply_patches(&mut patched, &patches).expect("fits");
        let why = why_use_records(&adapter, &original, &patched, base);
        let why = why.unwrap_or_else(|| panic!("{name}, {}: allowed", field.name));
        if why == format!("This changes {} on {name}. Suggest it with entity_propose, so the person sees it before and after.", field.label) {
            alone += 1;
        } else {
            // A smaller party loses its last members' values as well.
            assert!(why.contains(" more value"), "{name}, {}: {why}", field.name);
            with_more += 1;
        }
        fields.insert(&field.name);
        let back = |p: &BytePatch| BytePatch {
            offset: p.offset,
            bytes: original[p.offset..p.offset + p.bytes.len()].to_vec(),
        };
        let back: Vec<_> = patches.iter().map(back).collect();
        apply_patches(&mut patched, &back).expect("put back");
    }
    println!(
        "refused alone: {alone}, with more values: {with_more}, fields: {}",
        fields.len()
    );
    assert_eq!(fields.len(), editable.len());
}

/// The time matters in a `--release` build.
#[tokio::test]
#[ignore = "needs a local Emerald EN 1.0 ROM path in CARTRIDGE_EMERALD_ROM"]
async fn a_retail_byte_suggestion_is_checked_against_records_quickly() {
    let (rom, adapter) = retail_emerald();
    let trainers = adapter.list_entities(&rom, "trainers").expect("list");
    let sawyer = trainers.iter().find(|t| t.label == "SAWYER");
    let edit = StagedEdit {
        schema_id: "trainers".into(),
        id: sawyer.expect("SAWYER").id.clone(),
        changes: [("party_0_lvl".into(), FieldValue::U8(50))].into(),
    };
    let level = adapter.stage_edit(&rom, &edit).expect("stage").remove(0);
    // The last bytes of the file, which nothing uses.
    let loose = rom.len() - 4;
    let studio = Studio::with_game("bytes-retail", &rom, adapter).await;
    let (mut refused, mut staged) = (Vec::new(), Vec::new());
    for nth in 0..10 {
        let start = Instant::now();
        let level = part("Level", level.offset, &level.bytes);
        let reason = studio.refusal(json!({"patches": [level]})).await;
        refused.push(start.elapsed());
        assert_eq!(
            reason,
            "This changes Party 1 level on SAWYER (record 1 in Trainers). Suggest it with entity_propose, so the person sees it before and after."
        );
        let start = Instant::now();
        let changed = json!({"patches": [part("Door timer", loose, &[nth, 0, 0, 0])]});
        let suggestion = studio.suggest(&format!("loose-{nth}"), changed).await;
        staged.push(start.elapsed());
        assert_eq!(suggestion.expect("staged")["status"], "pending");
    }
    for (what, mut times) in [("refused", refused), ("staged", staged)] {
        times.sort_unstable();
        println!("{what}: median {:.1?}, slowest {:.1?}", times[5], times[9]);
    }
}
