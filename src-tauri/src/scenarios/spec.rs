use std::fmt;

use serde::{Deserialize, Serialize};

use crate::emulator::service::MAX_WRAM_READ_BYTES;
use crate::emulator::{
    GBA_HEIGHT, GBA_KEY_A, GBA_KEY_B, GBA_KEY_DOWN, GBA_KEY_L, GBA_KEY_LEFT, GBA_KEY_R,
    GBA_KEY_RIGHT, GBA_KEY_SELECT, GBA_KEY_START, GBA_KEY_UP, GBA_WIDTH,
};

pub const DEFAULT_MAX_FRAMES: u32 = 600;
pub const MAX_ALLOWED_FRAMES: u32 = 36_000;
pub const MAX_SAVE_HEX_BYTES: usize = 256 * 1024;
pub const MAX_SCENARIO_SPEC_BYTES: usize = MAX_SAVE_HEX_BYTES * 2 + 64 * 1024;
pub const MAX_SCENARIO_STEPS: usize = 512;
const MAX_NAME_LEN: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecError(pub String);

impl fmt::Display for SpecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SpecError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum GbaKey {
    A,
    B,
    Select,
    Start,
    Right,
    Left,
    Up,
    Down,
    R,
    L,
}

impl GbaKey {
    pub const fn bit(self) -> u16 {
        match self {
            Self::A => GBA_KEY_A,
            Self::B => GBA_KEY_B,
            Self::Select => GBA_KEY_SELECT,
            Self::Start => GBA_KEY_START,
            Self::Right => GBA_KEY_RIGHT,
            Self::Left => GBA_KEY_LEFT,
            Self::Up => GBA_KEY_UP,
            Self::Down => GBA_KEY_DOWN,
            Self::R => GBA_KEY_R,
            Self::L => GBA_KEY_L,
        }
    }
}

