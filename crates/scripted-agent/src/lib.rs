//! A stand-in agent program for tests. It plays the JSON list of steps in the file
//! that `SCRIPTED_AGENT` names; `play.rs` lists the steps.

/// Full path of the program, `.exe` on Windows.
pub const PROGRAM: &str = env!("SCRIPTED_AGENT_PROGRAM");
