use crate::emulator::test_rom::build_tone_rom;
use crate::emulator::{EmulatorCore, MgbaCore};
use crate::homebrew_fixture::build_homebrew_rom;

/// The loudest sample and how many samples were heard.
fn listen(rom: &[u8]) -> (u16, usize) {
    let mut core = MgbaCore::new(44_100).expect("create MgbaCore");
    core.load_rom(rom).expect("load game");
    let mut samples = [0i16; 4096];
    let mut loudest = 0;
    let mut heard = 0;
    for _ in 0..30 {
        core.step_frame().expect("step frame");
        loop {
            let n = core.drain_audio(&mut samples);
            if n == 0 {
                break;
            }
            heard += n;
            loudest = samples[..n]
                .iter()
                .fold(loudest, |max, s| s.unsigned_abs().max(max));
        }
    }
    (loudest, heard)
}

#[test]
fn a_playing_tone_is_heard() {
    let (loudest, _) = listen(&build_tone_rom());
    assert!(loudest > 1_000, "loudest sample was {loudest}");
}

#[test]
fn silence_stays_silent() {
    let (loudest, heard) = listen(&build_homebrew_rom());
    assert!(heard > 0, "no samples arrived");
    assert_eq!(loudest, 0);
}
