use std::ffi::{c_char, c_int, c_void, CStr};
use std::ptr::{self, NonNull};
use std::sync::Once;

use rtrb::{Consumer, Producer, RingBuffer};

use crate::emulator::audio::AUDIO_RING_CAPACITY;
use crate::emulator::core::{
    CoreState, EmulatorCore, EmulatorError, FRAME_PIXELS, FRAME_RGBA_BYTES, GBA_WIDTH,
};

#[allow(
    non_camel_case_types,
    non_snake_case,
    non_upper_case_globals,
    dead_code,
    clippy::all
)]
mod sys {
    include!(concat!(env!("OUT_DIR"), "/mgba_bindings.rs"));
}

const MIN_GBA_ROM_BYTES: usize = 0xC0;
// One video frame at 192 kHz is ~3,214 stereo pairs; mGBA discards anything past this.
const AUDIO_BUFFER_FRAMES: usize = 4096;
const AUDIO_SCRATCH_FRAMES: usize = 2048;
const AUDIO_SCRATCH_SAMPLES: usize = AUDIO_SCRATCH_FRAMES * 2;
const DEFAULT_SAMPLE_RATE: u32 = 44_100;
const EWRAM_BLOCK: u32 = 0x02;
const IWRAM_BLOCK: u32 = 0x03;

extern "C" {
    // `savedataClone` hands back memory from the C allocator.
    fn free(ptr: *mut c_void);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
type CLogVaList = *mut sys::__va_list_tag;
#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
type CLogVaList = sys::va_list;

unsafe extern "C" fn noop_log(
    _logger: *mut sys::mLogger,
    _category: c_int,
    _level: sys::mLogLevel,
    _format: *const c_char,
    _args: CLogVaList,
) {
}

// Static MSVC builds strip .CRT$XCU log-category constructors, leaving mLogCategoryName(0) == NULL;
// installing a no-op logger avoids Windows printf("%s", NULL) access violations and silences stdout.
fn install_silent_logger() {
    static INIT: Once = Once::new();
    static mut LOGGER: sys::mLogger = sys::mLogger {
        log: Some(noop_log),
        filter: ptr::null_mut(),
    };
    INIT.call_once(|| unsafe {
        sys::mLogSetDefaultLogger(&raw mut LOGGER);
    });
}

/// The version of mGBA's saved states. Another version's may not load.
pub(super) fn state_version() -> u32 {
    // SAFETY: a constant in libmgba that nothing writes to.
    unsafe { sys::GBASavestateVersion }
}

/// The commit mGBA was really built from, as its own build recorded it.
#[cfg(test)]
pub(super) fn built_commit() -> &'static str {
    // SAFETY: `gitCommit` is a static NUL-terminated string literal in libmgba.
    let commit = unsafe { CStr::from_ptr(sys::gitCommit) };
    commit.to_str().expect("a commit is ASCII")
}

/// Quarantined `libmgba` C-FFI implementation of [`EmulatorCore`].
pub struct MgbaCore {
    raw: NonNull<sys::mCore>,
    config_initialized: bool,
    rom_loaded: bool,
    sample_rate: u32,
    // Heap-pinned so `mCore::setVideoBuffer` pointer stays valid across moves of `MgbaCore`.
    video_buf: Box<[u32; FRAME_PIXELS]>,
    rgba_buffers: [Box<[u8; FRAME_RGBA_BYTES]>; 2],
    front_buffer: usize,
    audio_scratch: Box<[i16; AUDIO_SCRATCH_SAMPLES]>,
    audio_producer: Producer<i16>,
    audio_consumer: Consumer<i16>,
    installed_save: Vec<u8>,
}

// `MgbaCore` uniquely owns its `mCore` instance and heap buffers; no pointers escape.
unsafe impl Send for MgbaCore {}

