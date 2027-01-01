use std::process::Command;
use std::time::{Duration, Instant};

use super::*;

/// What `git apply` makes of the diff.
fn applied(before: Option<&str>, diff: &str) -> String {
    let dir = tempfile::tempdir().expect("dir");
    let file = dir.path().join("a.txt");
    if let Some(before) = before {
        std::fs::write(&file, before).expect("write");
    }
    std::fs::write(dir.path().join("d.patch"), diff).expect("write");
    let out = Command::new("git")
        .args([
            "-c",
            "core.autocrlf=false",
            "apply",
            "--whitespace=nowarn",
            "--unidiff-zero",
            "d.patch",
        ])
        .env("GIT_CEILING_DIRECTORIES", dir.path())
        .current_dir(dir.path())
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "{}\n{diff}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::read_to_string(&file).expect("read")
}

#[test]
fn git_reads_each_diff_back_as_the_new_text() {
    let mut seed = 7_u64;
    let mut roll = |sides: u64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % sides
    };
    for round in 0..60 {
        let ending = if round % 3 == 0 { "\r\n" } else { "\n" };
        let old: Vec<String> = (0..roll(60))
            .map(|_| format!("line {}{ending}", roll(5)))
            .collect();
        let mut new = old.clone();
        for _ in 0..1 + roll(6) {
            let at = roll(new.len() as u64 + 1) as usize;
            if roll(2) == 0 && at < new.len() {
                new.remove(at);
            } else {
                new.insert(at, format!("new {}{ending}", roll(3)));
            }
        }
        let (mut old, mut new) = (old.concat(), new.concat());
        if roll(3) == 0 {
            old = old.trim_end().into();
        }
        if roll(3) == 0 {
            new = new.trim_end().into();
        }
        if old == new || old.is_empty() || new.is_empty() {
            continue;
        }
        let diff =
            unified("a.txt", Some(old.as_bytes()), new.as_bytes(), usize::MAX).expect("text");
        assert_eq!(applied(Some(&old), &diff.text), new);
    }
    let diff = unified("a.txt", None, b"one\ntwo", usize::MAX).expect("text");
    assert_eq!(applied(None, &diff.text), "one\ntwo");
}

#[test]
fn far_apart_changes_are_separate_hunks_and_a_limit_drops_whole_ones() {
    let old: String = (0..100).map(|n| format!("{n}\n")).collect();
    let new = old
        .replace("\n10\n", "\nten\n")
        .replace("\n90\n", "\nninety\n");
    let full = unified("a.txt", Some(old.as_bytes()), new.as_bytes(), usize::MAX).expect("text");
    assert_eq!(full.text.matches("@@ -").count(), 2);
    assert_eq!(
        full.text
            .lines()
            .filter(|l| l.starts_with(['+', '-']))
            .count(),
        6
    );
    let short = unified(
        "a.txt",
        Some(old.as_bytes()),
        new.as_bytes(),
        full.text.len() - 1,
    )
    .expect("text");
    assert!(short.truncated && short.text.contains("ten") && !short.text.contains("ninety"));
    assert_eq!(unified("a.png", None, &[0, 159], 99), None);
}

#[test]
fn two_unlike_files_do_not_take_long() {
    let old: String = (0..60_000).map(|n| format!("old {n}\n")).collect();
    let new: String = (0..60_000).map(|n| format!("new {n}\n")).collect();
    let started = Instant::now();
    let diff = unified("a.txt", Some(old.as_bytes()), new.as_bytes(), usize::MAX).expect("text");
    assert_eq!(diff.text.lines().count(), 120_003);
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn a_file_with_a_zero_byte_has_no_diff_and_a_new_one_comes_from_nothing() {
    assert_eq!(unified("a.bin", Some(b"a\0"), b"a", 99), None);
    assert_eq!(unified("a.bin", Some(b"a"), b"a\0", 99), None);
    let made = unified("a.txt", None, b"one\n", 99).expect("text");
    assert_eq!(
        made.text,
        "--- /dev/null\n+++ b/a.txt\n@@ -0,0 +1,1 @@\n+one\n"
    );
    let changed = unified("a.txt", Some(b"a\nb\nc\nd\n"), b"a\nx\ny\nd\n", 99).expect("text");
    assert_eq!(
        changed.text,
        "--- a/a.txt\n+++ b/a.txt\n@@ -1,4 +1,4 @@\n a\n-b\n-c\n+x\n+y\n d\n"
    );
    let same = unified("a.txt", Some(b"a\n"), b"a\n", 99).expect("text");
    assert_eq!(same.text, "--- a/a.txt\n+++ b/a.txt\n");
}
