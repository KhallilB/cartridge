use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use rtrb::Producer;
use serde::{Deserialize, Serialize};

use crate::emulator::audio::AudioOutput;
use crate::emulator::core::{CoreState, EmulatorCore, EmulatorError, FRAME_RGBA_BYTES};
use crate::emulator::mgba_ffi::MgbaCore;
use crate::persistence::battery_saves::StoredSave;
use crate::persistence::blobs::sha256_hex;
use crate::persistence::store::{PersistenceError, StoreResult};

pub const MAX_STEP_FRAMES: u32 = 600;
pub const MAX_SCRIPT_STEPS: usize = 256;
pub const MAX_SCRIPT_FRAMES: u32 = 3600;
pub const MAX_SCRIPT_WRAM_PROBES: usize = 32;
pub const MAX_SCRIPT_WRAM_BYTES: usize = 16 * 1024;
pub const MAX_SCRIPT_TIMEOUT_MS: u64 = 30_000;
pub const DEFAULT_SCRIPT_TIMEOUT_MS: u64 = 10_000;
pub const MAX_WRAM_READ_BYTES: usize = 4096;
pub const SAVE_STATE_SLOTS: u8 = 10;
pub const KEY_MASK: u16 = 0x03FF;

const AUDIO_RATE: u32 = 44_100;
// 280,896 cycles per frame at 16.78 MHz (59.73 fps).
const FRAME_PERIOD: Duration = Duration::from_nanos(16_742_706);
const MAX_LAG: Duration = Duration::from_millis(100);
const SAVE_INTERVAL: Duration = Duration::from_secs(2);

/// Battery saves on disk. The runtime implements this, so the emulator does no file I/O itself.
pub trait SaveStore: Send + Sync {
    fn read(&self, project_id: &str) -> StoreResult<StoredSave>;
    fn write(&self, project_id: &str, save: &[u8]) -> StoreResult<()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveProblem {
    DamagedFileSetAside,
    WriteFailed,
}

/// The exact ROM bytes and core build a save state is valid for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StateTag {
    pub artifact_sha256: String,
    pub core_version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputOwner {
    Human,
    Agent,
}

impl InputOwner {
    fn from_raw(raw: u8) -> Self {
        if raw == 1 {
            Self::Agent
        } else {
            Self::Human
        }
    }