impl MgbaCore {
    pub fn new(sample_rate: u32) -> Result<Self, EmulatorError> {
        install_silent_logger();
        let rate = if sample_rate == 0 {
            DEFAULT_SAMPLE_RATE
        } else {
            sample_rate
        };

        let raw_ptr = unsafe { sys::mCoreCreate(sys::mPlatform_mPLATFORM_GBA) };
        let raw =
            NonNull::new(raw_ptr).ok_or(EmulatorError::InitFailed("mCoreCreate returned null"))?;

        let video_buf = vec![0u32; FRAME_PIXELS]
            .into_boxed_slice()
            .try_into()
            .expect("exact pixel buffer length");
        let rgba_a: Box<[u8; FRAME_RGBA_BYTES]> = vec![0u8; FRAME_RGBA_BYTES]
            .into_boxed_slice()
            .try_into()
            .expect("exact RGBA buffer length");
        let rgba_b: Box<[u8; FRAME_RGBA_BYTES]> = vec![0u8; FRAME_RGBA_BYTES]
            .into_boxed_slice()
            .try_into()
            .expect("exact RGBA buffer length");
        let audio_scratch: Box<[i16; AUDIO_SCRATCH_SAMPLES]> = vec![0i16; AUDIO_SCRATCH_SAMPLES]
            .into_boxed_slice()
            .try_into()
            .expect("exact audio scratch length");
        let (audio_producer, audio_consumer) = RingBuffer::<i16>::new(AUDIO_RING_CAPACITY);

        let mut core = Self {
            raw,
            config_initialized: false,
            rom_loaded: false,
            sample_rate: rate,
            video_buf,
            rgba_buffers: [rgba_a, rgba_b],
            front_buffer: 0,
            audio_scratch,
            audio_producer,
            audio_consumer,
            installed_save: Vec::new(),
        };

        unsafe {
            let m = core.raw.as_mut();
            let init_fn = m
                .init
                .ok_or(EmulatorError::InitFailed("mCore::init is null"))?;
            if !init_fn(m) {
                return Err(EmulatorError::InitFailed("mCore::init returned false"));
            }

            let set_video = m
                .setVideoBuffer
                .ok_or(EmulatorError::InitFailed("mCore::setVideoBuffer is null"))?;
            set_video(m, core.video_buf.as_mut_ptr(), GBA_WIDTH);

            sys::mCoreInitConfig(m, ptr::null());
            core.config_initialized = true;
            sys::mCoreConfigSetDefaultIntValue(&mut m.config, c"useBios".as_ptr(), 0);
            sys::mCoreConfigSetDefaultIntValue(&mut m.config, c"skipBios".as_ptr(), 1);
            sys::mCoreConfigSetDefaultIntValue(&mut m.config, c"logLevel".as_ptr(), 0);
            // Unset means silence. The iPhone must use the same value: it changes state bytes.
            sys::mCoreConfigSetDefaultIntValue(&mut m.config, c"volume".as_ptr(), 0x100);
            sys::mCoreLoadForeignConfig(m, &m.config);

            if let Some(set_audio_buf) = m.setAudioBufferSize {
                set_audio_buf(m, AUDIO_BUFFER_FRAMES);
            }
        }

        Ok(core)
    }

    fn configure_audio_rates(&mut self) {
        unsafe {
            let m = self.raw.as_mut();
            let (Some(freq_fn), Some(get_ch)) = (m.frequency, m.getAudioChannel) else {
                return;
            };
            let clock_rate = f64::from(freq_fn(m));
            let sample_rate = f64::from(self.sample_rate);
            let left = get_ch(m, 0);
            let right = get_ch(m, 1);
            if !left.is_null() {
                sys::blip_set_rates(left, clock_rate, sample_rate);
            }
            if !right.is_null() {
                sys::blip_set_rates(right, clock_rate, sample_rate);
            }
        }
    }

    fn reset(&mut self) {
        // SAFETY: `raw` is a live, initialized core for the life of `self`.
        unsafe {
            let m = self.raw.as_mut();
            if let Some(reset_fn) = m.reset {
                reset_fn(m);
            }
        }
        self.configure_audio_rates();
    }

    /// Call before `load_rom`. mGBA only knows the save chip and clock of games in its own table.
    #[cfg(any(test, feature = "made-up-games"))]
    pub fn fit_save_chip_and_clock(&mut self, game_code: [u8; 4]) {
        let mut section = *b"override.CODE\0";
        section[9..13].copy_from_slice(&game_code);
        // One is mGBA's HW_RTC.
        for (key, value) in [(c"savetype", c"FLASH1M"), (c"hardware", c"1")] {
            // SAFETY: `new` set up the config, every string ends in NUL, and mGBA copies them.
            unsafe {
                sys::ConfigurationSetValue(
                    sys::mCoreConfigGetOverrides(&mut self.raw.as_mut().config),
                    section.as_ptr().cast(),
                    key.as_ptr(),
                    value.as_ptr(),
                );
            }
        }
    }

