//! Plays made-up games and moments for `ios/scripts/check-moments.sh`.
//! `ios/CartridgeKit/Sources/moment-probe/main.swift` takes the same `write` and `play`.

use std::{env, error::Error, fs, path::Path};

use cartridge_lib::emulator::moment::Moment;
use cartridge_lib::emulator::test_rom::build_battery_rom;
use cartridge_lib::emulator::{CoreState, EmulatorCore, MgbaCore, FRAME_RGBA_BYTES, GBA_KEY_A};
use cartridge_lib::homebrew_fixture::build_homebrew_rom;
use cartridge_lib::play_test_fixture::{build_play_test_game, GAME_CODE};
use sha2::{Digest, Sha256};

/// 1 January 2026, so the game's clock is the same in every run.
const CLOCK: i64 = 1_767_225_600;

type Outcome<T> = Result<T, Box<dyn Error>>;

fn main() -> Outcome<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["games", folder] => games(Path::new(folder)),
        ["write", game, out] => write(&fs::read(game)?, out),
        ["play", game, moment] => play(&fs::read(game)?, &fs::read(moment)?),
        _ => Err(
            "usage: moment_probe games <dir> | write <game> <out> | play <game> <moment>".into(),
        ),
    }
}

fn games(folder: &Path) -> Outcome<()> {
    for (name, game) in [
        ("homebrew", build_homebrew_rom()),
        ("battery", build_battery_rom(b"CHB0")),
        ("flash", build_battery_rom(&GAME_CODE)),
        ("play-test", build_play_test_game()),
    ] {
        fs::write(folder.join(name), game)?;
    }
    Ok(())
}

fn started(game: &[u8]) -> Outcome<MgbaCore> {
    let mut core = MgbaCore::new(48_000)?;
    if game.get(0xAC..0xB0) == Some(&GAME_CODE) {
        core.fit_save_chip_and_clock(GAME_CODE);
    }
    core.pin_clock(CLOCK);
    core.load_rom(game)?;
    Ok(core)
}

/// Plays one frame and adds its sound to `sound`.
fn play_frame(core: &mut MgbaCore, frame: u32, sound: &mut Sha256) -> Outcome<()> {
    core.set_keys(if frame.is_multiple_of(7) {
        GBA_KEY_A
    } else {
        0
    });
    core.step_frame()?;
    let mut samples = [0; 4096];
    let count = core.drain_audio(&mut samples);
    for sample in &samples[..count] {
        sound.update(sample.to_le_bytes());
    }
    Ok(())
}

fn write(game: &[u8], out: &str) -> Outcome<()> {
    let mut core = started(game)?;
    for frame in 0..120 {
        play_frame(&mut core, frame, &mut Sha256::new())?;
    }
    let save = core.battery_save().unwrap_or_default();
    let state = core.save_state()?.to_bytes();
    let moment = Moment::new(Sha256::digest(game).into(), save, state);
    Ok(fs::write(out, moment.to_bytes())?)
}

fn play(game: &[u8], moment: &[u8]) -> Outcome<()> {
    let moment = Moment::from_bytes(moment)?;
    moment.fits(&Sha256::digest(game).into())?;
    let mut core = started(game)?;
    let save = (!moment.save.is_empty()).then_some(&moment.save[..]);
    core.rewind(&CoreState::from_bytes(&moment.state)?, save)?;

    let (mut pictures, mut sound) = (Sha256::new(), Sha256::new());
    let mut picture = vec![0; FRAME_RGBA_BYTES];
    for frame in 120..180 {
        play_frame(&mut core, frame, &mut sound)?;
        core.read_frame_rgba(&mut picture)?;
        pictures.update(&picture);
    }
    show("pictures", pictures);
    show(
        "state",
        Sha256::new_with_prefix(core.save_state()?.to_bytes()),
    );
    show(
        "save",
        Sha256::new_with_prefix(core.battery_save().unwrap_or_default()),
    );
    show("sound", sound);
    Ok(())
}

fn show(name: &str, hash: Sha256) {
    let digits: String = hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    println!("{name} {digits}");
}
