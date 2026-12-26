use std::array;

use crate::emulator::core::{CoreState, EmulatorError};
use crate::emulator::mgba_ffi::{built_commit, state_version};
use crate::emulator::moment::{Moment, MomentError, MAX_SAVE_BYTES, MAX_STATE_BYTES};

/// The iPhone app's tests read the same file.
const EXAMPLE: &[u8] = include_bytes!("../../../fixtures/shared/moment.bin");
const SAVE_LENGTH_AT: usize = 64;
const STATE_LENGTH_AT: usize = 68;

fn example() -> Moment {
    Moment {
        game_sha256: array::from_fn(|i| i as u8),
        mgba_commit: array::from_fn(|i| 0xA0 + i as u8),
        state_version: 7,
        save: b"a made-up save".to_vec(),
        state: b"a made-up state, not a real one".to_vec(),
    }
}

/// A moment this build made, of the example's game.
fn ours() -> Moment {
    let commit = env!("MGBA_COMMIT");
    Moment {
        mgba_commit: array::from_fn(|i| {
            u8::from_str_radix(&commit[2 * i..2 * i + 2], 16).expect("hex")
        }),
        state_version: state_version(),
        ..example()
    }
}

fn example_with_length(at: usize, length: usize) -> Vec<u8> {
    let mut bytes = EXAMPLE.to_vec();
    bytes[at..at + 4].copy_from_slice(&(length as u32).to_le_bytes());
    bytes
}

#[test]
fn the_shared_example_reads_and_writes_back_unchanged() {
    assert_eq!(Moment::from_bytes(EXAMPLE), Ok(example()));
    assert_eq!(example().to_bytes(), EXAMPLE);
}

#[test]
fn the_largest_moment_and_one_without_a_save_come_back_whole() {
    let largest = Moment {
        save: vec![0x5A; MAX_SAVE_BYTES],
        state: vec![0xA5; MAX_STATE_BYTES],
        ..example()
    };
    let without_a_save = Moment {
        save: Vec::new(),
        ..example()
    };
    for moment in [largest, without_a_save] {
        assert!(Moment::from_bytes(&moment.to_bytes()) == Ok(moment));
    }
}

#[test]
fn a_moment_cut_short_anywhere_is_refused() {
    for length in 0..EXAMPLE.len() {
        let expected = if length < 8 {
            MomentError::NotAMoment
        } else {
            MomentError::Truncated
        };
        let read = Moment::from_bytes(&EXAMPLE[..length]);
        assert_eq!(read, Err(expected), "{length} bytes");
    }
}

#[test]
fn a_running_games_state_survives_being_bytes() {
    let state = CoreState((0..5).map(|word| word * 0x0102_0304_0506_0708).collect());
    let bytes = state.to_bytes();
    assert_eq!(bytes.len(), 40);
    assert_eq!(CoreState::from_bytes(&bytes), Ok(state));
    let cut = CoreState::from_bytes(&bytes[..39]);
    assert_eq!(cut, Err(EmulatorError::StateRejected));
}

#[test]
fn missing_bytes_are_noticed_before_an_empty_state() {
    let bytes = example_with_length(STATE_LENGTH_AT, 0);
    let read = Moment::from_bytes(&bytes[..80]);
    assert_eq!(read, Err(MomentError::Truncated));
}

#[test]
fn a_size_over_the_limit_is_refused_though_its_bytes_are_missing() {
    assert_eq!((MAX_SAVE_BYTES, MAX_STATE_BYTES), (256 << 10, 1 << 20));
    for (at, length) in [
        (SAVE_LENGTH_AT, 300 * 1024),
        (SAVE_LENGTH_AT, MAX_SAVE_BYTES + 1),
        (SAVE_LENGTH_AT, u32::MAX as usize),
        (STATE_LENGTH_AT, MAX_STATE_BYTES + 1),
        (STATE_LENGTH_AT, u32::MAX as usize),
    ] {
        let read = Moment::from_bytes(&example_with_length(at, length));
        assert_eq!(read, Err(MomentError::TooLarge), "{length} at {at}");
    }
}

#[test]
fn other_files_are_not_moments() {
    let mut longer = EXAMPLE.to_vec();
    longer.push(0);
    let no_state = Moment {
        state: Vec::new(),
        ..example()
    };
    let mut newer = EXAMPLE.to_vec();
    newer[7] = b'2';
    for bytes in [longer, no_state.to_bytes(), newer, vec![0; 500]] {
        assert_eq!(Moment::from_bytes(&bytes), Err(MomentError::NotAMoment));
    }
}

#[test]
fn a_moment_only_fits_its_own_game_and_emulator() {
    let game = example().game_sha256;
    assert_eq!(ours().fits(&game), Ok(()));
    assert_eq!(ours().fits(&[9; 32]), Err(MomentError::OtherGame));
    let neither = example().fits(&[9; 32]);
    assert_eq!(neither, Err(MomentError::OtherGame), "the game comes first");

    let mut other_commit = ours();
    other_commit.mgba_commit[19] ^= 1;
    let mut other_version = ours();
    other_version.state_version += 1;
    for moment in [other_commit, other_version] {
        assert_eq!(moment.fits(&game), Err(MomentError::OtherEmulator));
    }
}

#[test]
fn the_emulator_is_built_from_the_commit_moments_name() {
    assert_eq!(built_commit(), env!("MGBA_COMMIT"));
}