    /// Starts the cartridge clock at this moment on every reset. It then follows the frames played.
    #[cfg(any(test, feature = "made-up-games"))]
    pub fn pin_clock(&mut self, unix_seconds: i64) {
        // SAFETY: `raw` is a live, initialized core that `self` alone owns.
        let rtc = unsafe { &mut self.raw.as_mut().rtc };
        rtc.override_ = sys::mRTCGenericType_RTC_FAKE_EPOCH;
        rtc.value = unix_seconds * 1000;
    }

    fn attach_save(&mut self, save: &[u8]) -> Result<(), EmulatorError> {
        if !self.rom_loaded {
            return Err(EmulatorError::RomNotLoaded);
        }
        if save.is_empty() {
            return Err(EmulatorError::SaveRejected);
        }
        // SAFETY: VFileMemChunk copies `save`; the core owns and closes the file once `loadSave` runs.
        unsafe {
            let m = self.raw.as_mut();
            let load = m.loadSave.ok_or(EmulatorError::SaveRejected)?;
            let vf = sys::VFileMemChunk(save.as_ptr().cast::<c_void>(), save.len());
            if vf.is_null() || !load(m, vf) {
                return Err(EmulatorError::SaveRejected);
            }
        }
        self.installed_save = save.to_vec();
        Ok(())
    }

    fn restore_state(&mut self, state: &CoreState) -> Result<(), EmulatorError> {
        if state.0.len() != self.state_words()? {
            return Err(EmulatorError::StateRejected);
        }
        // SAFETY: a ROM is loaded and `state` is aligned with the exact length the core reads.
        let loaded = unsafe {
            let m = self.raw.as_mut();
            m.loadState
                .is_some_and(|load| load(m, state.0.as_ptr().cast()))
        };
        loaded.then_some(()).ok_or(EmulatorError::StateRejected)
    }

    /// Contents of the save chip as mGBA has detected it so far.
    fn chip_contents(&mut self) -> Option<Vec<u8>> {
        if !self.rom_loaded {
            return None;
        }
        let mut data: *mut c_void = ptr::null_mut();
        // SAFETY: `savedataClone` returns a malloc'd block of `size` bytes that we own, or null.
        unsafe {
            let m = self.raw.as_mut();
            let size = m.savedataClone.map_or(0, |clone| clone(m, &mut data));
            if data.is_null() {
                return None;
            }
            let save = std::slice::from_raw_parts(data.cast::<u8>(), size).to_vec();
            free(data);
            Some(save)
        }
    }

    fn state_words(&mut self) -> Result<usize, EmulatorError> {
        if !self.rom_loaded {
            return Err(EmulatorError::RomNotLoaded);
        }
        // SAFETY: `stateSize` only reads a compile-time struct size.
        let size = unsafe {
            let m = self.raw.as_mut();
            m.stateSize.map_or(0, |size| size(m))
        };
        (size > 0)
            .then(|| size.div_ceil(size_of::<u64>()))
            .ok_or(EmulatorError::StateRejected)
    }

    fn convert_video_to_back_buffer(&mut self) {
        let back = 1 - self.front_buffer;
        let dst = &mut *self.rgba_buffers[back];
        let (chunks, _) = dst.as_chunks_mut::<4>();
        // On little-endian desktop builds, mGBA color_t is 0x00BBGGRR; force opaque alpha 0xFF.
        for (pixel, chunk) in self.video_buf.iter().zip(chunks.iter_mut()) {
            let bytes = pixel.to_le_bytes();
            chunk[0] = bytes[0];
            chunk[1] = bytes[1];
            chunk[2] = bytes[2];
            chunk[3] = 0xFF;
        }
        self.front_buffer = back;
    }

