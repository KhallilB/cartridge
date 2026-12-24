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

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde_json::json;

use crate::emulator::test_rom::{build_battery_rom, SAVED_BYTE};
use crate::emulator::MgbaCore;
use crate::homebrew_fixture::{build_homebrew_rom, rom_sha256_hex, EXPECTED_SHA256};
use crate::mcp::gateway::McpGateway;
use crate::mcp::protocol::JsonRpcRequest;
use crate::persistence::battery_saves::{BatterySaveStore, StoredSave};
use crate::persistence::store::ProjectStore;
use crate::runtime::events::EventBus;
use crate::runtime::registry::{CallerKind, CommandContext, CommandRegistry};
use crate::runtime::writer::ProjectWriter;
use crate::scenarios::commands::register_scenario_commands;
use crate::scenarios::runner::run_scenario;
use crate::scenarios::spec::ScenarioStatus;

#[test]
fn homebrew_fixture_passes_red_then_key_a_green_with_sha256_evidence() {
    let rom = build_homebrew_rom();
    let sha = rom_sha256_hex(&rom);
    assert_eq!(sha, EXPECTED_SHA256);

    let probe = parse_scenario(
        r#"
name: probe-green
max_frames: 60
steps:
  - wait_frames: 15
  - capture_frame:
      label: boot_red
  - input:
      keys: [A]
      frames: 10
  - capture_frame:
      label: key_a_green
"#,
    )
    .expect("probe spec");
    let mut core = MgbaCore::new(0).expect("mgba core");
    let probe_report = run_scenario(&mut core, &rom, sha.clone(), &probe, None).expect("probe run");
    assert_eq!(probe_report.status, ScenarioStatus::Pass);
    assert_eq!(probe_report.captures.len(), 2);
    assert_eq!(probe_report.captures[0].pixel_0_0_rgba, [255, 0, 0, 255]);
    assert_eq!(probe_report.captures[1].pixel_0_0_rgba, [0, 255, 0, 255]);
    let green_sha = probe_report.captures[1].frame_sha256.clone();

    let yaml = format!(
        r#"
name: homebrew-key-a-assert
max_frames: 60
steps:
  - wait_frames: 15
  - assert:
      kind: screenshot_matches
      label: boot_red
      expected_pixel:
        x: 0
        y: 0
        rgba: [255, 0, 0, 255]
  - input:
      keys: [A]
      frames: 10
  - assert:
      kind: screenshot_matches
      label: key_a_green
      expected_sha256: "{green_sha}"
      expected_pixel:
        x: 120
        y: 80
        rgba: [0, 255, 0, 255]
"#
    );
    let spec = parse_scenario(&yaml).expect("assert spec");
    let mut core2 = MgbaCore::new(0).expect("mgba core 2");
    let report = run_scenario(&mut core2, &rom, sha, &spec, None).expect("assert run");
    assert_eq!(report.status, ScenarioStatus::Pass);
    assert_eq!(report.artifact_sha256, EXPECTED_SHA256);
    assert_eq!(report.frames_executed, 25);
    assert!(!report.timed_out);
    assert_eq!(report.assertions.len(), 2);
    assert!(report
        .assertions
        .iter()
        .all(|a| a.status == ScenarioStatus::Pass));
}

#[test]
fn mismatched_screenshot_reports_fail() {
    let rom = build_homebrew_rom();
    let sha = rom_sha256_hex(&rom);
    let spec = parse_scenario(
        r#"
name: wrong-color
max_frames: 30
steps:
  - wait_frames: 15
  - assert:
      kind: screenshot_matches
      expected_pixel:
        x: 0
        y: 0
        rgba: [0, 0, 255, 255]
"#,
    )
    .expect("spec");
    let mut core = MgbaCore::new(0).expect("mgba core");
    let report = run_scenario(&mut core, &rom, sha, &spec, None).expect("run");
    assert_eq!(report.status, ScenarioStatus::Fail);
    assert!(!report.timed_out);
    assert_eq!(report.assertions[0].status, ScenarioStatus::Fail);
}

