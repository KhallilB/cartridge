use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

#[test]
fn plays_a_script_as_a_program() {
    let script = Path::new(env!("CARGO_TARGET_TMPDIR")).join("hello.json");
    let steps = r#"[{ "expect": "go" }, { "print": ["hello"] }, { "exit": 3 }]"#;
    std::fs::write(&script, steps).expect("script");
    let mut program = Command::new(scripted_agent::PROGRAM)
        .env("SCRIPTED_AGENT", &script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start");
    let mut input = program.stdin.take().expect("input");
    input.write_all(b"wait\ngo\n").expect("send");

    let output = program.wait_with_output().expect("exit");

    assert_eq!(output.status.code(), Some(3));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "hello\n");
}
