//! Runs the agent test tasks against an agent and grades the results.

pub mod grade;
pub mod outside;
pub mod run;
pub mod score;
pub mod suite;

pub type Result<T> = std::result::Result<T, String>;