    fn harvest_audio_samples(&mut self) {
        unsafe {
            let m = self.raw.as_mut();
            let Some(get_ch) = m.getAudioChannel else {
                return;
            };
            let left = get_ch(m, 0);
            let right = get_ch(m, 1);
            if left.is_null() || right.is_null() {
                return;
            }

            loop {
                let avail_l = sys::blip_samples_avail(left).max(0) as usize;
                let avail_r = sys::blip_samples_avail(right).max(0) as usize;
                let frames = avail_l.min(avail_r).min(AUDIO_SCRATCH_FRAMES);
                if frames == 0 {
                    break;
                }

                let read_l = sys::blip_read_samples(
                    left,
                    self.audio_scratch.as_mut_ptr(),
                    frames as c_int,
                    1,
                )
                .max(0) as usize;
                let read_r = sys::blip_read_samples(
                    right,
                    self.audio_scratch.as_mut_ptr().add(1),
                    frames as c_int,
                    1,
                )
                .max(0) as usize;
                let stereo_frames = read_l.min(read_r);
                let sample_count = stereo_frames * 2;
                for &sample in &self.audio_scratch[..sample_count] {
                    if self.audio_producer.push(sample).is_err() {
                        break;
                    }
                }
            }
        }
    }
}

impl Drop for MgbaCore {
    fn drop(&mut self) {
        unsafe {
            let m = self.raw.as_mut();
            if self.config_initialized {
                sys::mCoreConfigDeinit(&mut m.config);
                self.config_initialized = false;
            }
            if let Some(deinit_fn) = m.deinit {
                deinit_fn(m);
            }
        }
    }
}

impl EmulatorCore for MgbaCore {
    fn load_rom(&mut self, rom_bytes: &[u8]) -> Result<(), EmulatorError> {
        if rom_bytes.len() < MIN_GBA_ROM_BYTES {
            return Err(EmulatorError::InvalidRom("the file is too small"));
        }

        unsafe {
            // VFileMemChunk copies the bytes so mGBA owns its backing buffer until unload/deinit.
            let vf = sys::VFileMemChunk(rom_bytes.as_ptr().cast::<c_void>(), rom_bytes.len());
            if vf.is_null() {
                return Err(EmulatorError::InvalidRom("there isn't enough memory"));
            }

            let m = self.raw.as_mut();
            let valid = m.isROM.is_some_and(|check| check(vf));
            if !valid {
                if let Some(close_fn) = (*vf).close {
                    close_fn(vf);
                }
                return Err(EmulatorError::InvalidRom(
                    "it isn't a Game Boy Advance game",
                ));
            }

            // loadROM frees the previous image first, so a failure leaves nothing to run.
            self.rom_loaded = false;
            self.installed_save.clear();
            let loaded = m.loadROM.is_some_and(|load| load(m, vf));
            if !loaded {
                if let Some(close_fn) = (*vf).close {
                    close_fn(vf);
                }
                return Err(EmulatorError::InvalidRom("the emulator refused it"));
            }
        }

        self.rom_loaded = true;
        self.reset();
        Ok(())
    }

    fn step_frame(&mut self) -> Result<(), EmulatorError> {
        if !self.rom_loaded {
            return Err(EmulatorError::RomNotLoaded);
        }

        unsafe {
            let m = self.raw.as_mut();
            let run_frame = m
                .runFrame
                .ok_or(EmulatorError::InitFailed("mCore::runFrame is null"))?;
            run_frame(m);
        }

        self.convert_video_to_back_buffer();
        self.harvest_audio_samples();
        Ok(())
    }

    fn set_keys(&mut self, keys: u16) {
        unsafe {
            let m = self.raw.as_mut();
            if let Some(set_keys_fn) = m.setKeys {
                set_keys_fn(m, u32::from(keys));
            }
        }
    }

