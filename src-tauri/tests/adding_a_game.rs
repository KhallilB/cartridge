//! Games that aren't Pokemon, from their names to an approved change, through the public trait.

#[path = "made_up/boats.rs"]
mod boats;
#[path = "made_up/guild.rs"]
mod guild;
#[path = "made_up/market.rs"]
mod market;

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
use guild::{guild_rom, GuildAdapter, COINS_AT};
use market::{market_rom, MarketAdapter, PRICES_AT};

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
