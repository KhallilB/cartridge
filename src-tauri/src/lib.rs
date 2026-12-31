#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod adapters;
pub mod agent;
#[allow(clippy::expect_used, clippy::disallowed_types)]
pub mod emulator;
#[path = "../../fixtures/homebrew/mod.rs"]
pub mod homebrew_fixture;
pub mod mcp;
pub mod persistence;
#[path = "../../fixtures/play_test/mod.rs"]
pub mod play_test_fixture;
#[allow(clippy::expect_used)]
#[path = "../../fixtures/practice/mod.rs"]
pub mod practice_fixture;
pub mod runtime;
pub mod scenarios;
pub mod sdk;

use std::sync::Arc;

use tauri::menu::{Menu, MenuItem, Submenu};
use tauri::{Emitter, Manager};

pub const MENU_EMULATOR_RELOAD: &str = "emulator_reload";
pub const MENU_WINDOW_RELOAD: &str = "window_reload";
pub const EVENT_EMULATOR_RELOAD: &str = "emulator:reload";

/// Preserves standard macOS/Windows menus while claiming Cmd+R for game reload and Cmd+Shift+R for window reload.
fn build_app_menu<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> tauri::Result<Menu<R>> {
    let menu = Menu::default(app)?;
    let reload_game = MenuItem::with_id(
        app,
        MENU_EMULATOR_RELOAD,
        "Restart Game",
        true,
        Some("CmdOrCtrl+R"),
    )?;
    let reload_window = MenuItem::with_id(
        app,
        MENU_WINDOW_RELOAD,
        "Reload Project Window",
        true,
        Some("CmdOrCtrl+Shift+R"),
    )?;
    let game_menu = Submenu::with_items(app, "Game", true, &[&reload_game, &reload_window])?;
    menu.append(&game_menu)?;
    Ok(menu)
}

fn handle_menu_event<R: tauri::Runtime>(app: &tauri::AppHandle<R>, menu_id: &str) {
    match menu_id {
        MENU_EMULATOR_RELOAD => {
            let _ = app.emit(EVENT_EMULATOR_RELOAD, ());
        }
        MENU_WINDOW_RELOAD => {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.eval("window.location.reload()");
            }
        }
        _ => {}
    }
}

#[tauri::command]
fn runtime_status() -> &'static str {
    "ok"
}

#[allow(clippy::expect_used, clippy::disallowed_types)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .menu(build_app_menu)
        .on_menu_event(|app, event| handle_menu_event(app, event.id().as_ref()))
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let platform: Arc<dyn sdk::PlatformAdapter> =
                Arc::new(adapters::gba_platform::GbaPlatformAdapter::new());
            let rule = Arc::new(runtime::writer::MustOpen(Arc::clone(&platform)));
            let store = persistence::store::ProjectStore::open(&data_dir, rule)?;
            let events = runtime::events::EventBus::default();
            let writer = runtime::writer::ProjectWriter::spawn(store, events.clone())?;
            let mut registry = runtime::registry::CommandRegistry::new();
            let catalog = runtime::entities::AdapterCatalog::new(vec![Arc::new(
                adapters::gen3_engine::Gen3Adapter::builtin_emerald()?,
            )]);
            app.manage(runtime::pictures::PictureReader::new(
                writer.clone(),
                Arc::clone(&platform),
                catalog.clone(),
            ));
            let saves = persistence::battery_saves::BatterySaveStore::open(&data_dir)?;
            let emulator_service =
                Arc::new(emulator::service::EmulatorService::spawn(Arc::new(saves))?);
            let source_workspaces = runtime::source_workspace::SourceWorkspaceRegistry::new()
                .with_adapters(vec![Arc::new(adapters::decomp_gen3::DecompGen3Adapter)]);
            let source_workspaces = Arc::new(source_workspaces);
            runtime::register_all_commands_with_workspaces(
                &mut registry,
                platform,
                catalog,
                data_dir.join("patches"),
                Arc::clone(&emulator_service),
                Arc::clone(&source_workspaces),
            )?;
            app.manage(emulator_service);
            app.manage(Arc::clone(&source_workspaces));
            runtime::bridge::attach_event_bridge(app.handle().clone(), &events);
            let runtime_state = runtime::bridge::RuntimeState::new(
                Arc::new(registry),
                writer.clone(),
                events.clone(),
            )
            .with_source_workspaces(source_workspaces);
            let handle = app.handle().clone();
            let agent_host = agent::host::AgentHost::new(
                agent::config::AgentConfigStore::new(
                    &data_dir,
                    Arc::new(agent::config::OsKeychainSecretStore),
                ),
                Arc::clone(runtime_state.registry()),
                writer.clone(),
                events.clone(),
                runtime_state.capabilities_handle(),
            )?
            .with_programs(move |project_id, agent| {
                let server = handle.state::<mcp::McpServerHandle>();
                let helper = mcp::connection::current_connection(&server).shim_path;
                let key = server.open_chat_key(project_id, agent)?;
                Ok((key, helper.unwrap_or_default().into()))
            });
            let mcp_handle = tauri::async_runtime::block_on(mcp::start_mcp_server(
                mcp::McpConfig::new(data_dir),
                Arc::clone(runtime_state.registry()),
                writer,
                events,
                runtime_state.capabilities_handle(),
            ))?;
            app.manage(Arc::new(agent_host));
            app.manage(runtime_state);
            app.manage(mcp_handle);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            runtime_status,
            runtime::bridge::command_list,
            runtime::bridge::command_invoke,
            runtime::bridge::agent_configure,
            runtime::bridge::agent_status,
            runtime::bridge::agent_cli_check,
            runtime::bridge::agent_plan_usage,
            runtime::bridge::agent_choose_cli,
            runtime::bridge::agent_choose_first_cli,
            runtime::bridge::agent_pick_program,
            runtime::bridge::agent_test_connection,
            runtime::bridge::agent_list_models,
            runtime::bridge::agent_find_local_models,
            runtime::bridge::agent_send_message,
            runtime::bridge::agent_cancel_turn,
            runtime::bridge::agent_new_chat,
            runtime::emulator::emu_frame,
            runtime::pictures::rom_pictures,
            mcp::connection::mcp_connection,
            mcp::outside_agents::mcp_outside_agents,
            mcp::connect_agent::mcp_connect_agent,
            mcp::connection::mcp_session_token,
            mcp::connection::mcp_cancel,
        ])
        .build(tauri::generate_context!())
        .expect("error while building cartridge application")
        .run(on_run_event);
}