    fn read_frame_rgba(&self, out: &mut [u8]) -> Result<usize, EmulatorError> {
        if out.len() < FRAME_RGBA_BYTES {
            return Err(EmulatorError::BufferTooSmall {
                expected: FRAME_RGBA_BYTES,
                actual: out.len(),
            });
        }
        out[..FRAME_RGBA_BYTES].copy_from_slice(&*self.rgba_buffers[self.front_buffer]);
        Ok(FRAME_RGBA_BYTES)
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn drain_audio(&mut self, out: &mut [i16]) -> usize {
        let mut count = 0;
        for slot in out.iter_mut() {
            match self.audio_consumer.pop() {
                Ok(sample) => {
                    *slot = sample;
                    count += 1;
                }
                Err(_) => break,
            }
        }
        count
    }

    fn core_version(&self) -> String {
        // SAFETY: `projectVersion` is a static NUL-terminated string literal in libmgba.
        let version = unsafe { CStr::from_ptr(sys::projectVersion) };
        format!("libmgba {}", version.to_string_lossy())
    }

    fn save_state(&mut self) -> Result<CoreState, EmulatorError> {
        let words = self.state_words()?;
        let mut state = vec![0u64; words];
        // SAFETY: a ROM is loaded and `state` is aligned and at least `stateSize` bytes long.
        let saved = unsafe {
            let m = self.raw.as_mut();
            m.saveState
                .is_some_and(|save| save(m, state.as_mut_ptr().cast()))
        };
        saved
            .then_some(CoreState(state))
            .ok_or(EmulatorError::StateRejected)
    }

    fn load_state(&mut self, state: &CoreState) -> Result<(), EmulatorError> {
        let save = self.battery_save();
        self.restore_state(state)?;
        // A state from before the save chip was detected makes mGBA free the chip's contents.
        if let Some(save) = save {
            if self.chip_contents().as_ref() != Some(&save) {
                self.attach_save(&save)?;
                // Attaching resets the flash bank and any half-sent chip command.
                self.restore_state(state)?;
            }
            // The state can also shrink the detected chip, so later reads need the current tail.
            self.installed_save = save;
        }
        Ok(())
    }

    fn battery_save(&mut self) -> Option<Vec<u8>> {
        let mut save = self.chip_contents().unwrap_or_default();
        // mGBA assumes a smaller chip, or none, until the game uses all of it.
        if let Some(undetected) = self.installed_save.get(save.len()..) {
            save.extend_from_slice(undetected);
        }
        (!save.is_empty()).then_some(save)
    }

    fn load_battery_save(&mut self, save: &[u8]) -> Result<(), EmulatorError> {
        self.attach_save(save)?;
        self.reset();
        Ok(())
    }

    fn rewind(&mut self, state: &CoreState, save: Option<&[u8]>) -> Result<(), EmulatorError> {
        match save {
            Some(save) => self.attach_save(save)?,
            // With no save back then, `state` has no detected chip, so restoring it empties the chip.
            None => self.installed_save.clear(),
        }
        self.restore_state(state)
    }

    fn read_work_ram(&mut self, address: u32, out: &mut [u8]) -> Result<(), EmulatorError> {
        let invalid = EmulatorError::InvalidAddress {
            address,
            len: out.len(),
        };
        // mGBA numbers these memory blocks by the top byte of their address.
        let block = address >> 24;
        if !matches!(block, EWRAM_BLOCK | IWRAM_BLOCK) {
            return Err(invalid);
        }
        let start = (address & 0x00FF_FFFF) as usize;
        let mut size = 0;
        // SAFETY: the core owns both RAM blocks for its whole life and `&mut self` excludes writers.
        let ram = unsafe {
            let m = self.raw.as_mut();
            let data = m
                .getMemoryBlock
                .map_or(ptr::null_mut(), |get| get(m, block as usize, &mut size));
            if data.is_null() {
                return Err(invalid);
            }
            std::slice::from_raw_parts(data.cast::<u8>(), size)
        };
        let end = start.checked_add(out.len());
        let Some(bytes) = end.and_then(|end| ram.get(start..end)) else {
            return Err(invalid);
        };
        out.copy_from_slice(bytes);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emulator::core::GBA_KEY_A;
    use crate::emulator::test_rom::{build_battery_rom, build_poke_rom, EWRAM, SAVED_BYTE};
    use crate::homebrew_fixture::build_homebrew_rom;

    #[test]
    fn homebrew_rom_boots_steps_60_frames_and_flips_red_to_green_on_key_a() {
        let mut core = MgbaCore::new(44_100).expect("create MgbaCore");
        core.load_rom(&build_homebrew_rom())
            .expect("load homebrew ROM");

        for _ in 0..60 {
            core.step_frame().expect("step frame with KEY_A released");
        }

        let mut frame = vec![0u8; FRAME_RGBA_BYTES];
        let written = core.read_frame_rgba(&mut frame).expect("read RGBA frame");
        assert_eq!(written, FRAME_RGBA_BYTES);

        // BGR555 0x001F -> opaque RGBA red [255, 0, 0, 255] across the screen.
        let center = (80 * 240 + 120) * 4;
        assert_eq!(&frame[center..center + 4], &[255, 0, 0, 255]);

        // Press KEY_A and step enough frames for the ROM's full-screen fill loop to redraw green.
        core.set_keys(GBA_KEY_A);
        for _ in 0..15 {
            core.step_frame().expect("step frame with KEY_A pressed");
        }
        core.read_frame_rgba(&mut frame).expect("read green frame");
        assert_eq!(&frame[center..center + 4], &[0, 255, 0, 255]);
    }

    #[test]
    fn invalid_and_truncated_roms_return_typed_error_without_panicking() {
        let mut core = MgbaCore::new(44_100).expect("create MgbaCore");
        assert!(matches!(
            core.load_rom(&[]),
            Err(EmulatorError::InvalidRom(_))
        ));
        assert!(matches!(
            core.load_rom(&[0u8; 64]),
            Err(EmulatorError::InvalidRom(_))
        ));
        let mut garbage = vec![0xAAu8; 512];
        garbage[0xB2] = 0x00;
        assert!(matches!(
            core.load_rom(&garbage),
            Err(EmulatorError::InvalidRom(_))
        ));
    }

    #[test]
    fn step_frame_before_load_rom_returns_rom_not_loaded() {
        let mut core = MgbaCore::new(44_100).expect("create MgbaCore");
        assert_eq!(core.step_frame(), Err(EmulatorError::RomNotLoaded));
    }

    #[test]
    fn audio_ring_buffer_drains_non_blocking_after_stepping() {
        let mut core = MgbaCore::new(44_100).expect("create MgbaCore");
        core.load_rom(&build_homebrew_rom())
            .expect("load homebrew ROM");
        for _ in 0..4 {
            core.step_frame().expect("step frame");
        }
        let mut samples = [0i16; 4096];
        let mut total_drained = 0;
        loop {
            let n = core.drain_audio(&mut samples);
            if n == 0 {
                break;
            }
            total_drained += n;
        }
        assert!(
            total_drained > 0,
            "expected stereo PCM samples from libmgba APU"
        );
        assert_eq!(total_drained % 2, 0, "stereo PCM sample count must be even");
        // Subsequent drain returns 0 immediately without blocking.
        assert_eq!(core.drain_audio(&mut samples), 0);
    }

    fn booted(rom: &[u8]) -> MgbaCore {
        let mut core = MgbaCore::new(44_100).expect("create MgbaCore");
        core.load_rom(rom).expect("load ROM");
        core
    }

    fn step(core: &mut MgbaCore, frames: usize) {
        for _ in 0..frames {
            core.step_frame().expect("step frame");
        }
    }

    fn ram(core: &mut MgbaCore, address: u32) -> [u8; 4] {
        let mut out = [0u8; 4];
        core.read_work_ram(address, &mut out)
            .expect("read work RAM");
        out
    }

    #[test]
    fn battery_save_moves_to_a_fresh_core_for_sram_and_flash_with_rtc() {
        for game_code in [b"CHB0", b"BPEE"] {
            let rom = build_battery_rom(game_code);
            let mut old = booted(&rom);
            step(&mut old, 2);
            assert_eq!(ram(&mut old, EWRAM)[0], 0xFF, "blank save chip");
            old.set_keys(GBA_KEY_A);
            // Past mGBA's 15-frame write-back delay, which rewrites the save file for RTC games.
            step(&mut old, 40);

            let save = old.battery_save().expect("battery save");
            let mut new = booted(&rom);
            new.load_battery_save(&save).expect("install battery save");
            step(&mut new, 40);
            assert_eq!(ram(&mut new, EWRAM)[0], SAVED_BYTE, "{game_code:?}");
            assert_eq!(new.battery_save(), Some(save), "{game_code:?}");
        }
    }

    #[test]
    fn battery_save_is_never_shorter_than_the_one_installed() {
        // mGBA picks a 32 KiB chip for CHB0 on first access, and no chip at all for AI2E.
        for game_code in [b"CHB0", b"AI2E"] {
            let mut installed = vec![0x77; 128 * 1024];
            installed[0] = 0x11;
            let mut core = booted(&build_battery_rom(game_code));
            core.load_battery_save(&installed).expect("install");
            step(&mut core, 2);
            let save = core.battery_save();
            assert!(save.as_ref() == Some(&installed), "{game_code:?}");
        }

        let mut core = booted(&build_battery_rom(b"CHB0"));
        core.load_battery_save(&[0x77; 128 * 1024])
            .expect("install");
        core.set_keys(GBA_KEY_A);
        step(&mut core, 5);
        let save = core.battery_save().expect("save");
        assert_eq!(save[0], SAVED_BYTE, "new bytes win");
        assert!(save[32 * 1024..] == [0x77; 96 * 1024], "old tail stays");
    }

    const BANK: usize = 64 * 1024;
    const UNLOCK: [(u32, u8); 2] = [(0x0E00_5555, 0xAA), (0x0E00_2AAA, 0x55)];
    const SELECT_BANK_1: [(u32, u8); 2] = [(0x0E00_5555, 0xB0), (0x0E00_0000, 1)];
    const PROGRAM_BYTE_0: [(u32, u8); 2] = [(0x0E00_5555, 0xA0), (0x0E00_0000, 0x42)];

    #[test]
    fn battery_save_follows_a_flash_chip_that_grows_after_detection() {
        let installed = vec![0x77; 2 * BANK];

        // The first flash command makes mGBA assume one 64 KiB bank.
        let mut core = booted(&build_poke_rom(&UNLOCK));
        core.load_battery_save(&installed).expect("install");
        step(&mut core, 2);
        assert_eq!(core.chip_contents().map(|c| c.len()), Some(BANK));
        assert!(core.battery_save().as_ref() == Some(&installed));

        // Selecting bank 1 grows the chip; the byte written there must beat the installed one.
        let pokes = [UNLOCK, SELECT_BANK_1, UNLOCK, PROGRAM_BYTE_0].concat();
        let mut core = booted(&build_poke_rom(&pokes));
        core.load_battery_save(&installed).expect("install");
        step(&mut core, 2);
        let mut expected = installed;
        expected[BANK] = 0x42;
        assert!(core.battery_save() == Some(expected));
    }

    fn poke(core: &mut MgbaCore, pokes: &[(u32, u8)]) {
        for &(address, byte) in pokes {
            // SAFETY: a ROM is loaded, so the core's bus is mapped.
            unsafe {
                let m = core.raw.as_mut();
                m.busWrite8.expect("busWrite8")(m, address, byte);
            }
        }
    }

    #[test]
    fn loading_a_state_never_brings_back_replaced_save_bytes() {
        let pokes = [UNLOCK, SELECT_BANK_1, UNLOCK, PROGRAM_BYTE_0].concat();
        for installed in [BANK, 2 * BANK] {
            let mut core = booted(&build_poke_rom(&pokes));
            core.load_battery_save(&vec![0x77; installed])
                .expect("install");
            let undetected = core.save_state().expect("state");
            step(&mut core, 2);
            let save = core.battery_save().expect("save");
            assert_eq!((save[BANK], save.len()), (0x42, 2 * BANK));
            for _ in 0..2 {
                core.load_state(&undetected).expect("load state");
                // The first flash command makes mGBA assume one 64 KiB bank again.
                poke(&mut core, &UNLOCK[..1]);
                assert_eq!(core.chip_contents().map(|c| c.len()), Some(BANK));
                assert!(core.battery_save().as_ref() == Some(&save), "{installed}");
            }
        }
    }

    #[test]
    fn loading_a_state_keeps_its_selected_flash_bank() {
        let rom = build_poke_rom(&[UNLOCK, SELECT_BANK_1].concat());
        let mut core = booted(&rom);
        step(&mut core, 2);
        let in_bank_1 = core.save_state().expect("state");

        // This core has only seen one bank, so the state's larger chip needs the save put back.
        let mut core = booted(&rom);
        poke(&mut core, &UNLOCK);
        poke(&mut core, &[PROGRAM_BYTE_0[0], (0x0E00_0000, 0x11)]);
        assert_eq!(
            core.battery_save().map(|s| (s[0], s.len())),
            Some((0x11, BANK))
        );
        core.load_state(&in_bank_1).expect("load state");
        poke(&mut core, &[UNLOCK, PROGRAM_BYTE_0].concat());
        let save = core.battery_save().expect("save");
        assert_eq!((save[0], save[BANK], save.len()), (0x11, 0x42, 2 * BANK));
    }

    #[test]
    fn loading_a_state_keeps_a_save_longer_than_the_detected_chip() {
        let mut core = booted(&build_battery_rom(b"CHB0"));
        core.load_battery_save(&[0x77; 128 * 1024])
            .expect("install");
        let undetected = core.save_state().expect("state");
        step(&mut core, 2);
        let detected = core.save_state().expect("state");
        core.set_keys(GBA_KEY_A);
        step(&mut core, 5);
        core.set_keys(0);
        step(&mut core, 2);
        let save = core.battery_save().expect("save");
        assert_eq!((save[0], save.len()), (SAVED_BYTE, 128 * 1024));
        for state in [&detected, &undetected] {
            core.load_state(state).expect("load state");
            assert!(core.battery_save().as_ref() == Some(&save));
            step(&mut core, 2);
            assert!(core.battery_save().as_ref() == Some(&save));
        }
    }

    #[test]
    fn save_state_restores_work_ram_and_rejects_foreign_layouts() {
        let mut core = booted(&build_battery_rom(b"CHB0"));
        step(&mut core, 5);
        let counter = ram(&mut core, EWRAM + 4);
        let state = core.save_state().expect("save state");
        step(&mut core, 5);
        assert_ne!(ram(&mut core, EWRAM + 4), counter);

        core.load_state(&state).expect("load state");
        assert_eq!(ram(&mut core, EWRAM + 4), counter);

        let truncated = CoreState(state.0[1..].to_vec());
        assert_eq!(
            core.load_state(&truncated),
            Err(EmulatorError::StateRejected)
        );
        assert!(core.core_version().contains("0.10"));
    }

    #[test]
    fn loading_a_state_from_before_the_first_save_keeps_the_battery_save() {
        let mut core = booted(&build_battery_rom(b"CHB0"));
        let before_chip_detected = core.save_state().expect("save state");
        core.set_keys(GBA_KEY_A);
        step(&mut core, 5);
        let save = core.battery_save();
        assert!(save.is_some());
        core.load_state(&before_chip_detected).expect("load state");
        assert!(core.battery_save() == save, "battery save was dropped");
        step(&mut core, 2);
        assert_eq!(ram(&mut core, EWRAM)[0], SAVED_BYTE);
    }

    #[test]
    fn rewinding_discards_what_the_game_saved_since() {
        let long_save = vec![0x77; 128 * 1024];
        for (game_code, installed, frames) in [
            (b"CHB0", None, 0), // no chip detected yet
            (b"CHB0", None, 3),
            (b"CHB0", Some(&long_save), 0),
            (b"CHB0", Some(&long_save), 3), // save longer than the detected chip
            (b"BPEE", None, 3),
        ] {
            let case = format!("{game_code:?} {} {frames}", installed.is_some());
            let mut core = booted(&build_battery_rom(game_code));
            if let Some(save) = installed {
                core.load_battery_save(save).expect("install");
            }
            step(&mut core, frames);
            let (state, save) = (core.save_state().expect("state"), core.battery_save());
            step(&mut core, 3);
            let next = (ram(&mut core, EWRAM), ram(&mut core, EWRAM + 4));

            core.set_keys(GBA_KEY_A);
            step(&mut core, 20);
            core.set_keys(0);
            assert_eq!(core.battery_save().expect("save")[0], SAVED_BYTE, "{case}");

            core.rewind(&state, save.as_deref()).expect("rewind");
            assert!(core.battery_save() == save, "{case}");
            step(&mut core, 3);
            assert_eq!(
                (ram(&mut core, EWRAM), ram(&mut core, EWRAM + 4)),
                next,
                "{case}"
            );
            assert_ne!(core.battery_save().expect("save")[0], SAVED_BYTE, "{case}");
        }
    }

    #[test]
    fn work_ram_reads_stop_at_region_bounds() {
        let mut core = booted(&build_battery_rom(b"CHB0"));
        let mut out = [0u8; 4];
        for address in [EWRAM, 0x0203_FFFC, 0x0300_0000, 0x0300_7FFC] {
            assert_eq!(core.read_work_ram(address, &mut out), Ok(()));
        }
        for address in [
            0,
            0x0203_FFFD,
            0x0204_0000,
            0x0300_7FFD,
            0x0400_0000,
            u32::MAX,
        ] {
            assert_eq!(
                core.read_work_ram(address, &mut out),
                Err(EmulatorError::InvalidAddress { address, len: 4 })
            );
        }
    }
}