pub fn keys_to_mask(keys: &[GbaKey]) -> u16 {
    keys.iter().fold(0u16, |mask, key| mask | key.bit())
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScenarioSpec {
    pub name: String,
    #[serde(default = "default_max_frames")]
    pub max_frames: u32,
    #[serde(default)]
    pub setup: Option<ScenarioSetup>,
    pub steps: Vec<ScenarioStep>,
}

fn default_max_frames() -> u32 {
    DEFAULT_MAX_FRAMES
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScenarioSetup {
    #[serde(default)]
    pub battery_save_hex: Option<String>,
    #[serde(default)]
    pub wait_frames: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ScenarioStep {
    WaitFrames(u32),
    Input(InputStep),
    CaptureFrame(CaptureStep),
    Assert(AssertStep),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InputStep {
    pub keys: Vec<GbaKey>,
    #[serde(default)]
    pub frames: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureStep {
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PixelExpectation {
    pub x: usize,
    pub y: usize,
    pub rgba: [u8; 4],
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AssertStep {
    ScreenshotMatches {
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        expected_sha256: Option<String>,
        #[serde(default)]
        expected_pixel: Option<PixelExpectation>,
    },
    WramEquals {
        address: u32,
        expected: Vec<u8>,
    },
    GameState {
        expression: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ScenarioStatus {
    Pass,
    Fail,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameEvidence {
    pub label: String,
    pub frame_index: u32,
    pub width: usize,
    pub height: usize,
    pub frame_bytes: usize,
    pub frame_sha256: String,
    pub pixel_0_0_rgba: [u8; 4],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssertionResult {
    pub step_index: usize,
    pub kind: String,
    pub status: ScenarioStatus,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_evidence: Option<FrameEvidence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScenarioReport {
    pub run_id: String,
    pub scenario_name: String,
    pub status: ScenarioStatus,
    pub artifact_sha256: String,
    pub core_version: String,
    pub frames_executed: u32,
    pub max_frames: u32,
    pub timed_out: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<String>,
    pub captures: Vec<FrameEvidence>,
    pub assertions: Vec<AssertionResult>,
}

pub fn parse_scenario(raw: &str) -> Result<ScenarioSpec, SpecError> {
    if raw.trim().is_empty() {
        return Err(SpecError("scenario spec is empty".into()));
    }
    if raw.len() > MAX_SCENARIO_SPEC_BYTES {
        return Err(SpecError(format!(
            "scenario spec exceeds {MAX_SCENARIO_SPEC_BYTES} bytes"
        )));
    }
    let spec: ScenarioSpec = serde_saphyr::from_str(raw)
        .map_err(|e| SpecError(format!("invalid scenario spec: {e}")))?;
    validate_spec(&spec)?;
    Ok(spec)
}

fn validate_spec(spec: &ScenarioSpec) -> Result<(), SpecError> {
    let name = spec.name.trim();
    if name.is_empty() || name.len() > MAX_NAME_LEN {
        return Err(SpecError(format!(
            "scenario name must be 1..={MAX_NAME_LEN} chars"
        )));
    }
    if spec.max_frames == 0 || spec.max_frames > MAX_ALLOWED_FRAMES {
        return Err(SpecError(format!(
            "max_frames must be in 1..={MAX_ALLOWED_FRAMES}"
        )));
    }
    if spec.steps.is_empty() || spec.steps.len() > MAX_SCENARIO_STEPS {
        return Err(SpecError(format!(
            "steps must contain 1..={MAX_SCENARIO_STEPS} entries"
        )));
    }
    if let Some(hex) = spec
        .setup
        .as_ref()
        .and_then(|s| s.battery_save_hex.as_deref())
    {
        let bytes = decode_hex(hex)?;
        if bytes.is_empty() || bytes.len() > MAX_SAVE_HEX_BYTES {
            return Err(SpecError(format!(
                "battery_save_hex must decode to 1..={MAX_SAVE_HEX_BYTES} bytes"
            )));
        }
    }
    for (idx, step) in spec.steps.iter().enumerate() {
        validate_step(idx, step)?;
    }
    Ok(())
}

fn validate_step(idx: usize, step: &ScenarioStep) -> Result<(), SpecError> {
    match step {
        ScenarioStep::WaitFrames(_) | ScenarioStep::Input(_) => Ok(()),
        ScenarioStep::CaptureFrame(c) => {
            if c.label.trim().is_empty() || c.label.len() > MAX_NAME_LEN {
                return Err(SpecError(format!(
                    "step {idx}: capture_frame label must be 1..={MAX_NAME_LEN} chars"
                )));
            }
            Ok(())
        }
        ScenarioStep::Assert(AssertStep::ScreenshotMatches {
            label,
            expected_sha256,
            expected_pixel,
        }) => {
            if let Some(l) = label {
                if l.trim().is_empty() || l.len() > MAX_NAME_LEN {
                    return Err(SpecError(format!(
                        "step {idx}: screenshot_matches label must be 1..={MAX_NAME_LEN} chars"
                    )));
                }
            }
            if expected_sha256.is_none() && expected_pixel.is_none() {
                return Err(SpecError(format!(
                    "step {idx}: screenshot_matches requires expected_sha256 or expected_pixel"
                )));
            }
            if let Some(sha) = expected_sha256 {
                if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(SpecError(format!(
                        "step {idx}: expected_sha256 must be 64 hex chars"
                    )));
                }
            }
            if let Some(px) = expected_pixel {
                if px.x >= GBA_WIDTH || px.y >= GBA_HEIGHT {
                    return Err(SpecError(format!(
                        "step {idx}: expected_pixel ({}, {}) out of bounds ({GBA_WIDTH}x{GBA_HEIGHT})",
                        px.x, px.y
                    )));
                }
            }
            Ok(())
        }
        ScenarioStep::Assert(AssertStep::WramEquals { expected, .. }) => {
            if expected.is_empty() || expected.len() > MAX_WRAM_READ_BYTES {
                return Err(SpecError(format!(
                    "step {idx}: wram_equals expected length must be 1..={MAX_WRAM_READ_BYTES}"
                )));
            }
            Ok(())
        }
        ScenarioStep::Assert(AssertStep::GameState { expression }) => {
            if expression.trim().is_empty() {
                return Err(SpecError(format!(
                    "step {idx}: game_state expression must be non-empty"
                )));
            }
            Ok(())
        }
    }
}

pub(crate) fn decode_hex(hex: &str) -> Result<Vec<u8>, SpecError> {
    let trimmed = hex.trim();
    if !trimmed.len().is_multiple_of(2) {
        return Err(SpecError("hex string must have even length".into()));
    }
    let mut out = Vec::with_capacity(trimmed.len() / 2);
    for pair in trimmed.as_bytes().as_chunks::<2>().0 {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_nibble(b: u8) -> Result<u8, SpecError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(SpecError(format!("invalid hex byte: 0x{b:02X}"))),
    }
}
