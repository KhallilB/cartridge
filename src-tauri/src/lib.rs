#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod adapters;
#[allow(clippy::expect_used, clippy::disallowed_types)]
pub mod emulator;
#[path = "../../fixtures/homebrew/mod.rs"]
pub mod homebrew_fixture;
pub mod mcp;
pub mod persistence;
pub mod runtime;
pub mod sdk;

use std::sync::{Arc, Mutex};

use emulator::audio::AudioOutput;
use emulator::{EmulatorCore, MgbaCore, FRAME_RGBA_BYTES};
use rtrb::Producer;
use tauri::ipc::Response;
use tauri::{Manager, State};

struct EmulatorRuntime {
    core: Box<dyn EmulatorCore + Send>,
    audio_tx: Producer<i16>,
    _audio_out: Option<AudioOutput>,
    audio_scratch: Vec<i16>,
    frame_rgba: Vec<u8>,
}

impl EmulatorRuntime {
    fn boot_homebrew() -> Result<Self, String> {
        let (audio_tx, audio_out) = AudioOutput::try_start(44_100);
        let rate = audio_out.as_ref().map_or(44_100, AudioOutput::sample_rate);
        let mut core = MgbaCore::new(rate).map_err(|e| e.to_string())?;
        core.load_rom(&homebrew_fixture::build_homebrew_rom())
            .map_err(|e| e.to_string())?;
        Ok(Self {
            core: Box::new(core),
            audio_tx,
            _audio_out: audio_out,
            audio_scratch: vec![0i16; 4096],
            frame_rgba: vec![0u8; FRAME_RGBA_BYTES],
        })
    }

    fn step_and_read_rgba(&mut self, keys: u16) -> Result<Vec<u8>, String> {
        self.core.set_keys(keys);
        self.core.step_frame().map_err(|e| e.to_string())?;
        let drained = self.core.drain_audio(&mut self.audio_scratch);
        for &sample in &self.audio_scratch[..drained] {
            if self.audio_tx.push(sample).is_err() {
                break;
            }
        }
        self.core
            .read_frame_rgba(&mut self.frame_rgba)
            .map_err(|e| e.to_string())?;
        Ok(self.frame_rgba.clone())
    }
}

struct EmulatorState {
    runtime: Mutex<Option<EmulatorRuntime>>,
}

impl EmulatorState {
    fn new() -> Self {
        Self {
            runtime: Mutex::new(None),
        }
    }
}

#[tauri::command]
fn runtime_status() -> &'static str {
    "ok"
}

#[tauri::command]
fn emulator_boot_homebrew(state: State<'_, EmulatorState>) -> Result<u32, String> {
    let runtime = EmulatorRuntime::boot_homebrew()?;
    let rate = runtime.core.sample_rate();
    let mut guard = state.runtime.lock().map_err(|e| e.to_string())?;
    *guard = Some(runtime);
    Ok(rate)
}

#[tauri::command]
fn emulator_step_frame(keys: u16, state: State<'_, EmulatorState>) -> Result<Response, String> {
    let mut guard = state.runtime.lock().map_err(|e| e.to_string())?;
    let runtime = guard
        .as_mut()
        .ok_or_else(|| "emulator not booted".to_string())?;
    let bytes = runtime.step_and_read_rgba(keys)?;
    Ok(Response::new(bytes))
}

#[tauri::command]
fn emulator_frame(state: State<'_, EmulatorState>) -> Result<Response, String> {
    let guard = state.runtime.lock().map_err(|e| e.to_string())?;
    let runtime = guard
        .as_ref()
        .ok_or_else(|| "emulator not booted".to_string())?;
    Ok(Response::new(runtime.frame_rgba.clone()))
}

#[allow(clippy::expect_used, clippy::disallowed_types)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(EmulatorState::new())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let store = persistence::store::ProjectStore::open(&data_dir)?;
            let events = runtime::events::EventBus::default();
            let writer = runtime::writer::ProjectWriter::spawn(store, events.clone())?;
            let mut registry = runtime::registry::CommandRegistry::new();
            let platform: Arc<dyn sdk::PlatformAdapter> =
                Arc::new(adapters::gba_platform::GbaPlatformAdapter::new());
            let catalog = runtime::entities::AdapterCatalog::new(vec![Arc::new(
                adapters::gen3_engine::Gen3Adapter::builtin_emerald()?,
            )]);
            runtime::registry::register_core_commands(&mut registry)?;
            runtime::project::register_project_commands_with_adapters(
                &mut registry,
                Arc::clone(&platform),
                catalog.clone(),
            )?;
            runtime::entities::register_entity_commands(
                &mut registry,
                Arc::clone(&platform),
                catalog.clone(),
            )?;
            runtime::patch::register_patch_commands(
                &mut registry,
                platform,
                catalog,
                data_dir.join("patches"),
            )?;
            let saves = persistence::battery_saves::BatterySaveStore::open(&data_dir)?;
            let emulator_service =
                Arc::new(emulator::service::EmulatorService::spawn(Arc::new(saves))?);
            runtime::emulator::register_emulator_commands(
                &mut registry,
                Arc::clone(&emulator_service),
            )?;
            app.manage(emulator_service);
            runtime::bridge::attach_event_bridge(app.handle().clone(), &events);
            let runtime_state = runtime::bridge::RuntimeState::new(
                Arc::new(registry),
                writer.clone(),
                events.clone(),
            );
            let mcp_handle = tauri::async_runtime::block_on(mcp::start_mcp_server(
                mcp::McpConfig::new(data_dir),
                Arc::clone(runtime_state.registry()),
                writer,
                events,
                runtime_state.capabilities_handle(),
            ))?;
            app.manage(runtime_state);
            app.manage(mcp_handle);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            runtime_status,
            emulator_boot_homebrew,
            emulator_step_frame,
            emulator_frame,
            runtime::bridge::command_list,
            runtime::bridge::command_invoke,
            runtime::emulator::emu_frame,
            mcp::connection::mcp_connection,
            mcp::connection::mcp_session_token,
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
        if let Err(e) = emu.flush_battery_save() {
            eprintln!("{e}");
        }
    }
    if let Some(mcp_handle) = app.try_state::<mcp::McpServerHandle>() {
        mcp_handle.shutdown_now();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use tauri::test::{mock_builder, mock_context, noop_assets};
    use tauri::{Manager, RunEvent, WebviewWindowBuilder};

    use super::{on_run_event, runtime_status, EmulatorRuntime};
    use crate::emulator::service::{EmulatorService, RomImage};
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

        fn read_work_ram(&mut self, address: u32, out: &mut [u8]) -> Result<(), EmulatorError> {
            Err(EmulatorError::InvalidAddress {
                address,
                len: out.len(),
            })
        }
    }

    #[test]
    fn quitting_the_app_writes_the_battery_save() {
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

        let app = mock_builder()
            .manage(Arc::new(service))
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
    fn emulator_runtime_produces_binary_rgba_frames_and_reacts_to_key_a() {
        let mut rt = EmulatorRuntime::boot_homebrew().expect("boot homebrew");
        let mut frame = Vec::new();
        for _ in 0..10 {
            frame = rt.step_and_read_rgba(0).expect("step frame");
        }
        assert_eq!(frame.len(), FRAME_RGBA_BYTES);
        let center = (80 * 240 + 120) * 4;
        assert_eq!(&frame[center..center + 4], &[255, 0, 0, 255]);

        for _ in 0..15 {
            frame = rt.step_and_read_rgba(GBA_KEY_A).expect("step with KEY_A");
        }
        assert_eq!(&frame[center..center + 4], &[0, 255, 0, 255]);
    }
}
