use crate::scenarios::spec::parse_scenario;

#[test]
fn parses_yaml_and_json_specs_with_all_step_kinds() {
    let yaml = r#"
name: homebrew-key-a
max_frames: 120
setup:
  wait_frames: 2
  battery_save_hex: "a500"
steps:
  - wait_frames: 10
  - capture_frame:
      label: boot_red
  - assert:
      kind: screenshot_matches
      label: boot_red
      expected_pixel:
        x: 0
        y: 0
        rgba: [255, 0, 0, 255]
  - input:
      keys: [A]
      frames: 5
  - assert:
      kind: wram_equals
      address: 0x02000000
      expected: [1, 2]
  - assert:
      kind: game_state
      expression: "party[0].hp > 0"
"#;
    let from_yaml = parse_scenario(yaml).expect("valid yaml spec");
    assert_eq!(from_yaml.name, "homebrew-key-a");
    assert_eq!(from_yaml.max_frames, 120);
    assert_eq!(from_yaml.steps.len(), 6);

    let json = serde_json::to_string(&from_yaml).expect("serialize spec to json");
    let from_json = parse_scenario(&json).expect("valid json spec");
    assert_eq!(from_json, from_yaml);
}

#[test]
fn rejects_invalid_specs_fail_closed() {
    let cases = [
        ("empty input", ""),
        (
            "unknown field",
            "name: x\nsteps:\n  - wait_frames: 1\nextra: true\n",
        ),
        ("empty name", "name: \"   \"\nsteps:\n  - wait_frames: 1\n"),
        ("empty steps", "name: x\nsteps: []\n"),
        (
            "zero max_frames",
            "name: x\nmax_frames: 0\nsteps:\n  - wait_frames: 1\n",
        ),
        (
            "excessive max_frames",
            "name: x\nmax_frames: 999999\nsteps:\n  - wait_frames: 1\n",
        ),
        (
            "screenshot_matches without expectation",
            "name: x\nsteps:\n  - assert:\n      kind: screenshot_matches\n",
        ),
        (
            "pixel out of bounds",
            "name: x\nsteps:\n  - assert:\n      kind: screenshot_matches\n      expected_pixel:\n        x: 240\n        y: 0\n        rgba: [0, 0, 0, 255]\n",
        ),
        (
            "invalid sha256 length",
            "name: x\nsteps:\n  - assert:\n      kind: screenshot_matches\n      expected_sha256: deadbeef\n",
        ),
        (
            "odd battery_save_hex",
            "name: x\nsetup:\n  battery_save_hex: \"abc\"\nsteps:\n  - wait_frames: 1\n",
        ),
        (
            "empty wram_equals",
            "name: x\nsteps:\n  - assert:\n      kind: wram_equals\n      address: 0x02000000\n      expected: []\n",
        ),
    ];
    for (label, raw) in cases {
        assert!(parse_scenario(raw).is_err(), "{label} must be rejected");
    }
}

#[test]
fn accepts_full_size_hex_encoded_battery_save() {
    let save_hex = "5a".repeat(crate::scenarios::spec::MAX_SAVE_HEX_BYTES);
    let yaml = format!(
        "name: max-save\nmax_frames: 10\nsetup:\n  battery_save_hex: \"{save_hex}\"\nsteps:\n  - wait_frames: 1\n"
    );
    let spec = parse_scenario(&yaml).expect("256 KiB hex-encoded save must fit spec budget");
    assert_eq!(
        spec.setup
            .as_ref()
            .and_then(|s| s.battery_save_hex.as_ref())
            .map(String::len),
        Some(crate::scenarios::spec::MAX_SAVE_HEX_BYTES * 2)
    );
}
