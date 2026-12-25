use crate::emulator::test_rom::{build_tone_rom, EWRAM};
use crate::emulator::{EmulatorCore, MgbaCore};
use crate::homebrew_fixture::build_homebrew_rom;

fn booted(rom: &[u8]) -> MgbaCore {
    let mut core = MgbaCore::new(44_100).expect("create MgbaCore");
    core.load_rom(rom).expect("load game");
    core
}

/// The loudest sample and how many samples were heard.
fn listen(core: &mut MgbaCore) -> (u16, usize) {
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
    let (loudest, _) = listen(&mut booted(&build_tone_rom()));
    assert!(loudest > 1_000, "loudest sample was {loudest}");
}

#[test]
fn silence_stays_silent() {
    let (loudest, heard) = listen(&mut booted(&build_homebrew_rom()));
    assert!(heard > 0, "no samples arrived");
    assert_eq!(loudest, 0);
}

// Offsets into mGBA's state, in 64-bit words.
const RENDERED_SAMPLES: std::ops::Range<usize> = 0x390 / 8..0x3D0 / 8;
const WORK_RAM: usize = 0x2_1000 / 8;

#[test]
fn a_moment_from_the_silent_build_loads_and_is_heard() {
    let mut playing = booted(&build_tone_rom());
    // Frame 20 is saved mid-wave, so its samples differ between the two builds.
    for _ in 0..20 {
        playing.step_frame().expect("step frame");
    }
    let mut old = playing.save_state().expect("save state");
    let rendered = old.0[RENDERED_SAMPLES].to_vec();
    // The silent build rendered at volume 0, so its samples are all zero.
    old.0[RENDERED_SAMPLES].fill(0);
    old.0[WORK_RAM] = 0x5A;

    let mut core = booted(&build_tone_rom());
    core.load_state(&old).expect("load the old moment");
    let mut memory = [0];
    core.read_work_ram(EWRAM, &mut memory).expect("read memory");
    assert_eq!(memory, [0x5A]);
    let (loudest, _) = listen(&mut core);
    assert!(loudest > 1_000, "loudest sample was {loudest}");
    assert_ne!(rendered, old.0[RENDERED_SAMPLES], "nothing to silence");
}
