use crate::emulator::test_rom::build_tone_rom;
use crate::emulator::{EmulatorCore, MgbaCore};
use crate::homebrew_fixture::build_homebrew_rom;

fn loudest_sample(rom: &[u8]) -> u16 {
    let mut core = MgbaCore::new(44_100).expect("create MgbaCore");
    core.load_rom(rom).expect("load game");
    let mut samples = [0i16; 4096];
    let mut loudest = 0;
    for _ in 0..30 {
        core.step_frame().expect("step frame");
        loop {
            let n = core.drain_audio(&mut samples);
            if n == 0 {
                break;
            }
            loudest = samples[..n]
                .iter()
                .fold(loudest, |max, s| s.unsigned_abs().max(max));
        }
    }
    loudest
}

#[test]
fn a_playing_tone_is_heard() {
    let loudest = loudest_sample(&build_tone_rom());
    assert!(loudest > 1_000, "loudest sample was {loudest}");
}

#[test]
fn silence_stays_silent() {
    assert_eq!(loudest_sample(&build_homebrew_rom()), 0);
}
