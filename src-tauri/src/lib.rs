pub mod adapters;
pub mod emulator;
#[path = "../../fixtures/homebrew/mod.rs"]
pub mod homebrew_fixture;
pub mod persistence;

use std::sync::Mutex;

use emulator::audio::AudioOutput;
use emulator::{EmulatorCore, MgbaCore, FRAME_RGBA_BYTES};
use rtrb::Producer;
use tauri::ipc::Response;
use tauri::State;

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

pub fn run() {
    tauri::Builder::default()
        .manage(EmulatorState::new())
        .invoke_handler(tauri::generate_handler![
            runtime_status,
            emulator_boot_homebrew,
            emulator_step_frame,
            emulator_frame,
        ])
        .run(tauri::generate_context!())
        .expect("error while running cartridge application");
}

#[cfg(test)]
mod tests {
    use super::{runtime_status, EmulatorRuntime};
    use crate::emulator::{FRAME_RGBA_BYTES, GBA_KEY_A};

    #[test]
    fn runtime_status_reports_ok() {
        assert_eq!(runtime_status(), "ok");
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
