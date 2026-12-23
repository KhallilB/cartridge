//! A game that isn't Pokemon, from its names to an approved change, through the public trait.

#[path = "made_up/boats.rs"]
mod boats;

use std::collections::BTreeSet;
use std::fs;
use std::sync::Arc;

use cartridge_lib::adapters::gba_platform::GbaPlatformAdapter;
use cartridge_lib::persistence::store::ProjectStore;
use cartridge_lib::runtime::entities::{register_entity_commands, AdapterCatalog};
use cartridge_lib::runtime::events::EventBus;
use cartridge_lib::runtime::pictures::{rom_pictures, PictureReader};
use cartridge_lib::runtime::registry::{
    register_core_commands, CallerKind, CommandContext, CommandRegistry,
};
use cartridge_lib::runtime::writer::ProjectWriter;
use cartridge_lib::sdk::PlatformAdapter;
use serde_json::{json, Value};
use tauri::ipc::{InvokeResponseBody, IpcResponse};
use tauri::test::{mock_builder, mock_context, noop_assets};
use tauri::Manager;

use boats::{boat_rom, BoatAdapter};

#[tokio::test]
async fn a_game_unlike_pokemon_goes_from_names_to_an_approved_change() {
    let dir = std::env::temp_dir().join(format!("cartridge-boats-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir");

    let platform: Arc<dyn PlatformAdapter> = Arc::new(GbaPlatformAdapter::new());
    let catalog = AdapterCatalog::new(vec![Arc::new(BoatAdapter::new())]);
    let mut registry = CommandRegistry::new();
    register_core_commands(&mut registry).expect("register core");
    register_entity_commands(&mut registry, Arc::clone(&platform), catalog.clone())
        .expect("register records");
    let events = EventBus::default();
    let store = ProjectStore::open(&dir).expect("open store");
    let writer = ProjectWriter::spawn(store, events.clone()).expect("spawn writer");
    let created = writer.create_project("p1", "Boats", &boat_rom()).await;
    created.expect("create project");
    let app = mock_builder()
        .manage(PictureReader::new(writer.clone(), platform, catalog))
        .build(mock_context(noop_assets()))
        .expect("build app");
    let person = CommandContext {
        caller: CallerKind::Ui,
        active_capabilities: BTreeSet::new(),
        writer,
        events,
    };
    let call = async |command: &str, mut params: Value| {
        params["project_id"] = json!("p1");
        let answer = registry.dispatch(command, params, &person).await;
        answer.unwrap_or_else(|e| panic!("{command}: {e}"))
    };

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

    let _ = fs::remove_dir_all(&dir);
}
