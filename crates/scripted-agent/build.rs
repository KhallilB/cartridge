//! Cargo doesn't build a dependency's programs for tests, but it always builds this one.
//! So this build script is also the stand-in: it plays a script, or copies itself for tests.

#[path = "src/play.rs"]
mod play;

use std::path::PathBuf;
use std::{env, fs};

fn main() {
    if let Some(script) = env::var_os("SCRIPTED_AGENT") {
        return play::play(script.as_ref());
    }
    let folder = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let program = folder.join(format!("scripted-agent{}", env::consts::EXE_SUFFIX));
    // macOS stops a signed program that was overwritten in place.
    let _ = fs::remove_file(&program);
    fs::copy(env::current_exe().expect("this program"), &program).expect("copy");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/play.rs");
    println!(
        "cargo:rustc-env=SCRIPTED_AGENT_PROGRAM={}",
        program.display()
    );
}