#[test]
fn game_state_assertion_reports_unsupported_not_pass() {
    let rom = build_homebrew_rom();
    let sha = rom_sha256_hex(&rom);
    let spec = parse_scenario(
        r#"
name: unverified-state
max_frames: 30
steps:
  - wait_frames: 5
  - assert:
      kind: game_state
      expression: "party[0].hp > 0"
"#,
    )
    .expect("spec");
    let mut core = MgbaCore::new(0).expect("mgba core");
    let report = run_scenario(&mut core, &rom, sha, &spec, None).expect("run");
    assert_eq!(report.status, ScenarioStatus::Unsupported);
    assert_eq!(report.assertions[0].status, ScenarioStatus::Unsupported);
}

#[test]
fn exceeding_max_frames_aborts_deterministically_with_timeout_fail() {
    let rom = build_homebrew_rom();
    let sha = rom_sha256_hex(&rom);
    let spec = parse_scenario(
        r#"
name: budget-guard
max_frames: 10
steps:
  - wait_frames: 6
  - capture_frame:
      label: before_timeout
  - wait_frames: 10
"#,
    )
    .expect("spec");
    let mut core = MgbaCore::new(0).expect("mgba core");
    let report = run_scenario(&mut core, &rom, sha, &spec, None).expect("run");
    assert_eq!(report.status, ScenarioStatus::Fail);
    assert!(report.timed_out);
    assert_eq!(report.frames_executed, 6);
    assert_eq!(report.captures.len(), 1);
    assert!(report
        .diagnostic
        .as_deref()
        .is_some_and(|d| d.contains("max_frames")));
}

