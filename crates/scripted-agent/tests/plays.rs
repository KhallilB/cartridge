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

#[test]
fn records_how_it_was_started() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (script, record) = (folder.join("record.json"), folder.join("record.txt"));
    let _ = std::fs::remove_file(&record);
    let step = format!(r#"{{ "record": {{ "to": {record:?}, "env": ["MADE_UP", "NOT_SET"] }} }}"#);
    let steps = format!(r#"[{step}, {step}, {{ "exit": 0 }}]"#);
    std::fs::write(&script, steps).expect("script");

    let status = Command::new(scripted_agent::PROGRAM)
        .args(["--made-up", "two words"])
        .env("SCRIPTED_AGENT", &script)
        .env("MADE_UP", "yes")
        .env_remove("NOT_SET")
        .stdin(Stdio::null())
        .status();

    assert!(status.expect("run").success());
    let line = r#"{"args":["--made-up","two words"],"env":{"MADE_UP":"yes","NOT_SET":null}}"#;
    let recorded = std::fs::read_to_string(&record).expect("record");
    assert_eq!(recorded, format!("{line}\n{line}\n"));
}