/// Tauri exits via std::process::exit without dropping managed state, so clean up here.
fn on_run_event<R: tauri::Runtime>(app: &tauri::AppHandle<R>, event: tauri::RunEvent) {
    if !matches!(event, tauri::RunEvent::Exit) {
        return;
    }
    if let Some(emu) = app.try_state::<Arc<emulator::service::EmulatorService>>() {
        // A running script would hold up the save, and the quit with it.
        let _takeover = emu.take_over();
        if let Err(e) = emu.flush_battery_save() {
            eprintln!("{e}");
        }
    }
    if let Some(workspaces) =
        app.try_state::<Arc<runtime::source_workspace::SourceWorkspaceRegistry>>()
    {
        workspaces.shutdown_active_builds();
    }
    if let Some(agent_host) = app.try_state::<Arc<agent::host::AgentHost>>() {
        tauri::async_runtime::block_on(agent_host.shut_down());
    }
    if let Some(mcp_handle) = app.try_state::<mcp::McpServerHandle>() {
        mcp_handle.shutdown_now();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    use std::time::Duration;

    use tauri::test::{mock_builder, mock_context, noop_assets};
    use tauri::{Manager, RunEvent, WebviewWindowBuilder};

    use super::{on_run_event, runtime_status};
    use crate::emulator::service::{
        EmulatorService, RomImage, ScriptRequest, ScriptStep, MAX_SCRIPT_FRAMES,
    };
    use crate::emulator::test_rom::{build_battery_rom, SAVED_BYTE};
    use crate::emulator::{CoreState, EmulatorCore, EmulatorError, FRAME_RGBA_BYTES, GBA_KEY_A};
    use crate::persistence::battery_saves::{BatterySaveStore, StoredSave};

    struct MockEmulatorCore {
        loaded: bool,
        keys: u16,
        frames: u32,
        rate: u32,
    }

    impl EmulatorCore for MockEmulatorCore {
        fn load_rom(&mut self, rom_bytes: &[u8]) -> Result<(), EmulatorError> {
            if rom_bytes.is_empty() {
                return Err(EmulatorError::InvalidRom("empty ROM"));
            }
            self.loaded = true;
            Ok(())
        }

        fn step_frame(&mut self) -> Result<(), EmulatorError> {
            if !self.loaded {
                return Err(EmulatorError::RomNotLoaded);
            }
            self.frames += 1;
            Ok(())
        }

        fn set_keys(&mut self, keys: u16) {
            self.keys = keys;
        }

        fn read_frame_rgba(&self, out: &mut [u8]) -> Result<usize, EmulatorError> {
            if out.len() < FRAME_RGBA_BYTES {
                return Err(EmulatorError::BufferTooSmall {
                    expected: FRAME_RGBA_BYTES,
                    actual: out.len(),
                });
            }
            let fill = if self.keys & GBA_KEY_A != 0 {
                0xFF
            } else {
                0x11
            };
            out[..FRAME_RGBA_BYTES].fill(fill);
            Ok(FRAME_RGBA_BYTES)
        }

        fn sample_rate(&self) -> u32 {
            self.rate
        }

        fn drain_audio(&mut self, out: &mut [i16]) -> usize {
            let n = out.len().min(4);
            out[..n].fill(42);
            n
        }

        fn core_version(&self) -> String {
            "mock".into()
        }

        fn save_state(&mut self) -> Result<CoreState, EmulatorError> {
            Err(EmulatorError::StateRejected)
        }

        fn load_state(&mut self, _state: &CoreState) -> Result<(), EmulatorError> {
            Err(EmulatorError::StateRejected)
        }

        fn battery_save(&mut self) -> Option<Vec<u8>> {
            None
        }

        fn load_battery_save(&mut self, _save: &[u8]) -> Result<(), EmulatorError> {
            Err(EmulatorError::SaveRejected)
        }

        fn rewind(&mut self, _: &CoreState, _: Option<&[u8]>) -> Result<(), EmulatorError> {
            Err(EmulatorError::StateRejected)
        }

        fn read_work_ram(&mut self, address: u32, out: &mut [u8]) -> Result<(), EmulatorError> {
            Err(EmulatorError::InvalidAddress {
                address,
                len: out.len(),
            })
        }
    }

    #[test]
    fn quitting_the_app_stops_a_script_and_writes_the_battery_save() {
        let dir = std::env::temp_dir().join(format!("cartridge-quit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let saves = BatterySaveStore::open(&dir).expect("open saves");
        // An hour between background saves leaves only the exit hook to write this one.
        let service = EmulatorService::spawn_with_interval(
            Arc::new(saves.clone()),
            Duration::from_secs(3600),
        )
        .expect("spawn service");
        service.set_paused(true);
        service
            .load(RomImage {
                project_id: "p1".into(),
                rev: 0,
                artifact_sha256: String::new(),
                bytes: build_battery_rom(b"CHB0"),
            })
            .expect("load");
        service.set_keys(GBA_KEY_A).expect("hold A");
        service.step_frames(5).expect("save in game");
        assert_eq!(saves.read("p1"), Ok(StoredSave::Missing));

        let service = Arc::new(service);
        let agent = Arc::clone(&service);
        // Back-to-back scripts, so one is always in the way when the app quits.
        let scripts = std::thread::spawn(move || {
            (0..20).find_map(|_| {
                let script = ScriptRequest {
                    steps: vec![ScriptStep {
                        keys: 0,
                        frames: MAX_SCRIPT_FRAMES,
                    }],
                    wram_probes: vec![],
                    expected_frame_sha256: None,
                    timeout_ms: Some(30_000),
                };
                agent.run_script(script, &AtomicBool::new(false)).err()
            })
        });

        let app = mock_builder()
            .manage(service)
            .build(mock_context(noop_assets()))
            .expect("build app");
        WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("window");
        // Closing the last window ends the event loop, as quitting does.
        app.run(|app, event| {
            if matches!(event, RunEvent::Ready) {
                let window = app.get_webview_window("main").expect("main window");
                window.close().expect("close");
            }
            on_run_event(app, event);
        });

        let stopped = scripts.join().expect("script thread").map(|e| e.code());
        assert_eq!(stopped, Some("TAKEOVER_ACTIVE"));
        let stored = saves.read("p1");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(matches!(stored, Ok(StoredSave::Found(save)) if save[0] == SAVED_BYTE));
    }

    #[test]
    fn runtime_status_reports_ok() {
        assert_eq!(runtime_status(), "ok");
    }

    #[test]
    fn emulator_core_trait_object_swaps_without_libmgba() {
        let mut core: Box<dyn EmulatorCore> = Box::new(MockEmulatorCore {
            loaded: false,
            keys: 0,
            frames: 0,
            rate: 48_000,
        });

        assert_eq!(core.step_frame(), Err(EmulatorError::RomNotLoaded));
        assert_eq!(
            core.load_rom(&[]),
            Err(EmulatorError::InvalidRom("empty ROM"))
        );

        core.load_rom(&[0xEA; 256]).expect("load mock rom");
        core.set_keys(GBA_KEY_A);
        core.step_frame().expect("step mock frame");

        let mut short = vec![0u8; 8];
        assert_eq!(
            core.read_frame_rgba(&mut short),
            Err(EmulatorError::BufferTooSmall {
                expected: FRAME_RGBA_BYTES,
                actual: 8,
            })
        );

        let mut frame = vec![0u8; FRAME_RGBA_BYTES];
        assert_eq!(core.read_frame_rgba(&mut frame), Ok(FRAME_RGBA_BYTES));
        assert_eq!(frame[0], 0xFF);
        assert_eq!(core.sample_rate(), 48_000);

        let mut audio = [0i16; 8];
        assert_eq!(core.drain_audio(&mut audio), 4);
        assert_eq!(&audio[..4], &[42; 4]);
    }

    #[test]
    fn menu_emulator_reload_emits_event_without_panicking() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use tauri::Listener;

        let app = mock_builder()
            .build(mock_context(noop_assets()))
            .expect("build mock app");
        let saw_reload = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&saw_reload);
        app.listen(super::EVENT_EMULATOR_RELOAD, move |_| {
            flag.store(true, Ordering::SeqCst);
        });

        super::handle_menu_event(app.handle(), super::MENU_EMULATOR_RELOAD);
        assert!(saw_reload.load(Ordering::SeqCst));

        // Window reload with no main window fails closed cleanly without emitting emulator reload.
        saw_reload.store(false, Ordering::SeqCst);
        super::handle_menu_event(app.handle(), super::MENU_WINDOW_RELOAD);
        assert!(!saw_reload.load(Ordering::SeqCst));
    }
}