#[test]
fn scenario_save_sandbox_does_not_touch_project_battery_save() {
    let dir =
        std::env::temp_dir().join(format!("cartridge-scenario-sandbox-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let saves = BatterySaveStore::open(&dir).expect("open saves");
    let rom = build_battery_rom(b"CHB0");
    let sha = rom_sha256_hex(&rom);
    let spec = parse_scenario(
        r#"
name: battery-write-sandbox
max_frames: 30
setup:
  battery_save_hex: "5a"
steps:
  - wait_frames: 2
  - assert:
      kind: wram_equals
      address: 0x02000000
      expected: [0x5A]
  - input:
      keys: [A]
      frames: 5
"#,
    )
    .expect("spec");
    let mut core = MgbaCore::new(0).expect("mgba core");
    let report = run_scenario(&mut core, &rom, sha, &spec, None).expect("run");
    assert_eq!(report.status, ScenarioStatus::Pass);
    assert_eq!(SAVED_BYTE, 0x5A);
    assert_eq!(saves.read("p1"), Ok(StoredSave::Missing));
    let _ = fs::remove_dir_all(&dir);
}

fn temp_dir(tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let p = std::env::temp_dir().join(format!(
        "cartridge-scn-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

#[tokio::test]
async fn scenario_run_and_result_work_via_registry_and_mcp() {
    let dir = temp_dir("mcp");
    let store = ProjectStore::open_unchecked(&dir).expect("open store");
    let events = EventBus::default();
    let writer = ProjectWriter::spawn(store, events.clone()).expect("spawn writer");
    let rom = build_homebrew_rom();
    writer
        .create_project("p1", "HB", &rom)
        .await
        .expect("create project");

    let mut reg = CommandRegistry::new();
    register_scenario_commands(&mut reg).expect("register scenarios");
    let reg = Arc::new(reg);

    let gateway = McpGateway::new(
        Arc::clone(&reg),
        writer.clone(),
        events.clone(),
        Arc::new(RwLock::new(BTreeSet::new())),
        Duration::from_secs(10),
    );
    let tools = gateway.list_tools().expect("list tools");
    assert!(tools.iter().any(|t| t.name == "scenario_run"));
    assert!(tools.iter().any(|t| t.name == "scenario_result"));

    let spec = r#"
name: mcp-homebrew
max_frames: 40
steps:
  - wait_frames: 15
  - assert:
      kind: screenshot_matches
      expected_pixel:
        x: 0
        y: 0
        rgba: [255, 0, 0, 255]
"#;
    let run_resp = gateway
        .handle_request(
            JsonRpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(1)),
                method: "tools/call".into(),
                params: Some(json!({
                    "name": "scenario_run",
                    "arguments": { "project_id": "p1", "spec": spec }
                })),
            },
            "test-agent".into(),
        )
        .await
        .expect("response");
    let result_val = run_resp.result.expect("tool result");
    assert_eq!(result_val["isError"], false);
    let text = result_val["content"][0]["text"]
        .as_str()
        .expect("text content");
    let structured: serde_json::Value = serde_json::from_str(text).expect("parse report json");
    assert_eq!(structured["status"], "PASS");
    assert_eq!(structured["artifact_sha256"], EXPECTED_SHA256);
    let run_id = structured["run_id"].as_str().expect("run_id").to_string();

    let ctx = CommandContext {
        caller: CallerKind::Ui,
        active_capabilities: BTreeSet::new(),
        writer,
        events,
    };
    let fetched = reg
        .dispatch("scenario_result", json!({ "run_id": run_id }), &ctx)
        .await
        .expect("fetch result");
    assert_eq!(fetched["status"], "PASS");
    assert_eq!(fetched["run_id"], structured["run_id"]);

    let missing = reg
        .dispatch("scenario_result", json!({ "run_id": "scn-missing" }), &ctx)
        .await
        .expect_err("missing run_id must fail");
    assert_eq!(missing.code(), "NOT_FOUND");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cooperative_cancellation_stops_runner_promptly() {
    struct CancellingCore {
        inner: MgbaCore,
        steps: u32,
        cancel_at: u32,
        cancel: Arc<AtomicBool>,
    }

    impl crate::emulator::EmulatorCore for CancellingCore {
        fn load_rom(&mut self, rom: &[u8]) -> Result<(), crate::emulator::EmulatorError> {
            self.inner.load_rom(rom)
        }
        fn step_frame(&mut self) -> Result<(), crate::emulator::EmulatorError> {
            self.inner.step_frame()?;
            self.steps += 1;
            if self.steps >= self.cancel_at {
                self.cancel.store(true, Ordering::Relaxed);
            }
            Ok(())
        }
        fn set_keys(&mut self, keys: u16) {
            self.inner.set_keys(keys);
        }
        fn read_frame_rgba(&self, out: &mut [u8]) -> Result<usize, crate::emulator::EmulatorError> {
            self.inner.read_frame_rgba(out)
        }
        fn sample_rate(&self) -> u32 {
            self.inner.sample_rate()
        }
        fn drain_audio(&mut self, out: &mut [i16]) -> usize {
            self.inner.drain_audio(out)
        }
        fn core_version(&self) -> String {
            self.inner.core_version()
        }
        fn save_state(
            &mut self,
        ) -> Result<crate::emulator::CoreState, crate::emulator::EmulatorError> {
            self.inner.save_state()
        }
        fn load_state(
            &mut self,
            s: &crate::emulator::CoreState,
        ) -> Result<(), crate::emulator::EmulatorError> {
            self.inner.load_state(s)
        }
        fn battery_save(&mut self) -> Option<Vec<u8>> {
            self.inner.battery_save()
        }
        fn load_battery_save(&mut self, save: &[u8]) -> Result<(), crate::emulator::EmulatorError> {
            self.inner.load_battery_save(save)
        }
        fn rewind(
            &mut self,
            _: &crate::emulator::CoreState,
            _: Option<&[u8]>,
        ) -> Result<(), crate::emulator::EmulatorError> {
            Ok(())
        }
        fn read_work_ram(
            &mut self,
            addr: u32,
            out: &mut [u8],
        ) -> Result<(), crate::emulator::EmulatorError> {
            self.inner.read_work_ram(addr, out)
        }
    }

    let rom = build_homebrew_rom();
    let sha = rom_sha256_hex(&rom);
    let spec = parse_scenario("name: cancel-test\nmax_frames: 600\nsteps:\n  - wait_frames: 500\n")
        .expect("spec");
    let cancel = Arc::new(AtomicBool::new(false));
    let mut core = CancellingCore {
        inner: MgbaCore::new(0).expect("mgba core"),
        steps: 0,
        cancel_at: 3,
        cancel: Arc::clone(&cancel),
    };
    let report = run_scenario(&mut core, &rom, sha, &spec, Some(&cancel)).expect("run");
    assert_eq!(report.status, ScenarioStatus::Fail);
    assert!(!report.timed_out);
    assert_eq!(report.frames_executed, 3);
    assert!(report
        .diagnostic
        .as_deref()
        .is_some_and(|d| d.contains("cancelled")));
}
