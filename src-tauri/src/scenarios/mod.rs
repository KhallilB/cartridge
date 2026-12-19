pub mod commands;
pub mod runner;
pub mod spec;
#[cfg(test)]
mod tests;

pub use commands::register_scenario_commands;
pub use runner::run_scenario;
pub use spec::{
    parse_scenario, AssertStep, AssertionResult, CaptureStep, FrameEvidence, GbaKey, InputStep,
    PixelExpectation, ScenarioReport, ScenarioSetup, ScenarioSpec, ScenarioStatus, ScenarioStep,
    SpecError, DEFAULT_MAX_FRAMES, MAX_ALLOWED_FRAMES,
};
