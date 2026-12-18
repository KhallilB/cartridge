use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};

use crate::emulator::{EmulatorCore, EmulatorError, FRAME_RGBA_BYTES, GBA_HEIGHT, GBA_WIDTH};
use crate::scenarios::spec::{
    decode_hex, keys_to_mask, AssertStep, AssertionResult, FrameEvidence, PixelExpectation,
    ScenarioReport, ScenarioSpec, ScenarioStatus, ScenarioStep,
};

/// Ephemeral temp directory isolating scenario battery saves from project playthrough saves.
struct SaveSandbox(PathBuf);

impl SaveSandbox {
    fn create() -> Result<Self, EmulatorError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("cartridge-scn-save-{}-{id}", std::process::id()));
        fs::create_dir_all(&path)
            .map_err(|_| EmulatorError::InitFailed("failed to create scenario save sandbox"))?;
        Ok(Self(path))
    }

    fn write_save(&self, bytes: &[u8]) -> Result<(), EmulatorError> {
        fs::write(self.0.join("sandbox.sav"), bytes).map_err(|_| EmulatorError::SaveRejected)
    }
}

impl Drop for SaveSandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn run_scenario(
    core: &mut dyn EmulatorCore,
    rom_bytes: &[u8],
    artifact_sha256: String,
    spec: &ScenarioSpec,
) -> Result<ScenarioReport, EmulatorError> {
    let sandbox = SaveSandbox::create()?;
    core.load_rom(rom_bytes)?;
    let mut report = ScenarioReport {
        run_id: String::new(),
        scenario_name: spec.name.clone(),
        status: ScenarioStatus::Pass,
        artifact_sha256,
        core_version: core.core_version(),
        frames_executed: 0,
        max_frames: spec.max_frames,
        timed_out: false,
        diagnostic: None,
        captures: Vec::new(),
        assertions: Vec::new(),
    };

    if let Some(setup) = &spec.setup {
        if let Some(hex) = &setup.battery_save_hex {
            let bytes = decode_hex(hex).map_err(|_| EmulatorError::SaveRejected)?;
            sandbox.write_save(&bytes)?;
            core.load_battery_save(&bytes)?;
        }
        if !advance_frames(core, setup.wait_frames, &mut report, "setup")? {
            return Ok(report);
        }
    }

    let mut rgba = vec![0u8; FRAME_RGBA_BYTES];
    for (idx, step) in spec.steps.iter().enumerate() {
        match step {
            ScenarioStep::WaitFrames(n) => {
                if !advance_frames(core, *n, &mut report, &format!("step {idx}"))? {
                    return Ok(report);
                }
            }
            ScenarioStep::Input(input) => {
                core.set_keys(keys_to_mask(&input.keys));
                if !advance_frames(core, input.frames, &mut report, &format!("step {idx}"))? {
                    return Ok(report);
                }
            }
            ScenarioStep::CaptureFrame(cap) => {
                let ev =
                    capture_evidence(core, &mut rgba, cap.label.clone(), report.frames_executed)?;
                report.captures.push(ev);
            }
            ScenarioStep::Assert(assertion) => {
                let res = eval_assertion(core, &mut rgba, idx, report.frames_executed, assertion)?;
                report.assertions.push(res);
            }
        }
    }

    if let Some(save) = core.battery_save() {
        sandbox.write_save(&save)?;
    }

    report.status = final_status(&report.assertions);
    if report.status == ScenarioStatus::Unsupported {
        report.diagnostic =
            Some("one or more assertions are unsupported in game-agnostic mode".into());
    }
    Ok(report)
}

fn advance_frames(
    core: &mut dyn EmulatorCore,
    count: u32,
    report: &mut ScenarioReport,
    context: &str,
) -> Result<bool, EmulatorError> {
    let projected = report.frames_executed.checked_add(count);
    if projected.is_none_or(|total| total > report.max_frames) {
        report.status = ScenarioStatus::Fail;
        report.timed_out = true;
        report.diagnostic = Some(format!(
            "{context}: requested {count} frames exceeds max_frames budget of {} (executed {})",
            report.max_frames, report.frames_executed
        ));
        return Ok(false);
    }
    for _ in 0..count {
        core.step_frame()?;
        report.frames_executed += 1;
    }
    Ok(true)
}

