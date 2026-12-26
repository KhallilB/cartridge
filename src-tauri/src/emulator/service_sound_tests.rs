//! Which ways of running the game reach the speakers.

use std::ops::RangeInclusive;

use rtrb::Consumer;

use super::*;
use crate::emulator::test_rom::build_tone_rom;
use crate::homebrew_fixture::rom_sha256_hex;

/// About 738 stereo pairs at 44,100 Hz and 59.73 fps.
const ONE_FRAME: RangeInclusive<usize> = 1_400..=1_560;

struct NoSaves;

impl SaveStore for NoSaves {
    fn read(&self, _: &str) -> StoreResult<StoredSave> {
        Ok(StoredSave::Missing)
    }

    fn write(&self, _: &str, _: &[u8]) -> StoreResult<()> {
        Ok(())
    }
}

/// The tone game, paused, playing into a ring instead of a device.
fn paused_tone() -> (EmulatorService, Consumer<i16>) {
    let service = EmulatorService::spawn(Arc::new(NoSaves)).expect("spawn service");
    service.set_paused(true);
    let (tx, rx) = rtrb::RingBuffer::new(AUDIO_RATE as usize);
    service.shared.lock().audio = Some(Audio {
        tx,
        sample_rate: AUDIO_RATE,
        scratch: vec![0; 4096],
        _output: None,
    });
    let bytes = build_tone_rom();
    service
        .load(RomImage {
            project_id: "p1".into(),
            rev: 0,
            artifact_sha256: rom_sha256_hex(&bytes),
            bytes,
        })
        .expect("load game");
    (service, rx)
}

fn take(rx: &mut Consumer<i16>) -> usize {
    std::iter::from_fn(|| rx.pop().ok()).count()
}

/// What the player hears from one tick of the real-time worker.
fn tick(service: &EmulatorService, rx: &mut Consumer<i16>) -> usize {
    run_tick(&mut service.shared.lock());
    take(rx)
}

#[test]
fn an_agents_script_is_not_heard() {
    let (service, mut rx) = paused_tone();
    // The first frame after boot is partial.
    tick(&service, &mut rx);
    let script = ScriptRequest {
        steps: vec![ScriptStep {
            keys: 0,
            frames: 30,
        }],
        wram_probes: vec![],
        expected_frame_sha256: None,
        timeout_ms: Some(MAX_SCRIPT_TIMEOUT_MS),
    };
    service
        .run_script(script, &AtomicBool::new(false))
        .expect("run script");
    assert_eq!(take(&mut rx), 0);
    let samples = tick(&service, &mut rx);
    assert!(ONE_FRAME.contains(&samples), "{samples} samples");
}

#[test]
fn stepping_frames_is_not_heard() {
    let (service, mut rx) = paused_tone();
    service.step_frames(10).expect("step");
    assert_eq!(take(&mut rx), 0);
}

#[test]
fn only_normal_speed_is_heard() {
    let (service, mut rx) = paused_tone();
    let samples = tick(&service, &mut rx);
    assert!(samples > 0, "nothing at normal speed");
    for speed in [2, 4] {
        service.set_speed(speed).expect("speed");
        assert_eq!(tick(&service, &mut rx), 0, "speed {speed}");
    }
    service.set_speed(1).expect("speed");
    let samples = tick(&service, &mut rx);
    assert!(ONE_FRAME.contains(&samples), "{samples} samples");
}
