//! Runs the agent test tasks against Cartridge's built-in agent and grades the results.

pub mod grade;
pub mod run;
pub mod score;
pub mod suite;

pub type Result<T> = std::result::Result<T, String>;