fn pixel_at(rgba: &[u8], x: usize, y: usize) -> [u8; 4] {
    let offset = y
        .saturating_mul(GBA_WIDTH)
        .saturating_add(x)
        .saturating_mul(4);
    rgba.get(offset..offset + 4)
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
        .unwrap_or([0, 0, 0, 0])
}

fn capture_evidence(
    core: &dyn EmulatorCore,
    rgba: &mut [u8],
    label: String,
    frame_index: u32,
) -> Result<FrameEvidence, EmulatorError> {
    let written = core.read_frame_rgba(rgba)?;
    let frame = rgba.get(..written).unwrap_or(&[]);
    Ok(FrameEvidence {
        label,
        frame_index,
        width: GBA_WIDTH,
        height: GBA_HEIGHT,
        frame_bytes: written,
        frame_sha256: format!("{:x}", Sha256::digest(frame)),
        pixel_0_0_rgba: pixel_at(frame, 0, 0),
    })
}

fn eval_assertion(
    core: &mut dyn EmulatorCore,
    rgba: &mut [u8],
    step_index: usize,
    frame_index: u32,
    step: &AssertStep,
) -> Result<AssertionResult, EmulatorError> {
    let (kind, status, detail, frame_evidence) = match step {
        AssertStep::ScreenshotMatches {
            label,
            expected_sha256,
            expected_pixel,
        } => {
            let ev_label = label
                .clone()
                .unwrap_or_else(|| format!("assert_step_{step_index}"));
            let ev = capture_evidence(core, rgba, ev_label, frame_index)?;
            let mut mismatches = Vec::new();
            if let Some(exp_sha) = expected_sha256 {
                if !ev.frame_sha256.eq_ignore_ascii_case(exp_sha) {
                    mismatches.push(format!(
                        "sha256 expected {}, got {}",
                        exp_sha.to_ascii_lowercase(),
                        ev.frame_sha256
                    ));
                }
            }
            if let Some(PixelExpectation { x, y, rgba: exp }) = expected_pixel {
                let actual = pixel_at(rgba, *x, *y);
                if actual != *exp {
                    mismatches.push(format!("pixel ({x},{y}) expected {exp:?}, got {actual:?}"));
                }
            }
            let (st, msg) = if mismatches.is_empty() {
                (ScenarioStatus::Pass, "screenshot matched".into())
            } else {
                (ScenarioStatus::Fail, mismatches.join("; "))
            };
            ("screenshot_matches", st, msg, Some(ev))
        }
        AssertStep::WramEquals { address, expected } => {
            let mut actual = vec![0u8; expected.len()];
            let (st, msg) = match core.read_work_ram(*address, &mut actual) {
                Ok(()) if actual == *expected => {
                    (ScenarioStatus::Pass, format!("WRAM 0x{address:08X} matched"))
                }
                Ok(()) => (
                    ScenarioStatus::Fail,
                    format!("WRAM 0x{address:08X} expected {expected:?}, got {actual:?}"),
                ),
                Err(e) => (ScenarioStatus::Fail, e.to_string()),
            };
            ("wram_equals", st, msg, None)
        }
        AssertStep::GameState { expression } => (
            "game_state",
            ScenarioStatus::Unsupported,
            format!("unverified game-state assertion '{expression}' is unsupported in game-agnostic runner"),
            None,
        ),
    };
    Ok(AssertionResult {
        step_index,
        kind: kind.into(),
        status,
        detail,
        frame_evidence,
    })
}

fn final_status(assertions: &[AssertionResult]) -> ScenarioStatus {
    if assertions.iter().any(|a| a.status == ScenarioStatus::Fail) {
        ScenarioStatus::Fail
    } else if assertions
        .iter()
        .any(|a| a.status == ScenarioStatus::Unsupported)
    {
        ScenarioStatus::Unsupported
    } else {
        ScenarioStatus::Pass
    }
}
