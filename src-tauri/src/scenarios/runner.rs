use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use sha2::{Digest, Sha256};

use crate::emulator::{EmulatorCore, EmulatorError, FRAME_RGBA_BYTES, GBA_HEIGHT, GBA_WIDTH};
use crate::scenarios::spec::{
    decode_hex, keys_to_mask, AssertStep, AssertionResult, FrameEvidence, PixelExpectation,
    ScenarioReport, ScenarioSpec, ScenarioStatus, ScenarioStep,
};

struct SaveSandbox(PathBuf);

impl SaveSandbox {
    fn create() -> Result<Self, EmulatorError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("cartridge-scn-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).map_err(|_| EmulatorError::InitFailed("sandbox dir failed"))?;
        Ok(Self(path))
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
    cancelled: Option<&AtomicBool>,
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
            fs::write(sandbox.0.join("sandbox.sav"), &bytes)
                .map_err(|_| EmulatorError::SaveRejected)?;
            core.load_battery_save(&bytes)?;
        }
        if !advance(core, setup.wait_frames, &mut report, "setup", cancelled)? {
            return Ok(report);
        }
    }
    let mut rgba = vec![0u8; FRAME_RGBA_BYTES];
    for (idx, step) in spec.steps.iter().enumerate() {
        let ctx = format!("step {idx}");
        if is_cancelled(cancelled, &mut report, &ctx) {
            return Ok(report);
        }
        match step {
            ScenarioStep::WaitFrames(n) if !advance(core, *n, &mut report, &ctx, cancelled)? => {
                return Ok(report);
            }
            ScenarioStep::Input(i) => {
                core.set_keys(keys_to_mask(&i.keys));
                if !advance(core, i.frames, &mut report, &ctx, cancelled)? {
                    return Ok(report);
                }
            }
            ScenarioStep::CaptureFrame(c) => {
                report.captures.push(capture(
                    core,
                    &mut rgba,
                    c.label.clone(),
                    report.frames_executed,
                )?);
            }
            ScenarioStep::Assert(a) => {
                report.assertions.push(eval_assert(
                    core,
                    &mut rgba,
                    idx,
                    report.frames_executed,
                    a,
                )?);
            }
            ScenarioStep::WaitFrames(_) => {}
        }
    }

    if let Some(save) = core.battery_save() {
        fs::write(sandbox.0.join("sandbox.sav"), &save).map_err(|_| EmulatorError::SaveRejected)?;
    }
    Ok(ScenarioReport {
        status: final_status(&report.assertions),
        diagnostic: (final_status(&report.assertions) == ScenarioStatus::Unsupported)
            .then(|| "one or more assertions are unsupported".into()),
        ..report
    })
}

fn is_cancelled(c: Option<&AtomicBool>, r: &mut ScenarioReport, ctx: &str) -> bool {
    if c.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        r.status = ScenarioStatus::Fail;
        r.diagnostic = Some(format!("{ctx}: scenario cancelled"));
        return true;
    }
    false
}

fn advance(
    core: &mut dyn EmulatorCore,
    count: u32,
    r: &mut ScenarioReport,
    ctx: &str,
    c: Option<&AtomicBool>,
) -> Result<bool, EmulatorError> {
    if r.frames_executed
        .checked_add(count)
        .is_none_or(|t| t > r.max_frames)
    {
        r.status = ScenarioStatus::Fail;
        r.timed_out = true;
        r.diagnostic = Some(format!(
            "{ctx}: requested {count} frames exceeds max_frames budget of {} (executed {})",
            r.max_frames, r.frames_executed
        ));
        return Ok(false);
    }
    for _ in 0..count {
        if is_cancelled(c, r, ctx) {
            return Ok(false);
        }
        core.step_frame()?;
        r.frames_executed += 1;
    }
    Ok(true)
}

fn pixel_at(rgba: &[u8], x: usize, y: usize) -> [u8; 4] {
    let off = y
        .saturating_mul(GBA_WIDTH)
        .saturating_add(x)
        .saturating_mul(4);
    rgba.get(off..off + 4)
        .and_then(|s| s.try_into().ok())
        .unwrap_or([0; 4])
}

fn capture(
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

fn eval_assert(
    core: &mut dyn EmulatorCore,
    rgba: &mut [u8],
    step_index: usize,
    frame_index: u32,
    step: &AssertStep,
) -> Result<AssertionResult, EmulatorError> {
    use ScenarioStatus::{Fail, Pass, Unsupported};
    let (kind, status, detail, frame_evidence) = match step {
        AssertStep::ScreenshotMatches {
            label,
            expected_sha256,
            expected_pixel,
        } => {
            let lbl = label
                .clone()
                .unwrap_or_else(|| format!("assert_step_{step_index}"));
            let ev = capture(core, rgba, lbl, frame_index)?;
            let mut bad = Vec::new();
            if let Some(sha) = expected_sha256
                .as_deref()
                .filter(|s| !ev.frame_sha256.eq_ignore_ascii_case(s))
            {
                bad.push(format!(
                    "sha256 expected {}, got {}",
                    sha.to_ascii_lowercase(),
                    ev.frame_sha256
                ));
            }
            if let Some(PixelExpectation { x, y, rgba: exp }) = expected_pixel {
                let got = pixel_at(rgba, *x, *y);
                if got != *exp {
                    bad.push(format!("pixel ({x},{y}) expected {exp:?}, got {got:?}"));
                }
            }
            let (st, msg) = if bad.is_empty() {
                (Pass, "screenshot matched".into())
            } else {
                (Fail, bad.join("; "))
            };
            ("screenshot_matches", st, msg, Some(ev))
        }
        AssertStep::WramEquals { address, expected } => {
            let mut got = vec![0u8; expected.len()];
            let (st, msg) = match core.read_work_ram(*address, &mut got) {
                Ok(()) if got == *expected => (Pass, format!("WRAM 0x{address:08X} matched")),
                Ok(()) => (
                    Fail,
                    format!("WRAM 0x{address:08X} expected {expected:?}, got {got:?}"),
                ),
                Err(e) => (Fail, e.to_string()),
            };
            ("wram_equals", st, msg, None)
        }
        AssertStep::GameState { expression } => (
            "game_state",
            Unsupported,
            format!("unverified game-state assertion '{expression}' is unsupported"),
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

fn final_status(a: &[AssertionResult]) -> ScenarioStatus {
    if a.iter().any(|x| x.status == ScenarioStatus::Fail) {
        ScenarioStatus::Fail
    } else if a.iter().any(|x| x.status == ScenarioStatus::Unsupported) {
        ScenarioStatus::Unsupported
    } else {
        ScenarioStatus::Pass
    }
}