    fn as_raw(self) -> u8 {
        match self {
            Self::Human => 0,
            Self::Agent => 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceError {
    NotLoaded,
    InvalidRequest(String),
    SlotEmpty(u8),
    StateIncompatible { saved: StateTag, loaded: StateTag },
    TakeoverActive,
    HumanTakeover,
    ScriptCancelled,
    ScriptTimeout { frames_executed: u32, max_ms: u64 },
    Core(EmulatorError),
    BatterySave(PersistenceError),
}

impl ServiceError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotLoaded => "EMULATOR_NOT_LOADED",
            Self::InvalidRequest(_) => "INVALID_PARAMS",
            Self::SlotEmpty(_) => "NOT_FOUND",
            Self::StateIncompatible { .. } => "STATE_INCOMPATIBLE",
            Self::TakeoverActive => "TAKEOVER_ACTIVE",
            Self::HumanTakeover => "HUMAN_TAKEOVER",
            Self::ScriptCancelled => "SCRIPT_CANCELLED",
            Self::ScriptTimeout { .. } => "SCRIPT_TIMEOUT",
            Self::Core(_) => "EMULATOR_FAILED",
            Self::BatterySave(_) => "BATTERY_SAVE_FAILED",
        }
    }
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotLoaded => f.write_str("no game is loaded; run emu_reload_latest first"),
            Self::InvalidRequest(m) => write!(f, "invalid emulator request: {m}"),
            Self::SlotEmpty(slot) => write!(f, "save-state slot {slot} is empty"),
            Self::StateIncompatible { .. } => {
                f.write_str("that moment was saved in another game, or another version of this one, and only loads there")
            }
            Self::TakeoverActive => f.write_str("the player took over; the script stopped"),
            Self::HumanTakeover => {
                f.write_str("human owns the emulator controls; agent input rejected")
            }
            Self::ScriptCancelled => f.write_str("the agent's call was cancelled"),
            Self::ScriptTimeout {
                frames_executed,
                max_ms,
            } => write!(
                f,
                "script timed out after {frames_executed} frames (limit {max_ms} ms)"
            ),
            Self::Core(e) => write!(f, "{e}"),
            Self::BatterySave(e) => write!(f, "battery save could not be read or written: {e}"),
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
    pub input_owner: InputOwner,
    pub save_problem: Option<SaveProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptStep {
    pub keys: u16,
    pub frames: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WramProbe {
    pub addr: u32,
    pub len: usize,
    #[serde(default)]
    pub expected_hex: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptRequest {
    pub steps: Vec<ScriptStep>,
    #[serde(default)]
    pub wram_probes: Vec<WramProbe>,
    #[serde(default)]
    pub expected_frame_sha256: Option<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WramProbeResult {
    pub addr: u32,
    pub len: usize,
    pub observed_hex: String,
    pub expected_hex: Option<String>,
    pub passed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FrameAssertionResult {
    pub observed_sha256: String,
    pub expected_sha256: String,
    pub passed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScriptResult {
    pub passed: bool,
    pub frames_executed: u32,
    pub final_frame: u64,
    pub frame_sha256: String,
    pub frame_assertion: Option<FrameAssertionResult>,
    pub wram_results: Vec<WramProbeResult>,
}

struct Loaded {
    core: Box<dyn EmulatorCore>,
    project_id: String,
    rev: i64,
    tag: StateTag,
    frame: u64,
    frame_rgba: Vec<u8>,
}

impl Loaded {
    fn capture(&mut self) -> Result<SaveState, ServiceError> {
        Ok(SaveState {
            tag: self.tag.clone(),
            core: self.core.save_state()?,
            frame: self.frame,
            frame_rgba: self.frame_rgba.clone(),
        })
    }
}

struct SaveState {
    tag: StateTag,
    core: CoreState,
    frame: u64,
    frame_rgba: Vec<u8>,
}

struct BeforeScript {
    state: SaveState,
    battery_save: Option<Vec<u8>>,
    keys: u16,
}

struct ScriptLimits<'a> {
    takeovers: &'a AtomicUsize,
    cancel: &'a AtomicBool,
    deadline: Instant,
    timeout_ms: u64,
}

impl ScriptLimits<'_> {
    fn check(&self, frames_executed: u32) -> Result<(), ServiceError> {
        if self.takeovers.load(Ordering::Acquire) > 0 {
            return Err(ServiceError::TakeoverActive);
        }
        if self.cancel.load(Ordering::Relaxed) {
            return Err(ServiceError::ScriptCancelled);
        }
        if Instant::now() >= self.deadline {
            return Err(ServiceError::ScriptTimeout {
                frames_executed,
                max_ms: self.timeout_ms,
            });
        }
        Ok(())
    }
}

/// Scripts stay stopped while this is held.
#[must_use]
pub struct Takeover(Arc<Shared>);

impl Drop for Takeover {
    fn drop(&mut self) {
        self.0.takeovers.fetch_sub(1, Ordering::AcqRel);
    }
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

    /// Drains unheard samples, or the next audible frame would play them.
    fn discard(&mut self, core: &mut dyn EmulatorCore) {
        while core.drain_audio(&mut self.scratch) > 0 {}
    }
}

struct Session {
    loaded: Option<Loaded>,
    audio: Option<Audio>,
    slots: BTreeMap<u8, SaveState>,
    paused: bool,
    speed: u8,
    keys: u16,
    save_damaged: bool,
    save_write_failed: bool,
    shutdown: bool,
}

impl Session {
    fn loaded(&mut self) -> Result<&mut Loaded, ServiceError> {
        self.loaded.as_mut().ok_or(ServiceError::NotLoaded)
    }

    /// `None` only with no detected chip and no installed save, so a missing save never replaces
    /// a stored one.
    fn battery_save(&mut self) -> Option<ProjectSave> {
        let loaded = self.loaded.as_mut()?;
        Some(ProjectSave {
            bytes: loaded.core.battery_save()?,
            project_id: loaded.project_id.clone(),
        })
    }

    /// Only the real-time worker at normal speed is `audible`.
    fn step(&mut self, audible: bool) -> Result<(), ServiceError> {
        let loaded = self.loaded.as_mut().ok_or(ServiceError::NotLoaded)?;
        loaded.core.set_keys(self.keys);
        loaded.core.step_frame()?;
        loaded.core.read_frame_rgba(&mut loaded.frame_rgba)?;
        loaded.frame = loaded.frame.saturating_add(1);
        if let Some(audio) = self.audio.as_mut() {
            if audible {
                audio.play(loaded.core.as_mut());
            } else {
                audio.discard(loaded.core.as_mut());
            }
        }
        Ok(())
    }

    fn before_script(&mut self) -> Result<BeforeScript, ServiceError> {
        let keys = self.keys;
        let loaded = self.loaded()?;
        Ok(BeforeScript {
            state: loaded.capture()?,
            battery_save: loaded.core.battery_save(),
            keys,
        })
    }

    fn rewind(&mut self, before: BeforeScript) -> Result<(), ServiceError> {
        self.keys = before.keys;
        let loaded = self.loaded()?;
        let save = before.battery_save.as_deref();
        if let Err(err) = loaded.core.rewind(&before.state.core, save) {
            // Unload, or the script's save would replace the player's on disk.
            self.loaded = None;
            return Err(err.into());
        }
        loaded.frame = before.state.frame;
        loaded.frame_rgba = before.state.frame_rgba;
        Ok(())
    }

    fn run_script(
        &mut self,
        req: ScriptRequest,
        limits: &ScriptLimits<'_>,
    ) -> Result<ScriptResult, ServiceError> {
        let mut frames_executed: u32 = 0;
        for step in &req.steps {
            self.keys = step.keys;
            for _ in 0..step.frames {
                limits.check(frames_executed)?;
                self.step(false)?;
                frames_executed = frames_executed.saturating_add(1);
            }
        }

        let loaded = self.loaded()?;
        let frame_sha256 = sha256_hex(&loaded.frame_rgba);
        let frame_assertion = req.expected_frame_sha256.map(|expected| {
            let expected_sha256 = expected.to_ascii_lowercase();
            let passed = frame_sha256 == expected_sha256;
            FrameAssertionResult {
                observed_sha256: frame_sha256.clone(),
                expected_sha256,
                passed,
            }
        });

        let mut wram_results = Vec::with_capacity(req.wram_probes.len());
        for probe in req.wram_probes {
            limits.check(frames_executed)?;
            let mut buf = vec![0u8; probe.len];
            loaded.core.read_work_ram(probe.addr, &mut buf)?;
            let observed_hex = hex_lower(&buf);
            let expected_hex = probe.expected_hex.map(|h| h.to_ascii_lowercase());
            let passed = expected_hex.as_deref().is_none_or(|e| e == observed_hex);
            wram_results.push(WramProbeResult {
                addr: probe.addr,
                len: probe.len,
                observed_hex,
                expected_hex,
                passed,
            });
        }

        let passed = frame_assertion.as_ref().is_none_or(|a| a.passed)
            && wram_results.iter().all(|w| w.passed);
        Ok(ScriptResult {
            passed,
            frames_executed,
            final_frame: loaded.frame,
            frame_sha256,
            frame_assertion,
            wram_results,
        })
    }

    fn status(&self, input_owner: InputOwner) -> EmulatorStatus {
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
            input_owner,
            save_problem: if self.save_write_failed {
                Some(SaveProblem::WriteFailed)
            } else {
                self.save_damaged
                    .then_some(SaveProblem::DamagedFileSetAside)
            },
        }
    }
}

#[derive(PartialEq, Eq)]
struct ProjectSave {
    project_id: String,
    bytes: Vec<u8>,
}

struct Shared {
    session: Mutex<Session>,
    wake: Condvar,
    stop_saving: Condvar,
    saves: Arc<dyn SaveStore>,
    /// Live [`Takeover`] guards. Outside `session`, which a running script keeps locked.
    takeovers: AtomicUsize,
    /// Persistent single-owner input lease (0 = Human, 1 = Agent). Outside `session` for instant revoke.
    lease_owner: AtomicU8,
    /// What the disk holds for the loaded project. Lock it before `session`, and hold it while
    /// writing so an older copy never lands last.
    on_disk: Mutex<Option<ProjectSave>>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Session> {
        self.session.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock_on_disk(&self) -> MutexGuard<'_, Option<ProjectSave>> {
        self.on_disk.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn write_if_changed(
        &self,
        on_disk: &mut Option<ProjectSave>,
        save: ProjectSave,
    ) -> Result<(), ServiceError> {
        if on_disk.as_ref() != Some(&save) {
            self.saves
                .write(&save.project_id, &save.bytes)
                .map_err(ServiceError::BatterySave)?;
            *on_disk = Some(save);
        }
        Ok(())
    }

    fn flush_battery_save(&self) -> Result<(), ServiceError> {
        let mut on_disk = self.lock_on_disk();
        let Some(save) = self.lock().battery_save() else {
            return Ok(());
        };
        // The session is unlocked here, so a slow disk never stalls frames or audio.
        let result = self.write_if_changed(&mut on_disk, save);
        self.lock().save_write_failed = result.is_err();
        result
    }
}

/// The single interactive emulator session; a worker thread runs it in real time unless paused.
pub struct EmulatorService {
    shared: Arc<Shared>,
}

impl EmulatorService {
    pub fn spawn(saves: Arc<dyn SaveStore>) -> io::Result<Self> {
        Self::spawn_with_interval(saves, SAVE_INTERVAL)
    }

    pub(crate) fn spawn_with_interval(
        saves: Arc<dyn SaveStore>,
        save_interval: Duration,
    ) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            session: Mutex::new(Session {
                loaded: None,
                audio: None,
                slots: BTreeMap::new(),
                paused: false,
                speed: 1,
                keys: 0,
                save_damaged: false,
                save_write_failed: false,
                shutdown: false,
            }),
            wake: Condvar::new(),
            stop_saving: Condvar::new(),
            saves,
            takeovers: AtomicUsize::new(0),
            lease_owner: AtomicU8::new(InputOwner::Human.as_raw()),
            on_disk: Mutex::new(None),
        });
        // Built first so a failed spawn below still shuts the other thread down on drop.
        let service = Self { shared };
        let worker = Arc::clone(&service.shared);
        thread::Builder::new()
            .name("cartridge-emulator".into())
            .spawn(move || run_worker(&worker))?;
        let saver = Arc::clone(&service.shared);
        thread::Builder::new()
            .name("cartridge-battery-save".into())
            .spawn(move || run_saver(&saver, save_interval))?;
        Ok(service)
    }

    /// Boots `image` in a fresh core, so a rejected ROM or failed save I/O leaves the running
    /// session untouched.
    pub fn load(&self, image: RomImage) -> Result<EmulatorStatus, ServiceError> {
        let mut on_disk = self.shared.lock_on_disk();
        let mut guard = self.shared.lock();
        let session = &mut *guard;
        // Concurrent reloads can arrive out of order; revisions only move forward.
        let newer_loaded = session
            .loaded
            .as_ref()
            .is_some_and(|l| l.project_id == image.project_id && l.rev > image.rev);
        if newer_loaded {
            return Ok(session.status(self.input_owner()));
        }
        let audio = session.audio.get_or_insert_with(Audio::start);
        let mut core = MgbaCore::new(audio.sample_rate)?;
        core.load_rom(&image.bytes)?;
        // Edits invalidate save states, so the in-game save is the way back to the same spot.
        let running = session.battery_save();
        let same_project = session
            .loaded
            .as_ref()
            .is_some_and(|l| l.project_id == image.project_id);
        if same_project {
            if let Some(save) = running {
                core.load_battery_save(&save.bytes)?;
            }
        } else {
            if let Some(save) = running {
                self.shared.write_if_changed(&mut on_disk, save)?;
            }
            let stored = self
                .shared
                .saves
                .read(&image.project_id)
                .map_err(ServiceError::BatterySave)?;
            if let StoredSave::Found(bytes) = &stored {
                core.load_battery_save(bytes)?;
            }
            session.save_damaged = stored == StoredSave::Damaged;
            session.save_write_failed = false;
            *on_disk = match stored {
                StoredSave::Found(bytes) => Some(ProjectSave {
                    project_id: image.project_id.clone(),
                    bytes,
                }),
                StoredSave::Missing | StoredSave::Damaged => None,
            };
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
        Ok(session.status(self.input_owner()))
    }

    /// Writes the running game's battery save to disk if it changed.
    pub fn flush_battery_save(&self) -> Result<(), ServiceError> {
        self.shared.flush_battery_save()
    }

    pub fn status(&self) -> EmulatorStatus {
        self.shared.lock().status(self.input_owner())
    }

    pub fn takeover_owner(&self) -> Option<&'static str> {
        (self.shared.takeovers.load(Ordering::Acquire) > 0).then_some("human")
    }

    pub fn input_owner(&self) -> InputOwner {
        InputOwner::from_raw(self.shared.lease_owner.load(Ordering::Acquire))
    }

    /// Hands over the input lease and returns the previous owner. Taking it back from the agent
    /// also stops its script and releases its held keys.
    pub fn set_input_owner(&self, owner: InputOwner) -> InputOwner {
        let prev = InputOwner::from_raw(
            self.shared
                .lease_owner
                .swap(owner.as_raw(), Ordering::AcqRel),
        );
        if prev == InputOwner::Agent && owner == InputOwner::Human {
            // A running script keeps the session locked, so stop it before waiting for the lock.
            let _takeover = self.take_over();
            self.shared.lock().keys = 0;
        }
        prev
    }

    pub fn agent_set_keys(&self, keys: u16) -> Result<EmulatorStatus, ServiceError> {
        if keys & !KEY_MASK != 0 {
            return Err(ServiceError::InvalidRequest(format!(
                "keys must fit mask {KEY_MASK}"
            )));
        }
        let mut session = self.shared.lock();
        if self.input_owner() != InputOwner::Agent {
            return Err(ServiceError::HumanTakeover);
        }
        session.keys = keys;
        Ok(session.status(self.input_owner()))
    }

    /// Takes the game back from any script. Scripts stop within a frame, and none start, until the
    /// returned guard drops.
    pub fn take_over(&self) -> Takeover {
        self.shared.takeovers.fetch_add(1, Ordering::AcqRel);
        Takeover(Arc::clone(&self.shared))
    }

    /// Plays inputs from the player's current spot, then puts the player's game, battery save and
    /// held buttons back however the script ended.
    pub fn run_script(
        &self,
        req: ScriptRequest,
        cancel: &AtomicBool,
    ) -> Result<ScriptResult, ServiceError> {
        let timeout_ms = validate_script(&req)?;
        let limits = ScriptLimits {
            takeovers: &self.shared.takeovers,
            cancel,
            deadline: Instant::now() + Duration::from_millis(timeout_ms),
            timeout_ms,
        };
        limits.check(0)?;
        let mut session = self.shared.lock();
        let before = session.before_script()?;
        let result = session.run_script(req, &limits);
        session.rewind(before)?;
        result
    }

    pub fn set_paused(&self, paused: bool) -> EmulatorStatus {
        let mut session = self.shared.lock();
        session.paused = paused;
        self.shared.wake.notify_one();
        session.status(self.input_owner())
    }

    pub fn set_speed(&self, speed: u8) -> Result<EmulatorStatus, ServiceError> {
        if !matches!(speed, 1 | 2 | 4) {
            return Err(ServiceError::InvalidRequest(
                "speed must be 1, 2, or 4".into(),
            ));
        }
        let mut session = self.shared.lock();
        session.speed = speed;
        Ok(session.status(self.input_owner()))
    }

    pub fn set_keys(&self, keys: u16) -> Result<EmulatorStatus, ServiceError> {
        if keys & !KEY_MASK != 0 {
            return Err(ServiceError::InvalidRequest(format!(
                "keys must fit mask {KEY_MASK}"
            )));
        }
        let mut session = self.shared.lock();
        session.keys = keys;
        Ok(session.status(self.input_owner()))
    }

    /// Pauses, then advances exactly `frames` frames.
    pub fn step_frames(&self, frames: u32) -> Result<EmulatorStatus, ServiceError> {
        self.step_as(InputOwner::Human, frames, &AtomicBool::new(false))
    }

    /// [`Self::step_frames`], ended by `cancel` and by the player owning the controls.
    pub fn agent_step_frames(
        &self,
        frames: u32,
        cancel: &AtomicBool,
    ) -> Result<EmulatorStatus, ServiceError> {
        self.step_as(InputOwner::Agent, frames, cancel)
    }

    fn step_as(
        &self,
        caller: InputOwner,
        frames: u32,
        cancel: &AtomicBool,
    ) -> Result<EmulatorStatus, ServiceError> {
        if !(1..=MAX_STEP_FRAMES).contains(&frames) {
            return Err(ServiceError::InvalidRequest(format!(
                "frames must be in 1..={MAX_STEP_FRAMES}"
            )));
        }
        let mut session = self.shared.lock();
        let check = || {
            if cancel.load(Ordering::Relaxed) {
                return Err(ServiceError::ScriptCancelled);
            }
            if caller == InputOwner::Agent && self.input_owner() != InputOwner::Agent {
                return Err(ServiceError::HumanTakeover);
            }
            Ok(())
        };
        check()?;
        session.loaded()?;
        session.paused = true;
        for _ in 0..frames {
            // The player may take over mid-step, and waits for this lock to do it.
            check()?;
            session.step(false)?;
        }
        Ok(session.status(self.input_owner()))
    }

    /// Latest raw 240x160 RGBA frame with the status it was drawn under.
    pub fn frame(&self) -> Result<(EmulatorStatus, Vec<u8>), ServiceError> {
        let mut session = self.shared.lock();
        let frame = session.loaded()?.frame_rgba.clone();
        Ok((session.status(self.input_owner()), frame))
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
        let state = session.loaded()?.capture()?;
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
        Ok(session.status(self.input_owner()))
    }
}

impl Drop for EmulatorService {
    fn drop(&mut self) {
        self.shared.lock().shutdown = true;
        self.shared.wake.notify_one();
        self.shared.stop_saving.notify_one();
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

fn validate_script(req: &ScriptRequest) -> Result<u64, ServiceError> {
    if req.steps.is_empty() || req.steps.len() > MAX_SCRIPT_STEPS {
        return Err(ServiceError::InvalidRequest(format!(
            "steps length must be in 1..={MAX_SCRIPT_STEPS}"
        )));
    }
    let mut total_frames: u32 = 0;
    for step in &req.steps {
        if step.keys & !KEY_MASK != 0 {
            return Err(ServiceError::InvalidRequest(format!(
                "keys must fit mask {KEY_MASK}"
            )));
        }
        if step.frames == 0 {
            return Err(ServiceError::InvalidRequest(
                "step frames must be >= 1".into(),
            ));
        }
        total_frames = total_frames
            .checked_add(step.frames)
            .filter(|&t| t <= MAX_SCRIPT_FRAMES)
            .ok_or_else(|| {
                ServiceError::InvalidRequest(format!(
                    "total script frames must be <= {MAX_SCRIPT_FRAMES}"
                ))
            })?;
    }
    let timeout_ms = req.timeout_ms.unwrap_or(DEFAULT_SCRIPT_TIMEOUT_MS);
    if !(1..=MAX_SCRIPT_TIMEOUT_MS).contains(&timeout_ms) {
        return Err(ServiceError::InvalidRequest(format!(
            "timeout_ms must be in 1..={MAX_SCRIPT_TIMEOUT_MS}"
        )));
    }
    if let Some(ref sha) = req.expected_frame_sha256 {
        if !is_hex(sha) || sha.len() != 64 {
            return Err(ServiceError::InvalidRequest(
                "expected_frame_sha256 must be 64 hex chars".into(),
            ));
        }
    }
    if req.wram_probes.len() > MAX_SCRIPT_WRAM_PROBES {
        return Err(ServiceError::InvalidRequest(format!(
            "wram_probes length must be <= {MAX_SCRIPT_WRAM_PROBES}"
        )));
    }
    let mut total_wram_bytes: usize = 0;
    for probe in &req.wram_probes {
        if !(1..=MAX_WRAM_READ_BYTES).contains(&probe.len)
            || !is_valid_wram_range(probe.addr, probe.len)
        {
            return Err(ServiceError::InvalidRequest(format!(
                "0x{:08X}+{} is outside GBA work RAM",
                probe.addr, probe.len
            )));
        }
        total_wram_bytes = total_wram_bytes
            .checked_add(probe.len)
            .filter(|&t| t <= MAX_SCRIPT_WRAM_BYTES)
            .ok_or_else(|| {
                ServiceError::InvalidRequest(format!(
                    "total wram_probes bytes must be <= {MAX_SCRIPT_WRAM_BYTES}"
                ))
            })?;
        if let Some(ref hex) = probe.expected_hex {
            if !is_hex(hex) || hex.len() != probe.len.saturating_mul(2) {
                return Err(ServiceError::InvalidRequest(format!(
                    "expected_hex must be {} hex chars",
                    probe.len.saturating_mul(2)
                )));
            }
        }
    }
    Ok(timeout_ms)
}

fn is_valid_wram_range(addr: u32, len: usize) -> bool {
    const EWRAM_START: u32 = 0x0200_0000;
    const EWRAM_END: u32 = 0x0204_0000;
    const IWRAM_START: u32 = 0x0300_0000;
    const IWRAM_END: u32 = 0x0300_8000;
    let Ok(len_u32) = u32::try_from(len) else {
        return false;
    };
    let Some(end) = addr.checked_add(len_u32) else {
        return false;
    };
    (addr >= EWRAM_START && end <= EWRAM_END) || (addr >= IWRAM_START && end <= IWRAM_END)
}

fn is_hex(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn hex_lower(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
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
        run_tick(&mut session);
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

/// One frame period of the game: `speed` frames.
fn run_tick(session: &mut Session) {
    let audible = session.speed == 1;
    for _ in 0..session.speed {
        if session.step(audible).is_err() {
            session.paused = true;
            break;
        }
    }
}

fn run_saver(shared: &Shared, interval: Duration) {
    loop {
        let (session, _) = shared
            .stop_saving
            .wait_timeout_while(shared.lock(), interval, |s| !s.shutdown)
            .unwrap_or_else(|e| e.into_inner());
        if session.shutdown {
            return;
        }
        drop(session);
        // A failure shows up as `save_problem`; the next pass retries.
        let _ = shared.flush_battery_save();
    }
}

#[cfg(test)]
#[path = "service_sound_tests.rs"]
mod sound_tests;

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::emulator::core::{GBA_KEY_A, GBA_KEY_B};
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

    const HOUR: Duration = Duration::from_secs(3600);

    #[derive(Default)]
    struct FakeSaves {
        files: Mutex<BTreeMap<String, Vec<u8>>>,
        broken: AtomicBool,
        damaged: AtomicBool,
    }

    impl FakeSaves {
        fn check(&self) -> StoreResult<()> {
            match self.broken.load(Ordering::SeqCst) {
                true => Err(PersistenceError::Io("disk unavailable".into())),
                false => Ok(()),
            }
        }

        fn set_broken(&self, broken: bool) {
            self.broken.store(broken, Ordering::SeqCst);
        }

        fn first_byte(&self, project_id: &str) -> Option<u8> {
            let files = self.files.lock().expect("files");
            files.get(project_id).map(|save| save[0])
        }
    }

    impl SaveStore for FakeSaves {
        fn read(&self, project_id: &str) -> StoreResult<StoredSave> {
            self.check()?;
            if self.damaged.swap(false, Ordering::SeqCst) {
                return Ok(StoredSave::Damaged);
            }
            let files = self.files.lock().expect("files");
            Ok(files
                .get(project_id)
                .map_or(StoredSave::Missing, |s| StoredSave::Found(s.clone())))
        }

        fn write(&self, project_id: &str, save: &[u8]) -> StoreResult<()> {
            self.check()?;
            let mut files = self.files.lock().expect("files");
            files.insert(project_id.into(), save.to_vec());
            Ok(())
        }
    }

    fn spawn_service() -> EmulatorService {
        EmulatorService::spawn(Arc::new(FakeSaves::default())).expect("spawn service")
    }

    /// Paused, with background saving out of the way.
    fn service_on(saves: &Arc<FakeSaves>, image: RomImage) -> EmulatorService {
        let service = EmulatorService::spawn_with_interval(Arc::clone(saves) as _, HOUR)
            .expect("spawn service");
        service.set_paused(true);
        service.load(image).expect("load ROM");
        service
    }

    fn save_in_game(service: &EmulatorService) {
        service.set_keys(GBA_KEY_A).expect("hold A");
        service.step_frames(5).expect("write battery save");
        service.set_keys(0).expect("release");
    }

    /// The save byte the game found when it booted.
    fn booted_save(service: &EmulatorService) -> u8 {
        service.step_frames(2).expect("boot");
        service.read_wram(EWRAM, 1).expect("read")[0]
    }

    fn edited(mut rom: Vec<u8>) -> Vec<u8> {
        rom.resize(512, 0);
        rom[UNUSED_OFFSET] ^= 1;
        rom
    }

    fn paused_service(image: RomImage) -> EmulatorService {
        service_on(&Arc::default(), image)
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
    fn battery_save_survives_reloads_and_stays_with_its_project() {
        let rom = build_battery_rom(b"CHB0");
        let service = paused_service(image("p1", 0, rom.clone()));
        save_in_game(&service);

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
        assert_eq!(booted_save(&service), SAVED_BYTE);

        service
            .load(image("p2", 0, rom.clone()))
            .expect("other project");
        assert_eq!(booted_save(&service), 0xFF);
        service.load(image("p1", 2, rom)).expect("back to p1");
        assert_eq!(booted_save(&service), SAVED_BYTE);
    }

    #[test]
    fn damaged_battery_save_stays_reported_after_a_write_failure_clears() {
        let saves = Arc::new(FakeSaves::default());
        saves.damaged.store(true, Ordering::SeqCst);
        let service = service_on(&saves, image("p1", 0, build_battery_rom(b"CHB0")));
        save_in_game(&service);
        saves.set_broken(true);
        service.flush_battery_save().expect_err("disk unavailable");
        saves.set_broken(false);
        service.flush_battery_save().expect("disk is back");
        assert_eq!(
            service.status().save_problem,
            Some(SaveProblem::DamagedFileSetAside)
        );
    }

    #[test]
    fn battery_save_outlives_an_edit_that_disables_the_save_chip() {
        let rom = build_battery_rom(b"CHB0");
        let service = paused_service(image("p1", 0, rom.clone()));
        save_in_game(&service);
        // mGBA gives this game code no save chip.
        service
            .load(image("p1", 1, build_battery_rom(b"AI2E")))
            .expect("edit");
        service.step_frames(2).expect("run");
        service.load(image("p1", 2, rom)).expect("revert");
        assert_eq!(booted_save(&service), SAVED_BYTE);
    }

    #[test]
    fn background_thread_writes_a_changed_battery_save() {
        let saves = Arc::new(FakeSaves::default());
        let service =
            EmulatorService::spawn_with_interval(Arc::clone(&saves) as _, Duration::from_millis(5))
                .expect("spawn service");
        service.set_paused(true);
        service
            .load(image("p1", 0, build_battery_rom(b"CHB0")))
            .expect("load");
        save_in_game(&service);
        wait_for(&service, |_| saves.first_byte("p1") == Some(SAVED_BYTE));
    }

    #[test]
    fn failed_battery_save_io_keeps_the_session_and_the_stored_save() {
        let rom = build_battery_rom(b"CHB0");
        let saves = Arc::new(FakeSaves::default());
        let service = service_on(&saves, image("p1", 0, rom.clone()));
        save_in_game(&service);
        saves.set_broken(true);

        let err = service
            .load(image("p2", 0, rom.clone()))
            .expect_err("switch would lose the save");
        assert_eq!(err.code(), "BATTERY_SAVE_FAILED");
        assert_eq!(service.status().project_id.as_deref(), Some("p1"));
        service
            .flush_battery_save()
            .expect_err("disk still unavailable");
        assert_eq!(
            service.status().save_problem,
            Some(SaveProblem::WriteFailed)
        );

        saves.set_broken(false);
        service.flush_battery_save().expect("disk is back");
        assert_eq!(service.status().save_problem, None);
        assert_eq!(saves.first_byte("p1"), Some(SAVED_BYTE));

        // An unchanged save is not written again, so a broken disk goes unnoticed here.
        saves.set_broken(true);
        service.flush_battery_save().expect("nothing to write");

        // Booting blank on a failed read would overwrite the stored save moments later.
        let restarted = EmulatorService::spawn(Arc::clone(&saves) as _).expect("spawn service");
        let err = restarted.load(image("p1", 0, rom)).expect_err("unreadable");
        assert_eq!(err.code(), "BATTERY_SAVE_FAILED");
        assert_eq!(restarted.status().project_id, None);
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
        assert_eq!(
            err.to_string(),
            "that moment was saved in another game, or another version of this one, and only loads there"
        );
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
        let service = spawn_service();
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
        let service = spawn_service();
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

    fn hold(keys: u16, frames: u32) -> ScriptRequest {
        ScriptRequest {
            steps: vec![ScriptStep { keys, frames }],
            wram_probes: vec![],
            expected_frame_sha256: None,
            timeout_ms: None,
        }
    }

    fn live() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn a_script_that_saves_in_game_leaves_the_players_game_and_save_alone() {
        let saves = Arc::<FakeSaves>::default();
        let service = service_on(&saves, image("p1", 0, build_battery_rom(b"CHB0")));
        service.step_frames(3).expect("play");
        service.set_keys(GBA_KEY_B).expect("hold B");
        let ram = service.read_wram(EWRAM, 8).expect("ram");
        let before = service.frame().expect("frame");

        let script = service
            .run_script(hold(GBA_KEY_A, 5), &live())
            .expect("script");
        assert_eq!(script.final_frame, 8);
        assert!(service.frame().expect("frame") == before, "game moved on");
        assert_eq!(service.read_wram(EWRAM, 8).expect("ram"), ram);
        service.flush_battery_save().expect("background save");
        assert_eq!(saves.first_byte("p1"), Some(0xFF), "script's save kept");

        service.set_paused(false);
        service.run_script(hold(0, 1), &live()).expect("script");
        assert!(!service.status().paused, "a running game keeps running");
    }

    #[test]
    fn run_script_validates_bounds_and_executes_assertions() {
        let service = paused_service(image("p1", 0, build_battery_rom(b"CHB0")));
        let bad = [
            ScriptRequest {
                steps: vec![],
                wram_probes: vec![],
                expected_frame_sha256: None,
                timeout_ms: None,
            },
            ScriptRequest {
                steps: vec![ScriptStep { keys: 0, frames: 0 }],
                wram_probes: vec![],
                expected_frame_sha256: None,
                timeout_ms: None,
            },
            ScriptRequest {
                steps: vec![ScriptStep {
                    keys: 0,
                    frames: MAX_SCRIPT_FRAMES + 1,
                }],
                wram_probes: vec![],
                expected_frame_sha256: None,
                timeout_ms: None,
            },
            ScriptRequest {
                steps: vec![ScriptStep {
                    keys: KEY_MASK + 1,
                    frames: 1,
                }],
                wram_probes: vec![],
                expected_frame_sha256: None,
                timeout_ms: None,
            },
            ScriptRequest {
                steps: vec![ScriptStep { keys: 0, frames: 1 }],
                wram_probes: vec![WramProbe {
                    addr: 0x0400_0000,
                    len: 1,
                    expected_hex: None,
                }],
                expected_frame_sha256: None,
                timeout_ms: None,
            },
            ScriptRequest {
                steps: vec![ScriptStep { keys: 0, frames: 1 }],
                wram_probes: vec![WramProbe {
                    addr: EWRAM,
                    len: 2,
                    expected_hex: Some("ff".into()),
                }],
                expected_frame_sha256: None,
                timeout_ms: None,
            },
            ScriptRequest {
                steps: vec![ScriptStep { keys: 0, frames: 1 }],
                wram_probes: vec![],
                expected_frame_sha256: Some("not-a-sha".into()),
                timeout_ms: None,
            },
            ScriptRequest {
                steps: vec![ScriptStep { keys: 0, frames: 1 }],
                wram_probes: vec![],
                expected_frame_sha256: None,
                timeout_ms: Some(0),
            },
            ScriptRequest {
                steps: vec![ScriptStep { keys: 0, frames: 1 }],
                wram_probes: (0..=MAX_SCRIPT_WRAM_PROBES)
                    .map(|_| WramProbe {
                        addr: EWRAM,
                        len: 1,
                        expected_hex: None,
                    })
                    .collect(),
                expected_frame_sha256: None,
                timeout_ms: None,
            },
            ScriptRequest {
                steps: vec![ScriptStep { keys: 0, frames: 1 }],
                wram_probes: (0..5)
                    .map(|_| WramProbe {
                        addr: EWRAM,
                        len: MAX_WRAM_READ_BYTES,
                        expected_hex: None,
                    })
                    .collect(),
                expected_frame_sha256: None,
                timeout_ms: None,
            },
        ];
        for req in bad {
            assert_eq!(
                service
                    .run_script(req, &live())
                    .expect_err("invalid")
                    .code(),
                "INVALID_PARAMS"
            );
        }
        assert_eq!(service.status().frame, 0);

        let res = service
            .run_script(
                ScriptRequest {
                    steps: vec![
                        ScriptStep {
                            keys: GBA_KEY_A,
                            frames: 5,
                        },
                        ScriptStep { keys: 0, frames: 2 },
                    ],
                    wram_probes: vec![WramProbe {
                        addr: EWRAM,
                        len: 1,
                        expected_hex: Some("ff".into()),
                    }],
                    expected_frame_sha256: None,
                    timeout_ms: Some(5_000),
                },
                &live(),
            )
            .expect("script passes");
        assert!(res.passed);
        assert_eq!(res.frames_executed, 7);
        assert_eq!(res.final_frame, 7);
        assert_eq!(res.wram_results[0].observed_hex, "ff");

        service
            .run_script(hold(GBA_KEY_A, 1), &live())
            .expect("script ending on a held key");
        assert_eq!(service.status().keys, 0, "the player resumes with A held");

        let mismatch = service
            .run_script(
                ScriptRequest {
                    steps: vec![ScriptStep { keys: 0, frames: 1 }],
                    wram_probes: vec![],
                    expected_frame_sha256: Some("0".repeat(64)),
                    timeout_ms: None,
                },
                &live(),
            )
            .expect("script reports assertion failure");
        assert!(!mismatch.passed);
        assert_eq!(
            mismatch.frame_assertion.as_ref().map(|a| a.passed),
            Some(false)
        );
    }

    #[test]
    fn revoking_the_agent_lease_stops_its_script_and_releases_its_keys() {
        let service = paused_service(image("p1", 0, build_homebrew_rom()));
        service.set_input_owner(InputOwner::Agent);
        service.agent_set_keys(GBA_KEY_A).expect("agent holds A");
        thread::scope(|scope| {
            let running = scope.spawn(|| service.run_script(hold(0, MAX_SCRIPT_FRAMES), &live()));
            // Other threads hold the session only briefly; a running script keeps it.
            let mut held_ms = 0;
            while held_ms < 20 {
                assert!(!running.is_finished(), "script never seen running");
                let held = service.shared.session.try_lock().is_err();
                held_ms = if held { held_ms + 1 } else { 0 };
                thread::sleep(Duration::from_millis(1));
            }
            service.set_input_owner(InputOwner::Human);
            assert_eq!(service.status().keys, 0, "the agent's A stays held");
            assert_eq!(
                running.join().expect("join"),
                Err(ServiceError::TakeoverActive)
            );
        });
    }

    #[test]
    fn taking_back_the_controls_cuts_an_agents_step_short() {
        // One handback can land between two steps, so allow a few tries.
        let cut_short = (0..10).any(|_| {
            let service = paused_service(image("p1", 0, build_homebrew_rom()));
            service.set_input_owner(InputOwner::Agent);
            thread::scope(|scope| {
                let steps = scope.spawn(|| {
                    (0..20).find_map(|_| service.agent_step_frames(MAX_STEP_FRAMES, &live()).err())
                });
                thread::sleep(Duration::from_millis(10));
                service.set_input_owner(InputOwner::Human);
                let refused = steps.join().expect("join");
                assert_eq!(refused, Some(ServiceError::HumanTakeover));
            });
            let frame = service.status().frame;
            !frame.is_multiple_of(u64::from(MAX_STEP_FRAMES))
        });
        assert!(cut_short, "every step ran to its end after the handback");
    }

    #[test]
    fn run_script_aborts_on_takeover_and_timeout() {
        let service = paused_service(image("p1", 0, build_homebrew_rom()));
        let takeover = service.take_over();
        assert_eq!(
            service.run_script(hold(0, 5), &live()),
            Err(ServiceError::TakeoverActive)
        );
        drop(takeover);

        let before = service.status();
        let script = || service.run_script(hold(GBA_KEY_A, MAX_SCRIPT_FRAMES), &live());
        thread::scope(|scope| {
            let running = scope.spawn(script);
            // The script holds the session until it ends.
            while service.shared.session.try_lock().is_ok() {
                assert!(!running.is_finished(), "script never seen running");
                thread::yield_now();
            }
            let _takeover = service.take_over();
            let err = running.join().expect("join").expect_err("takeover");
            assert_eq!(err.code(), "TAKEOVER_ACTIVE");
        });
        assert_eq!(service.status(), before);

        let cancelled = service.run_script(hold(0, 5), &AtomicBool::new(true));
        assert_eq!(cancelled, Err(ServiceError::ScriptCancelled));

        let mut script = hold(GBA_KEY_A, MAX_SCRIPT_FRAMES);
        script.timeout_ms = Some(1);
        let err = service.run_script(script, &live()).expect_err("timeout");
        assert_eq!(err.code(), "SCRIPT_TIMEOUT");
        assert_eq!(
            service.status(),
            before,
            "an aborted script leaves no trace"
        );
    }
}
