//! The key bits TypeScript, Rust and Swift share.

use cartridge_lib::emulator as keys;
use serde_json::{json, Value};

#[test]
fn the_ten_key_bits_match_the_shared_file() {
    let shared: Value = serde_json::from_str(include_str!("../../fixtures/shared/keys.json"))
        .expect("keys.json is JSON");
    let ours = json!({
        "a": keys::GBA_KEY_A,
        "b": keys::GBA_KEY_B,
        "select": keys::GBA_KEY_SELECT,
        "start": keys::GBA_KEY_START,
        "right": keys::GBA_KEY_RIGHT,
        "left": keys::GBA_KEY_LEFT,
        "up": keys::GBA_KEY_UP,
        "down": keys::GBA_KEY_DOWN,
        "r": keys::GBA_KEY_R,
        "l": keys::GBA_KEY_L,
    });
    assert_eq!(shared, ours);
}
