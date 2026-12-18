use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use rtrb::Producer;
use serde::Serialize;

use crate::emulator::audio::AudioOutput;
use crate::emulator::core::{CoreState, EmulatorCore, EmulatorError, FRAME_RGBA_BYTES};
use crate::emulator::mgba_ffi::MgbaCore;

pub const MAX_STEP_FRAMES: u32 = 600;
pub const MAX_WRAM_READ_BYTES: usize = 4096;
pub const SAVE_STATE_SLOTS: u8 = 10;
pub const KEY_MASK: u16 = 0x03FF;

const AUDIO_RATE: u32 = 44_100;
// 280,896 cycles per frame at 16.78 MHz (59.73 fps).
const FRAME_PERIOD: Duration = Duration::from_nanos(16_742_706);
const MAX_LAG: Duration = Duration::from_millis(100);

/// The exact ROM bytes and core build a save state is valid for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StateTag {
    pub artifact_sha256: String,
    pub core_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceError {
    NotLoaded,
    InvalidRequest(String),
    SlotEmpty(u8),
    StateIncompatible { saved: StateTag, loaded: StateTag },
    Core(EmulatorError),
}

impl ServiceError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotLoaded => "EMULATOR_NOT_LOADED",
            Self::InvalidRequest(_) => "INVALID_PARAMS",
            Self::SlotEmpty(_) => "NOT_FOUND",
            Self::StateIncompatible { .. } => "STATE_INCOMPATIBLE",
            Self::Core(_) => "EMULATOR_FAILED",
        }
    }
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotLoaded => f.write_str("no ROM loaded; run emu_reload_latest first"),
            Self::InvalidRequest(m) => write!(f, "invalid emulator request: {m}"),
            Self::SlotEmpty(slot) => write!(f, "save-state slot {slot} is empty"),
            Self::StateIncompatible { saved, loaded } => write!(
                f,
                "save state needs ROM {} on {}, but ROM {} on {} is loaded",
                saved.artifact_sha256,
                saved.core_version,
                loaded.artifact_sha256,
                loaded.core_version
            ),
            Self::Core(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ServiceError {}
impl From<EmulatorError> for ServiceError {
    fn from(err: EmulatorError) -> Self {
        Self::Core(err)
    }
}

/// A verified project revision ready to boot.
#[derive(Debug, Clone)]
pub struct RomImage {
    pub project_id: String,
    pub rev: i64,
    pub artifact_sha256: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EmulatorStatus {
    pub project_id: Option<String>,
    pub loaded_rev: Option<i64>,
    pub loaded_artifact_sha256: Option<String>,
    pub core_version: Option<String>,
    pub frame: u64,
    pub paused: bool,
    pub speed: u8,
    pub keys: u16,
}

struct Loaded {
    core: Box<dyn EmulatorCore>,
    project_id: String,
    rev: i64,
    tag: StateTag,
    frame: u64,
    frame_rgba: Vec<u8>,
}

struct SaveState {
    tag: StateTag,
    core: CoreState,
    frame: u64,
    frame_rgba: Vec<u8>,
}

struct Audio {
    tx: Producer<i16>,
    sample_rate: u32,
    scratch: Vec<i16>,
    _output: Option<AudioOutput>,
}

impl Audio {
    fn start() -> Self {
        let (tx, output) = AudioOutput::try_start(AUDIO_RATE);
        Self {
            tx,
            sample_rate: output.as_ref().map_or(AUDIO_RATE, AudioOutput::sample_rate),
            scratch: vec![0; 4096],
            _output: output,
        }
    }

    fn play(&mut self, core: &mut dyn EmulatorCore) {
        // High device rates produce more than one scratch buffer per frame.
        loop {
            let drained = core.drain_audio(&mut self.scratch);
            if drained == 0 {
                return;
            }
            let samples = self.scratch.get(..drained).unwrap_or_default();
            for pair in samples.as_chunks::<2>().0 {
                // Drop whole stereo pairs when full; dropping one sample would swap the channels.
                if self.tx.slots() < 2 {
                    break;
                }
                for &sample in pair {
                    let _ = self.tx.push(sample);
                }
            }
        }
    }
}

struct Session {
    loaded: Option<Loaded>,
    audio: Option<Audio>,
    slots: BTreeMap<u8, SaveState>,
    paused: bool,
    speed: u8,
    keys: u16,
    shutdown: bool,
}

impl Session {
    fn loaded(&mut self) -> Result<&mut Loaded, ServiceError> {
        self.loaded.as_mut().ok_or(ServiceError::NotLoaded)
    }

    fn step(&mut self) -> Result<(), ServiceError> {
        let loaded = self.loaded.as_mut().ok_or(ServiceError::NotLoaded)?;
        loaded.core.set_keys(self.keys);
        loaded.core.step_frame()?;
        loaded.core.read_frame_rgba(&mut loaded.frame_rgba)?;
        loaded.frame = loaded.frame.saturating_add(1);
        if let Some(audio) = self.audio.as_mut() {
            audio.play(loaded.core.as_mut());
        }
        Ok(())
    }

    fn status(&self) -> EmulatorStatus {
        let loaded = self.loaded.as_ref();
        EmulatorStatus {
            project_id: loaded.map(|l| l.project_id.clone()),
            loaded_rev: loaded.map(|l| l.rev),
            loaded_artifact_sha256: loaded.map(|l| l.tag.artifact_sha256.clone()),
            core_version: loaded.map(|l| l.tag.core_version.clone()),
            frame: loaded.map_or(0, |l| l.frame),
            paused: self.paused,
            speed: self.speed,
            keys: self.keys,
        }
    }
}

struct Shared {
    session: Mutex<Session>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Session> {
        self.session.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The single interactive emulator session; a worker thread runs it in real time unless paused.
pub struct EmulatorService {
    shared: Arc<Shared>,
}

impl EmulatorService {
    pub fn spawn() -> io::Result<Self> {
        let shared = Arc::new(Shared {
            session: Mutex::new(Session {
                loaded: None,
                audio: None,
                slots: BTreeMap::new(),
                paused: false,
                speed: 1,
                keys: 0,
                shutdown: false,
            }),
            wake: Condvar::new(),
        });
        let worker = Arc::clone(&shared);
        thread::Builder::new()
            .name("cartridge-emulator".into())
            .spawn(move || run_worker(&worker))?;
        Ok(Self { shared })
    }

    /// Boots `image` in a fresh core, so a rejected ROM leaves the running session untouched.
    pub fn load(&self, image: RomImage) -> Result<EmulatorStatus, ServiceError> {
        let mut guard = self.shared.lock();
        let session = &mut *guard;
        // Concurrent reloads can arrive out of order; revisions only move forward.
        let newer_loaded = session
            .loaded
            .as_ref()
            .is_some_and(|l| l.project_id == image.project_id && l.rev > image.rev);
        if newer_loaded {
            return Ok(session.status());
        }
        let audio = session.audio.get_or_insert_with(Audio::start);
        let mut core = MgbaCore::new(audio.sample_rate)?;
        core.load_rom(&image.bytes)?;
        // Edits invalidate save states, so the in-game save is the way back to the same spot.
        let save = session
            .loaded
            .as_mut()
            .filter(|old| old.project_id == image.project_id)
            .and_then(|old| old.core.battery_save());
        if let Some(save) = save {
            core.load_battery_save(&save)?;
        }
        session.loaded = Some(Loaded {
            tag: StateTag {
                artifact_sha256: image.artifact_sha256,
                core_version: core.core_version(),
            },
            core: Box::new(core),
            project_id: image.project_id,
            rev: image.rev,
            frame: 0,
            frame_rgba: vec![0; FRAME_RGBA_BYTES],
        });
        self.shared.wake.notify_one();
        Ok(session.status())
    }

    pub fn status(&self) -> EmulatorStatus {
        self.shared.lock().status()
    }

    pub fn set_paused(&self, paused: bool) -> EmulatorStatus {
        let mut session = self.shared.lock();
        session.paused = paused;
        self.shared.wake.notify_one();
        session.status()
    }

    pub fn set_speed(&self, speed: u8) -> Result<EmulatorStatus, ServiceError> {
        if !matches!(speed, 1 | 2 | 4) {
            return Err(ServiceError::InvalidRequest(
                "speed must be 1, 2, or 4".into(),
            ));
        }
        let mut session = self.shared.lock();
        session.speed = speed;
        Ok(session.status())
    }

    pub fn set_keys(&self, keys: u16) -> Result<EmulatorStatus, ServiceError> {
        if keys & !KEY_MASK != 0 {
            return Err(ServiceError::InvalidRequest(format!(
                "keys must fit mask {KEY_MASK}"
            )));
        }
        let mut session = self.shared.lock();
        session.keys = keys;
        Ok(session.status())
    }

    /// Pauses, then advances exactly `frames` frames.
    pub fn step_frames(&self, frames: u32) -> Result<EmulatorStatus, ServiceError> {
        if !(1..=MAX_STEP_FRAMES).contains(&frames) {
            return Err(ServiceError::InvalidRequest(format!(
                "frames must be in 1..={MAX_STEP_FRAMES}"
            )));
        }
        let mut session = self.shared.lock();
        session.loaded()?;
        session.paused = true;
        for _ in 0..frames {
            session.step()?;
        }
        Ok(session.status())
    }

    /// Latest raw 240x160 RGBA frame with the status it was drawn under.
    pub fn frame(&self) -> Result<(EmulatorStatus, Vec<u8>), ServiceError> {
        let mut session = self.shared.lock();
        let frame = session.loaded()?.frame_rgba.clone();
        Ok((session.status(), frame))
    }

    pub fn read_wram(&self, address: u32, len: usize) -> Result<Vec<u8>, ServiceError> {
        if !(1..=MAX_WRAM_READ_BYTES).contains(&len) {
            return Err(ServiceError::InvalidRequest(format!(
                "len must be in 1..={MAX_WRAM_READ_BYTES}"
            )));
        }
        let mut out = vec![0; len];
        let mut session = self.shared.lock();
        match session.loaded()?.core.read_work_ram(address, &mut out) {
            Ok(()) => Ok(out),
            Err(e @ EmulatorError::InvalidAddress { .. }) => {
                Err(ServiceError::InvalidRequest(e.to_string()))
            }
            Err(e) => Err(e.into()),
        }
    }

    pub fn save_state(&self, slot: u8) -> Result<StateTag, ServiceError> {
        check_slot(slot)?;
        let mut session = self.shared.lock();
        let loaded = session.loaded()?;
        let state = SaveState {
            tag: loaded.tag.clone(),
            core: loaded.core.save_state()?,
            frame: loaded.frame,
            frame_rgba: loaded.frame_rgba.clone(),
        };
        let tag = state.tag.clone();
        session.slots.insert(slot, state);
        Ok(tag)
    }

    pub fn load_state(&self, slot: u8) -> Result<EmulatorStatus, ServiceError> {
        check_slot(slot)?;
        let mut guard = self.shared.lock();
        let session = &mut *guard;
        let loaded = session.loaded.as_mut().ok_or(ServiceError::NotLoaded)?;
        let state = session
            .slots
            .get(&slot)
            .ok_or(ServiceError::SlotEmpty(slot))?;
        if state.tag != loaded.tag {
            return Err(ServiceError::StateIncompatible {
                saved: state.tag.clone(),
                loaded: loaded.tag.clone(),
            });
        }
        loaded.core.load_state(&state.core)?;
        loaded.frame = state.frame;
        loaded.frame_rgba.clone_from(&state.frame_rgba);
        Ok(session.status())
    }
}

impl Drop for EmulatorService {
    fn drop(&mut self) {
        self.shared.lock().shutdown = true;
        self.shared.wake.notify_one();
    }
}

fn check_slot(slot: u8) -> Result<(), ServiceError> {
    if slot < SAVE_STATE_SLOTS {
        return Ok(());
    }
    Err(ServiceError::InvalidRequest(format!(
        "slot must be below {SAVE_STATE_SLOTS}"
    )))
}

fn run_worker(shared: &Shared) {
    let mut deadline = Instant::now();
    loop {
        let mut session = shared.lock();
        while !session.shutdown && (session.paused || session.loaded.is_none()) {
            session = shared.wake.wait(session).unwrap_or_else(|e| e.into_inner());
            deadline = Instant::now();
        }
        if session.shutdown {
            return;
        }
        for _ in 0..session.speed {
            if session.step().is_err() {
                session.paused = true;
                break;
            }
        }
        drop(session);

        deadline += FRAME_PERIOD;
        let now = Instant::now();
        if now.saturating_duration_since(deadline) > MAX_LAG {
            // After a stall (sleep, debugger), resume at normal speed instead of fast-forwarding.
            deadline = now;
        }
        thread::sleep(deadline.saturating_duration_since(now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emulator::core::GBA_KEY_A;
    use crate::emulator::test_rom::{build_battery_rom, EWRAM, SAVED_BYTE, UNUSED_OFFSET};
    use crate::homebrew_fixture::{build_homebrew_rom, rom_sha256_hex};

    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];

    fn image(project_id: &str, rev: i64, bytes: Vec<u8>) -> RomImage {
        RomImage {
            project_id: project_id.into(),
            rev,
            artifact_sha256: rom_sha256_hex(&bytes),
            bytes,
        }
    }

    fn edited(mut rom: Vec<u8>) -> Vec<u8> {
        rom.resize(512, 0);
        rom[UNUSED_OFFSET] ^= 1;
        rom
    }

    fn paused_service(image: RomImage) -> EmulatorService {
        let service = EmulatorService::spawn().expect("spawn service");
        service.set_paused(true);
        service.load(image).expect("load ROM");
        service
    }

    fn center_pixel(service: &EmulatorService) -> [u8; 4] {
        let (_, frame) = service.frame().expect("frame");
        let center = (80 * 240 + 120) * 4;
        frame[center..center + 4].try_into().expect("pixel")
    }

    fn wait_for(service: &EmulatorService, done: impl Fn(&EmulatorStatus) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(&service.status()) {
            assert!(
                Instant::now() < deadline,
                "timed out: {:?}",
                service.status()
            );
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn reload_keeps_the_battery_save_within_a_project_only() {
        let rom = build_battery_rom(b"CHB0");
        let service = paused_service(image("p1", 0, rom.clone()));
        service.set_keys(GBA_KEY_A).expect("hold A");
        service.step_frames(5).expect("write battery save");
        service.set_keys(0).expect("release");

        // Two reloads: the second must not depend on the game having touched the save again.
        for rev in 1..=2 {
            let status = service
                .load(image("p1", rev, edited(rom.clone())))
                .expect("reload edited ROM");
            assert_eq!((status.loaded_rev, status.frame), (Some(rev), 0));
        }
        // A slower concurrent reload must not replace the newer revision.
        let late = service.load(image("p1", 1, rom.clone())).expect("late");
        assert_eq!(late.loaded_rev, Some(2));
        service.step_frames(2).expect("boot");
        assert_eq!(service.read_wram(EWRAM, 1), Ok(vec![SAVED_BYTE]));

        service.load(image("p2", 0, rom)).expect("other project");
        service.step_frames(2).expect("boot");
        assert_eq!(service.read_wram(EWRAM, 1), Ok(vec![0xFF]));
    }

    #[test]
    fn rejected_rom_leaves_the_running_session_untouched() {
        let service = paused_service(image("p1", 0, build_homebrew_rom()));
        let before = service.step_frames(5).expect("step");
        let err = service.load(image("p1", 1, vec![0xAA; 512]));
        assert!(matches!(err, Err(ServiceError::Core(_))), "{err:?}");
        assert_eq!(service.status(), before);
        service.step_frames(1).expect("old ROM still runs");
    }

    #[test]
    fn save_states_restore_only_on_the_same_rom_and_core() {
        let rom = build_homebrew_rom();
        let service = paused_service(image("p1", 0, rom.clone()));
        assert_eq!(service.load_state(3), Err(ServiceError::SlotEmpty(3)));
        service.step_frames(10).expect("draw red");
        let tag = service.save_state(3).expect("save");
        service.set_keys(GBA_KEY_A).expect("hold A");
        service.step_frames(15).expect("draw green");
        assert_eq!(center_pixel(&service), GREEN);

        // The saved picture returns at once, without stepping a paused session.
        assert_eq!(service.load_state(3).expect("load").frame, 10);
        assert_eq!(center_pixel(&service), RED);

        let before = service
            .load(image("p1", 1, edited(rom.clone())))
            .expect("reload edited ROM");
        let err = service.load_state(3).expect_err("edited ROM");
        assert_eq!(err.code(), "STATE_INCOMPATIBLE");
        assert_eq!(service.status(), before);

        // Reverting the edit restores the exact bytes, so the state is valid again.
        service.load(image("p1", 2, rom)).expect("revert");
        service.load_state(3).expect("same bytes");

        let mut session = service.shared.lock();
        let slot = session.slots.get_mut(&3).expect("slot");
        assert_eq!(slot.tag, tag);
        slot.tag.core_version = "libmgba other".into();
        drop(session);
        let err = service.load_state(3).expect_err("other core");
        assert_eq!(err.code(), "STATE_INCOMPATIBLE");
    }

    #[test]
    fn playback_keeps_every_sample_at_high_device_rates() {
        let (tx, rx) = rtrb::RingBuffer::new(AUDIO_RATE as usize);
        let mut audio = Audio {
            tx,
            sample_rate: 192_000,
            scratch: vec![0; 4096],
            _output: None,
        };
        let mut core = MgbaCore::new(audio.sample_rate).expect("core");
        core.load_rom(&build_homebrew_rom()).expect("load ROM");
        // The first frame after boot is partial, so measure the second.
        core.step_frame().expect("step");
        audio.play(&mut core);
        let before = rx.slots();
        core.step_frame().expect("step");
        audio.play(&mut core);
        // 192,000 Hz / 59.73 fps is about 3,214 stereo pairs per frame.
        let pairs = (rx.slots() - before) / 2;
        assert!((3_180..=3_250).contains(&pairs), "{pairs} pairs");
    }

    #[test]
    fn worker_runs_in_real_time_until_paused() {
        let service = EmulatorService::spawn().expect("spawn service");
        service
            .load(image("p1", 0, build_homebrew_rom()))
            .expect("load");
        wait_for(&service, |s| s.frame >= 5);
        let paused = service.set_paused(true);
        thread::sleep(FRAME_PERIOD * 4);
        assert_eq!(service.status(), paused);
        service.set_paused(false);
        wait_for(&service, |s| s.frame > paused.frame);
        // Stepping takes over from the clock.
        let stepped = service.step_frames(3).expect("step");
        thread::sleep(FRAME_PERIOD * 4);
        assert_eq!(service.status(), stepped);
        assert!(stepped.paused);
    }

    #[test]
    fn out_of_range_requests_are_rejected() {
        let service = EmulatorService::spawn().expect("spawn service");
        assert_eq!(service.step_frames(1), Err(ServiceError::NotLoaded));
        service.set_paused(true);
        service
            .load(image("p1", 0, build_homebrew_rom()))
            .expect("load");
        let codes = [
            service.step_frames(0).map(|_| ()),
            service.step_frames(MAX_STEP_FRAMES + 1).map(|_| ()),
            service.set_keys(KEY_MASK + 1).map(|_| ()),
            service.set_speed(3).map(|_| ()),
            service.save_state(SAVE_STATE_SLOTS).map(|_| ()),
            service.read_wram(EWRAM, 0).map(|_| ()),
            service
                .read_wram(EWRAM, MAX_WRAM_READ_BYTES + 1)
                .map(|_| ()),
            service.read_wram(0x0400_0000, 2).map(|_| ()),
        ]
        .map(|r| r.map_err(|e| e.code()));
        assert_eq!(codes, [Err("INVALID_PARAMS"); 8]);
    }
}
