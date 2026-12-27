//! Games that aren't Pokemon, from their names to an approved change, through the public trait.

#[path = "made_up/boats.rs"]
mod boats;
#[path = "made_up/crew.rs"]
mod crew;
#[path = "made_up/guild.rs"]
mod guild;
#[path = "made_up/market.rs"]
mod market;
#[path = "made_up/racing.rs"]
mod racing;

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use cartridge_lib::adapters::gba_platform::GbaPlatformAdapter;
use cartridge_lib::persistence::store::ProjectStore;
use cartridge_lib::runtime::entities::{register_entity_commands, AdapterCatalog};
use cartridge_lib::runtime::events::EventBus;
use cartridge_lib::runtime::pictures::{rom_pictures, PictureReader};
use cartridge_lib::runtime::project::register_project_commands_with_adapters;
use cartridge_lib::runtime::registry::{
    register_core_commands_with_adapters, CallerKind, CommandContext, CommandRegistry,
};
use cartridge_lib::runtime::writer::ProjectWriter;
use cartridge_lib::sdk::{GameAdapter, PlatformAdapter};
use serde_json::{json, Value};
use tauri::ipc::{InvokeResponseBody, IpcResponse};
use tauri::test::{mock_builder, mock_context, noop_assets};
use tauri::Manager;

use boats::{boat_rom, BoatAdapter};
use crew::{crew_rom, CrewAdapter, MORALE_REASON, SLOT0_CERTS_AT, SPARE_GEAR_REASON};
use guild::{guild_rom, GuildAdapter, COINS_AT};
use market::{market_rom, MarketAdapter, PRICES_AT};
use racing::{
    racing_rom, RacingAdapter, FLAGS_AT, INITIAL_FLAGS, PIT_LIMITER_BIT, TRACK_GRIP_REASON,
    WET_MAP_BIT,
};

struct Studio {
    dir: PathBuf,
    registry: CommandRegistry,
    person: CommandContext,
    platform: Arc<dyn PlatformAdapter>,
    catalog: AdapterCatalog,
}

