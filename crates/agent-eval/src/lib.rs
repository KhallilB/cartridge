//! Reads the agent test tasks and grades what an agent left behind.

pub mod grade;
pub mod suite;

pub type Result<T> = std::result::Result<T, String>;