impl Studio {
    async fn open(tag: &str, rom: &[u8], game: Arc<dyn GameAdapter>) -> Self {
        let dir = std::env::temp_dir().join(format!("cartridge-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
        let catalog = AdapterCatalog::new(vec![game]);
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
        let store = ProjectStore::open_unchecked(&dir).expect("open store");
        let writer = ProjectWriter::spawn(store, events.clone()).expect("spawn writer");
        let created = writer.create_project("p1", tag, rom).await;
        created.expect("create project");
        let person = CommandContext {
            caller: CallerKind::Ui,
            active_capabilities: BTreeSet::new(),
            writer,
            events,
        };
        Self {
            dir,
            registry,
            person,
            platform,
            catalog,
        }
    }

    async fn call(&self, command: &str, mut params: Value) -> Value {
        params["project_id"] = json!("p1");
        let answer = self.registry.dispatch(command, params, &self.person).await;
        answer.unwrap_or_else(|e| panic!("{command}: {e}"))
    }
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[tokio::test]
async fn a_game_unlike_pokemon_goes_from_names_to_an_approved_change() {
    let studio = Studio::open("boats", &boat_rom(), Arc::new(BoatAdapter::new())).await;
    let call = |command, params| studio.call(command, params);
    let app = mock_builder()
        .manage(PictureReader::new(
            studio.person.writer.clone(),
            Arc::clone(&studio.platform),
            studio.catalog.clone(),
        ))
        .build(mock_context(noop_assets()))
        .expect("build app");

    let sails = call("entity_names", json!({"list": "sails"})).await;
    let striped = &sails["names"][1];
    assert_eq!(striped, &json!({"value": 1, "name": "Striped sail"}));

    let edit = json!({
        "schema_id": "boats", "entity_id": "0",
        "fields": {
            "sail": {"kind": "u8", "value": striped["value"]},
            "tea": {"kind": "u8", "value": 12}
        }
    });
    let preview = call("change_preview", json!({"edits": [edit]})).await;
    let shown = &preview["records"][0];
    assert_eq!(shown["error"], Value::Null);
    let outcome = |side: &str| &shown[side]["outcome"];
    for side in ["before", "after"] {
        assert_eq!(outcome(side)["main"]["title"]["text"], "Heron");
        assert_eq!(outcome(side)["members"][0]["title"]["text"], "Tea");
        assert_eq!(outcome(side)["members"][0]["picture"], Value::Null);
    }
    let cargo = |side: &str| &outcome(side)["members"][0]["details"][0]["text"];
    assert_eq!(
        (cargo("before"), cargo("after")),
        (&json!("3 crates"), &json!("12 crates"))
    );
    assert_eq!(
        shown["notes"][0]["text"],
        "The Heron sits low in the water."
    );

    let picture = &outcome("after")["main"]["picture"];
    assert_eq!(picture["label"], "Striped sail");
    let set = picture["set"].as_str().expect("set").to_owned();
    let reply = rom_pictures("p1".into(), 0, set, vec![0, 1], app.state()).await;
    let InvokeResponseBody::Raw(bytes) = reply.expect("pictures").body().expect("body") else {
        panic!("pictures must not be JSON");
    };
    let one = 4 + 32 * 48 * 4;
    assert_eq!(bytes.len(), 2 * one);
    for picture in bytes.chunks(one) {
        assert_eq!(picture[..4], [32, 0, 48, 0], "32 wide and 48 tall");
    }
    assert_ne!(bytes[4..one], bytes[one + 4..]);

    let suggestion = json!({"request_id": "r1", "expected_revision": 0, "edits": [edit]});
    let suggestion = call("entity_batch_propose", suggestion).await;
    call("changes_commit", json!({"proposal_id": suggestion["id"]})).await;
    let mut unchanged = edit;
    unchanged["fields"] = json!({});
    let saved = call("change_preview", json!({"edits": [unchanged]})).await;
    assert_eq!(saved["rev"], 1);
    assert_eq!(saved["records"][0]["before"], shown["after"]);
}

#[tokio::test]
async fn a_number_below_zero_goes_from_an_edit_to_saved_bytes_and_back() {
    let studio = Studio::open("guild", &guild_rom(), Arc::new(GuildAdapter::new())).await;
    let edit = |fields: Value| json!({"schema_id": "people", "entity_id": "0", "fields": fields});
    let look = async |fields: Value| {
        let edits = json!({"edits": [edit(fields)]});
        studio.call("change_preview", edits).await["records"][0].clone()
    };
    let stored = |shown: &Value, side: &str, field: &str| {
        shown[side]["record"]["fields"][field]["value"].as_i64()
    };
    let pace = |shown: &Value, side: &str| {
        let shown = &shown[side]["outcome"]["members"][3];
        assert_eq!(shown["title"]["text"], "Pace");
        shown["details"][0]["text"].clone()
    };

    let schemas = studio.call("entity_schemas", json!({})).await;
    let bonus = &schemas["schemas"][0]["fields"][4];
    assert_eq!(bonus["field_type"], json!({"kind": "i8"}));
    assert_eq!(bonus["constraints"]["min"], -20);

    // A trade changes several stats at once, and one of them ends below zero.
    let mason = look(json!({"trade": {"kind": "u8", "value": 1}})).await;
    assert_eq!(stored(&mason, "before", "pace"), Some(-5));
    assert_eq!(
        (pace(&mason, "before"), pace(&mason, "after")),
        (json!("35"), json!("-11"))
    );

    let trade = json!({"text": "Mason", "field": "trade", "label": "Trade"});
    assert_eq!(mason["after"]["outcome"]["main"]["details"][0], trade);

    let changes = json!({
        "pace": {"kind": "i8", "value": -7},
        "coins": {"kind": "i16", "value": -300}
    });
    let shown = look(changes.clone()).await;
    assert_eq!(shown["error"], Value::Null);
    assert_eq!(pace(&shown, "after"), "33");

    let suggestion = json!({"request_id": "r1", "expected_revision": 0, "edits": [edit(changes)]});
    let suggestion = studio.call("entity_batch_propose", suggestion).await;
    let approve = json!({"proposal_id": suggestion["id"]});
    studio.call("changes_commit", approve).await;
    let saved = look(json!({})).await;
    assert_eq!(saved["before"], shown["after"]);
    let read = studio.person.writer.read_project_revision("p1", None).await;
    let (_, rev, rom, _) = read.expect("saved version");
    assert_eq!(rev, 1);
    assert_eq!(rom[0xC4], 0xF9);
    assert_eq!(rom[COINS_AT..COINS_AT + 2], [0xD4, 0xFE]);

    let versions = json!({"from_rev": 0, "to_rev": 1});
    let compared = studio.call("rom_diff", versions).await["fields"].clone();
    let changed = compared["changes"].as_array().expect("changes").iter();
    let changed: Vec<Value> = changed
        .map(|c| json!([c["field_label"], c["before"]["value"], c["after"]["value"]]))
        .collect();
    assert_eq!(
        changed,
        [json!(["Pace bonus", -5, -7]), json!(["Coins", -85, -300])]
    );
    assert_eq!(compared["unnamed"], json!([]));

    for (field, value, reason) in [
        (
            "pace",
            json!({"kind": "i8", "value": -200}),
            "Pace bonus: must be -20 to 20",
        ),
        (
            "pace",
            json!({"kind": "u8", "value": 251}),
            "Pace bonus: must be -20 to 20",
        ),
        (
            "pace",
            json!({"kind": "u8", "value": 3}),
            r#"Pace bonus: send pace as {"kind":"i8","value":3}"#,
        ),
        (
            "coins",
            json!(-12),
            r#"Coins: send coins as {"kind":"i16","value":-12}"#,
        ),
        ("coins", json!(-70000), "Coins: must be -500 to 500"),
    ] {
        assert_eq!(look(json!({field: value})).await["error"], reason);
    }
}

#[tokio::test]
async fn an_edit_cannot_break_a_limit_it_brings() {
    let studio = Studio::open("limits", &guild_rom(), Arc::new(GuildAdapter::new())).await;
    let person = |trade: u8, heft: i8| {
        json!({"schema_id": "people", "entity_id": "0", "fields": {
            "trade": {"kind": "u8", "value": trade}, "heft": {"kind": "i8", "value": heft}
        }})
    };
    let refused = async |rev: i64, edit: Value| {
        let shown = studio
            .call("change_preview", json!({"edits": [edit]}))
            .await;
        assert_eq!(shown["records"][0]["after"], Value::Null);
        assert_eq!(
            shown["records"][0]["error"],
            "Heft bonus: Couriers travel light"
        );
        let versioned = json!({"project_id": "p1", "request_id": "no", "expected_revision": rev});
        let (mut one, mut several) = (edit.clone(), versioned.clone());
        for (key, value) in versioned.as_object().expect("object") {
            one[key] = value.clone();
        }
        several["edits"] = json!([edit]);
        for (command, params) in [("entity_propose", one), ("entity_batch_propose", several)] {
            let answer = studio.registry.dispatch(command, params, &studio.person);
            let why = answer.await.expect_err(command).to_string();
            assert!(why.ends_with("Heft bonus: Couriers travel light"), "{why}");
        }
    };
    // Tamsin is a Courier. Leaving the trade doesn't loosen its limit in the same change.
    refused(0, person(1, 15)).await;

    let mason = json!({"request_id": "mason", "expected_revision": 0, "edits": [person(1, 3)]});
    let mason = studio.call("entity_batch_propose", mason).await;
    let approve = json!({"proposal_id": mason["id"]});
    studio.call("changes_commit", approve).await;
    refused(1, person(0, 15)).await;
    let fits = json!({"edits": [person(0, 4)]});
    let fits = studio.call("change_preview", fits).await;
    assert_eq!(fits["records"][0]["error"], Value::Null);
}

#[tokio::test]
async fn a_game_unlike_pokemon_moves_a_person_on_its_map() {
    let studio = Studio::open("market", &market_rom(), Arc::new(MarketAdapter::new())).await;
    let look = async || {
        let answer = studio.call("map_look", json!({"map_id": "square"})).await;
        answer["look"].clone()
    };
    let before = look().await;
    let orla = &before["marks"][0];
    assert_eq!((&orla["x"], &orla["y"]), (&json!(1), &json!(0)));

    // The mark alone says which record to edit.
    let move_to = |column: u8, row: u8| {
        json!({
            "schema_id": orla["record"]["schema_id"], "entity_id": orla["record"]["id"],
            "fields": {
                "column": {"kind": "u8", "value": column},
                "row": {"kind": "u8", "value": row}
            }
        })
    };
    let preview = async |edit: Value| {
        let shown = studio.call("change_preview", json!({"edits": [edit]}));
        shown.await["records"][0].clone()
    };
    let off = preview(move_to(6, 0)).await;
    assert_eq!(off["error"], "Column: must be 0 to 5");
    let shown = preview(move_to(3, 2)).await;
    assert_eq!(shown["error"], Value::Null);
    assert_eq!(look().await, before, "a preview moves nobody");

    let mut suggestion = move_to(3, 2);
    suggestion["request_id"] = json!("r1");
    suggestion["expected_revision"] = json!(0);
    let suggestion = studio.call("entity_propose", suggestion).await;
    let approve = json!({"proposal_id": suggestion["id"]});
    studio.call("changes_commit", approve).await;

    let mut expected = before.clone();
    expected["marks"][0]["x"] = json!(3);
    expected["marks"][0]["y"] = json!(2);
    assert_eq!(look().await, expected);
    let mut unchanged = move_to(0, 0);
    unchanged["fields"] = json!({});
    assert_eq!(preview(unchanged).await["before"], shown["after"]);
}

#[tokio::test]
async fn bytes_that_add_a_value_people_can_edit_are_refused_by_name() {
    let studio = Studio::open("prices", &market_rom(), Arc::new(MarketAdapter::new())).await;
    let use_the_record = |name: &str| {
        format!("This changes Price on {name}. Suggest it with entity_propose, so the person sees it before and after.")
    };
    let (orla, fenwick) = (PRICES_AT, PRICES_AT + 1);
    let cannot_read = "After this, Cartridge couldn't read Fenwick. Suggest changes to it with entity_propose, so the person sees them before and after.";
    for (prices, reason) in [
        (vec![(orla, 9)], use_the_record("Orla")),
        (vec![(fenwick, 40)], use_the_record("Fenwick")),
        // Only one of each pair could be given through the record.
        (vec![(orla, 9), (fenwick, 100)], use_the_record("Orla")),
        (vec![(orla, 10), (fenwick, 40)], use_the_record("Fenwick")),
        // None of these could be given through the record.
        (
            vec![(orla, 10)],
            "Orla: Price: Top-row sellers ask 9 or less".into(),
        ),
        (
            vec![(fenwick, 100)],
            "Fenwick: Price: must be 1 to 99".into(),
        ),
        (vec![(fenwick, 255)], cannot_read.into()),
    ] {
        let part = |(at, price)| json!({"name": "What it costs", "offset": at, "bytes": [price]});
        let patches: Vec<Value> = prices.into_iter().map(part).collect();
        let suggestion = json!({
            "id": "price", "project_id": "p1", "request_id": "price", "expected_revision": 0,
            "what_changes": "Someone at the market starts to sell",
            "patches": patches
        });
        let dispatched = studio
            .registry
            .dispatch("changes_propose", suggestion, &studio.person);
        let why = dispatched.await.expect_err(&reason).to_string();
        assert_eq!(why, reason);
    }
    // The advice works.
    let price = json!({
        "schema_id": "sellers", "entity_id": "0", "request_id": "r1", "expected_revision": 0,
        "fields": {"price": {"kind": "u8", "value": 9}}
    });
    let suggestion = studio.call("entity_propose", price).await;
    assert_eq!(suggestion["status"], "pending");
}

#[tokio::test]
async fn crew_game_runs_declared_members_derived_values_and_three_states_end_to_end() {
    let rom = crew_rom();
    let studio = Studio::open("crew", &rom, Arc::new(CrewAdapter::new())).await;

    // 1. match_rom -> project_get + entity_schemas
    let snapshot = studio.call("project_get", json!({})).await;
    let caps = snapshot["capabilities"].as_array().expect("capabilities");
    for kind in ["entity_read", "entity_edit"] {
        assert!(
            caps.iter()
                .any(|c| c["kind"] == kind && c["available"] == true),
            "expected capability {kind}"
        );
    }

    let schemas = studio.call("entity_schemas", json!({})).await;
    assert_eq!(schemas["profile_id"], "crew");
    let schema = &schemas["schemas"][0];
    assert_eq!(schema["id"], "vessels");
    assert_eq!(schema["members"]["label"], "Crew");
    assert_eq!(schema["members"]["count_field"], "crew_count");
    assert_eq!(
        schema["members"]["groups"],
        json!(["Basics", "Skills", "Gear", "Training"])
    );

    // 2. list_entities via entity_search
    let listed = studio
        .call("entity_search", json!({"schema_id": "vessels"}))
        .await;
    assert_eq!(listed["items"][0]["id"], "0");
    assert_eq!(listed["items"][0]["label"], "Kestrel");

    // 3. entity_get checks availability & derived values
    let got = studio
        .call(
            "entity_get",
            json!({"schema_id": "vessels", "entity_id": "0"}),
        )
        .await;
    assert_eq!(got["names"]["leader"], "Captain Vance");
    assert_eq!(got["names"]["crew_0_gear"], "Brass Compass");
    assert_eq!(got["names"]["crew_0_skills"], "Grapple, Patch Hull");
    // Undeclared upper bits in the certs byte are masked out on read.
    assert_eq!(got["record"]["fields"]["crew_0_certs"]["value"], 0b0011);
    assert_eq!(
        got["availability"]["crew_0_spare_gear"],
        json!({"state": "can_be_stored", "reason": SPARE_GEAR_REASON})
    );
    assert_eq!(
        got["availability"]["crew_0_morale"],
        json!({"state": "not_stored", "reason": MORALE_REASON})
    );
    assert_eq!(got["derived"][0]["id"], "crew_0_readiness");
    assert_eq!(got["derived"][0]["value"], "36");
    assert_eq!(got["derived"][1]["id"], "crew_1_readiness");
    assert_eq!(got["derived"][1]["value"], "43");
    assert_eq!(
        got["derived"][0]["decided_by"][0],
        json!({"kind": "field", "field": "leader", "label": "Leader"})
    );

    // 4. entity_names returns NameEntry.detail and filters on detail via query
    let repair_skills = studio
        .call("entity_names", json!({"list": "skills", "query": "Repair"}))
        .await;
    assert_eq!(repair_skills["total"], 1);
    assert_eq!(
        repair_skills["names"][0],
        json!({"value": 2, "name": "Patch Hull", "detail": "Repair · Power 0"})
    );
    let power_skills = studio
        .call(
            "entity_names",
            json!({"list": "skills", "query": "Power 95"}),
        )
        .await;
    assert_eq!(power_skills["names"][0]["name"], "Full Steam");

    // 5. Refusing CanBeStored, NotStored, gapless list violation, and bitset min_selected
    for (field, value, expected) in [
        (
            "crew_0_spare_gear",
            json!({"kind": "u8", "value": 2}),
            format!("Member 1 spare gear: {SPARE_GEAR_REASON}"),
        ),
        (
            "crew_0_morale",
            json!({"kind": "u8", "value": 5}),
            format!("Member 1 morale: {MORALE_REASON}"),
        ),
        (
            "crew_0_skills",
            json!({"kind": "list", "value": [{"kind": "u16", "value": 0}, {"kind": "u16", "value": 1}]}),
            "Member 1 skills: can't leave an empty slot before another entry".into(),
        ),
        (
            "crew_0_certs",
            json!({"kind": "bitset", "value": 0}),
            "Member 1 certifications: select at least 1".into(),
        ),
    ] {
        let bad = json!({"schema_id": "vessels", "entity_id": "0", "fields": {field: value}});
        let shown = studio.call("change_preview", json!({"edits": [bad]})).await;
        assert_eq!(shown["records"][0]["after"], Value::Null);
        assert_eq!(shown["records"][0]["error"], expected);

        let prop = json!({
            "project_id": "p1", "request_id": format!("bad-{field}"), "expected_revision": 0,
            "schema_id": "vessels", "entity_id": "0", "fields": {field: value}
        });
        let err = studio
            .registry
            .dispatch("entity_propose", prop, &studio.person)
            .await
            .expect_err("unavailable or invalid edit must be refused")
            .to_string();
        assert_eq!(err, expected);
    }

    // ScaledInt no-churn: display 12 alone is a no-op against raw 100, and alongside another edit raw 100 is preserved.
    let noop_scaled = studio
        .call(
            "change_preview",
            json!({"edits": [{
                "schema_id": "vessels",
                "entity_id": "0",
                "fields": {"crew_0_proficiency": {"kind": "scaled_int", "value": {"display": 12}}}
            }]}),
        )
        .await;
    assert_eq!(noop_scaled["records"][0]["error"], "This changes nothing");
    let keep_raw = studio
        .call(
            "change_preview",
            json!({"edits": [{
                "schema_id": "vessels",
                "entity_id": "0",
                "fields": {
                    "leader": {"kind": "u8", "value": 1},
                    "crew_0_proficiency": {"kind": "scaled_int", "value": {"display": 12}}
                }
            }]}),
        )
        .await;
    assert_eq!(keep_raw["records"][0]["error"], Value::Null);
    assert_eq!(
        keep_raw["records"][0]["after"]["record"]["fields"]["crew_0_proficiency"]["value"]["raw"],
        100
    );

    // Wrong variant on a newly grown slot surfaces TypeMismatch guidance, not UnknownField.
    let bad_new_slot = studio
        .call(
            "change_preview",
            json!({"edits": [{
                "schema_id": "vessels",
                "entity_id": "0",
                "fields": {
                    "crew_count": {"kind": "u8", "value": 3},
                    "crew_2_role": {"kind": "bool", "value": true}
                }
            }]}),
        )
        .await;
    assert!(
        bad_new_slot["records"][0]["error"]
            .as_str()
            .is_some_and(|e| e.starts_with("Member 3 role: send crew_2_role as")),
        "expected TypeMismatch guidance, got {:?}",
        bad_new_slot["records"][0]["error"]
    );

    // 6. change_preview: edit scaled int, bitset, gapless skills, gear, leader, and grow crew_count 2 -> 3
    let fields = json!({
        "leader": {"kind": "u8", "value": 1},
        "crew_count": {"kind": "u8", "value": 3},
        "crew_0_gear": {"kind": "u8", "value": 4},
        "crew_0_proficiency": {"kind": "scaled_int", "value": {"display": 24}},
        "crew_0_certs": {"kind": "bitset", "value": 0b1011},
        "crew_0_skills": {"kind": "list", "value": [
            {"kind": "u16", "value": 6},
            {"kind": "u16", "value": 3},
            {"kind": "u16", "value": 1}
        ]},
        "crew_2_role": {"kind": "u8", "value": 3},
        "crew_2_gear": {"kind": "u8", "value": 3},
        "crew_2_proficiency": {"kind": "scaled_int", "value": {"display": 10}},
        "crew_2_certs": {"kind": "bitset", "value": 0b1001},
        "crew_2_skills": {"kind": "list", "value": [
            {"kind": "u16", "value": 2},
            {"kind": "u16", "value": 6}
        ]}
    });
    let preview = studio
        .call(
            "change_preview",
            json!({"edits": [{"schema_id": "vessels", "entity_id": "0", "fields": fields}]}),
        )
        .await;
    let shown = &preview["records"][0];
    assert_eq!(shown["error"], Value::Null);
    assert_eq!(shown["before"]["derived"][0]["value"], "36");
    assert_eq!(shown["after"]["derived"][0]["value"], "65");
    assert_eq!(shown["before"]["derived"][1]["value"], "43");
    assert_eq!(shown["after"]["derived"][1]["value"], "49");
    assert_eq!(shown["after"]["derived"][2]["id"], "crew_2_readiness");
    assert_eq!(shown["after"]["derived"][2]["value"], "41");
    assert_eq!(
        shown["after"]["names"]["crew_0_skills"],
        "Full Steam, Flare Shot, Grapple"
    );

    // 7. entity_propose -> changes_commit
    let proposal = studio
        .call(
            "entity_propose",
            json!({
                "request_id": "crew-edit-1",
                "expected_revision": 0,
                "schema_id": "vessels",
                "entity_id": "0",
                "fields": fields
            }),
        )
        .await;
    assert_eq!(proposal["status"], "pending");
    studio
        .call("changes_commit", json!({"proposal_id": proposal["id"]}))
        .await;

    let saved = studio
        .call(
            "entity_get",
            json!({"schema_id": "vessels", "entity_id": "0"}),
        )
        .await;
    assert_eq!(saved["rev"], 1);
    assert_eq!(saved["record"], shown["after"]["record"]);
    assert_eq!(saved["derived"], shown["after"]["derived"]);
    // Undeclared upper bits (0xA0) in slot 0's certs byte stay untouched after write.
    let (_, _, saved_crew_rom, _) = studio
        .person
        .writer
        .read_project_revision("p1", None)
        .await
        .expect("saved crew rom");
    assert_eq!(saved_crew_rom[SLOT0_CERTS_AT], 0b1010_1011);

    // 8. rom_diff proves locate_fields names every changed field with empty unnamed list
    let diff = studio
        .call("rom_diff", json!({"from_rev": 0, "to_rev": 1}))
        .await;
    let field_diff = &diff["fields"];
    assert_eq!(field_diff["status"], "available");
    assert_eq!(field_diff["unnamed"], json!([]));
    let changed_fields: BTreeSet<String> = field_diff["changes"]
        .as_array()
        .expect("changes")
        .iter()
        .map(|c| c["field"].as_str().expect("field").to_owned())
        .collect();
    let expected_fields: BTreeSet<String> = [
        "leader",
        "crew_count",
        "crew_0_gear",
        "crew_0_proficiency",
        "crew_0_certs",
        "crew_0_skills",
        "crew_2_role",
        "crew_2_gear",
        "crew_2_proficiency",
        "crew_2_certs",
        "crew_2_skills",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    assert_eq!(changed_fields, expected_fields);
}

#[tokio::test]
async fn racing_game_runs_non_rpg_parts_signed_handling_bitfield_and_derived_balance_end_to_end() {
    let rom = racing_rom();
    let studio = Studio::open("racing", &rom, Arc::new(RacingAdapter::new())).await;

    // 1. match_rom -> entity_schemas (no members, no RPG stats screen)
    let schemas = studio.call("entity_schemas", json!({})).await;
    assert_eq!(schemas["profile_id"], "racing");
    let schema = &schemas["schemas"][0];
    assert_eq!(schema["id"], "entries");
    assert_eq!(schema.get("members"), None);

    // 2. list_entities via entity_search
    let listed = studio
        .call("entity_search", json!({"schema_id": "entries"}))
        .await;
    assert_eq!(listed["items"][0]["label"], "Sora Lind — Falcon GT");

    // 3. entity_get checks negative i8/i16/i32, 16-bit bitfield bool, NotStored, and derived lap balance
    let got = studio
        .call(
            "entity_get",
            json!({"schema_id": "entries", "entity_id": "0"}),
        )
        .await;
    assert_eq!(got["record"]["fields"]["camber"]["value"], -4);
    assert_eq!(got["record"]["fields"]["aero_bias"]["value"], -120);
    assert_eq!(
        got["record"]["fields"]["suspension_offset"]["value"],
        -42_000
    );
    assert_eq!(got["record"]["fields"]["pit_limiter"]["value"], false);
    assert_eq!(got["names"]["parts"], "Soft Slicks, Roll Cage");
    assert_eq!(
        got["availability"]["track_grip"],
        json!({"state": "not_stored", "reason": TRACK_GRIP_REASON})
    );
    assert_eq!(got["derived"][0]["id"], "lap_balance");
    assert_eq!(got["derived"][0]["value"], "-49 (Oversteer)");

    // 4. entity_names filters parts by NameEntry.detail metadata
    let light_parts = studio
        .call(
            "entity_names",
            json!({"list": "parts", "query": "Weight -6"}),
        )
        .await;
    assert_eq!(light_parts["total"], 1);
    assert_eq!(
        light_parts["names"][0],
        json!({"value": 3, "name": "Light Flywheel", "detail": "Grip +4 · Weight -6"})
    );

    // 5. NotStored field refusal
    let bad = json!({
        "schema_id": "entries", "entity_id": "0",
        "fields": {"track_grip": {"kind": "u8", "value": 80}}
    });
    let shown_bad = studio.call("change_preview", json!({"edits": [bad]})).await;
    let expected_err = format!("Track grip: {TRACK_GRIP_REASON}");
    assert_eq!(shown_bad["records"][0]["error"], expected_err);
    let err = studio
        .registry
        .dispatch(
            "entity_propose",
            json!({
                "project_id": "p1", "request_id": "bad-grip", "expected_revision": 0,
                "schema_id": "entries", "entity_id": "0",
                "fields": {"track_grip": {"kind": "u8", "value": 80}}
            }),
            &studio.person,
        )
        .await
        .expect_err("NotStored edit must be refused")
        .to_string();
    assert_eq!(err, expected_err);

    // 6. change_preview: parts list, negative i8/i16/i32, two 16-bit bitfield bools -> live derived lap balance
    let fields = json!({
        "parts": {"kind": "list", "value": [
            {"kind": "u16", "value": 3},
            {"kind": "u16", "value": 1},
            {"kind": "u16", "value": 2}
        ]},
        "camber": {"kind": "i8", "value": -2},
        "aero_bias": {"kind": "i16", "value": -50},
        "suspension_offset": {"kind": "i32", "value": -12_000},
        "pit_limiter": {"kind": "bool", "value": true},
        "wet_map": {"kind": "bool", "value": true}
    });
    let preview = studio
        .call(
            "change_preview",
            json!({"edits": [{"schema_id": "entries", "entity_id": "0", "fields": fields}]}),
        )
        .await;
    let shown = &preview["records"][0];
    assert_eq!(shown["error"], Value::Null);
    assert_eq!(shown["before"]["derived"][0]["value"], "-49 (Oversteer)");
    assert_eq!(shown["after"]["derived"][0]["value"], "+1 (Balanced)");
    assert_eq!(
        shown["after"]["names"]["parts"],
        "Light Flywheel, Soft Slicks, Carbon Wing"
    );

    // 7. entity_propose -> changes_commit + verify 16-bit flags word preserves untouched bits
    let proposal = studio
        .call(
            "entity_propose",
            json!({
                "request_id": "racing-edit-1",
                "expected_revision": 0,
                "schema_id": "entries",
                "entity_id": "0",
                "fields": fields
            }),
        )
        .await;
    assert_eq!(proposal["status"], "pending");
    studio
        .call("changes_commit", json!({"proposal_id": proposal["id"]}))
        .await;

    let (_, rev, saved_rom, _) = studio
        .person
        .writer
        .read_project_revision("p1", None)
        .await
        .expect("saved version");
    assert_eq!(rev, 1);
    let saved_flags = u16::from_le_bytes([saved_rom[FLAGS_AT], saved_rom[FLAGS_AT + 1]]);
    assert_eq!(saved_flags, INITIAL_FLAGS | PIT_LIMITER_BIT | WET_MAP_BIT);

    // 8. rom_diff proves locate_fields names every changed field with empty unnamed list
    let diff = studio
        .call("rom_diff", json!({"from_rev": 0, "to_rev": 1}))
        .await;
    let field_diff = &diff["fields"];
    assert_eq!(field_diff["status"], "available");
    assert_eq!(field_diff["unnamed"], json!([]));
    let changed_fields: BTreeSet<String> = field_diff["changes"]
        .as_array()
        .expect("changes")
        .iter()
        .map(|c| c["field"].as_str().expect("field").to_owned())
        .collect();
    let expected_fields: BTreeSet<String> = [
        "parts",
        "camber",
        "aero_bias",
        "suspension_offset",
        "pit_limiter",
        "wet_map",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    assert_eq!(changed_fields, expected_fields);
}
