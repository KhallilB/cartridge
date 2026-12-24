use std::fs::{self, File};
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;
use crate::homebrew_fixture::{build_homebrew_rom, rom_sha256_hex};
use crate::persistence::bps::create_bps;

const MAX_TARGET: usize = 4096;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "cartridge-patch-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn edited_rom() -> Vec<u8> {
    let mut rom = build_homebrew_rom();
    rom[0xE0] ^= 0x01;
    rom
}

#[test]
fn exported_patch_reproduces_target_and_wrong_artifacts_are_refused() {
    let (base, target) = (build_homebrew_rom(), edited_rom());
    let (base_sha, target_sha) = (rom_sha256_hex(&base), rom_sha256_hex(&target));

    let patch = encode_verified(&base, &base_sha, &target, &target_sha).expect("encode");
    assert_eq!(
        apply_to_source(&base, &patch, MAX_TARGET),
        Ok(target.clone())
    );

    for (claimed_base, claimed_target) in [(&target_sha, &target_sha), (&base_sha, &base_sha)] {
        assert!(matches!(
            encode_verified(&base, claimed_base, &target, claimed_target),
            Err(E::ArtifactMismatch(_))
        ));
    }
}

#[test]
fn import_separates_wrong_source_from_damaged_or_oversized_patches() {
    let (base, target) = (build_homebrew_rom(), edited_rom());
    let patch = create_bps(&base, &target);

    let longer = [base.as_slice(), &[0u8; 16]].concat();
    for wrong in [target.as_slice(), &longer] {
        assert!(matches!(
            apply_to_source(wrong, &patch, MAX_TARGET),
            Err(E::ArtifactMismatch(_))
        ));
    }

    let mut damaged = patch.clone();
    damaged[8] ^= 0xFF;
    // A run-length patch of a few bytes expands past the ceiling.
    let bomb = create_bps(&base, &vec![0xAA; MAX_TARGET + 1]);
    assert!(bomb.len() < 64);
    for (bad, why) in [
        (damaged.as_slice(), "This patch is damaged"),
        (&patch[..10], "This patch is damaged"),
        (&base, "This isn't a BPS patch"),
        (&bomb, "This patch would make the game too large"),
    ] {
        assert_eq!(
            apply_to_source(&base, bad, MAX_TARGET),
            Err(E::InvalidInput(why.into()))
        );
    }
}

#[test]
fn external_handles_stay_inside_their_project_folder() {
    let dir = TempDir::new();
    let outside = dir.0.join("outside.bps");
    let outside = outside.to_str().expect("utf-8 path");

    for handle in [
        outside,
        "/etc/passwd",
        "../escape.bps",
        "sub/dir.bps",
        "sub\\dir.bps",
        "C:\\x.bps",
        "a.bps:stream.bps",
        ".bps",
        ".hidden.bps",
        "NUL.bps",
        "com1.v2.bps",
        "rom.gba",
        "nul\0.bps",
        "",
    ] {
        assert!(
            matches!(
                PatchFile::resolve(&dir.0, "p1", handle, HandleTrust::External),
                Err(E::InvalidInput(_))
            ),
            "accepted {handle:?}"
        );
    }

    let resolve = |pid: &str, handle: &str, trust| {
        PatchFile::resolve(&dir.0, pid, handle, trust).map(|f| f.path().to_path_buf())
    };
    // Project ids are free text, so they must not steer the folder either.
    let hostile = resolve("../../p1", "v1.bps", HandleTrust::External).expect("resolve");
    assert_eq!(
        hostile.parent().and_then(Path::parent),
        Some(dir.0.as_path())
    );
    assert_ne!(resolve("p1", "v1.bps", HandleTrust::External), Ok(hostile));

    assert_eq!(
        resolve("p1", outside, HandleTrust::LocalUi),
        Ok(PathBuf::from(outside))
    );
    let shouted = dir.0.join("HACK.BPS");
    let picked = resolve("p1", shouted.to_str().expect("utf-8"), HandleTrust::LocalUi);
    assert_eq!(picked, Ok(shouted));
    for handle in ["../escape.bps", "/tmp/rom.gba"] {
        assert!(resolve("p1", handle, HandleTrust::LocalUi).is_err());
    }
}

#[test]
fn patch_files_never_overwrite_and_reject_unreadable_sources() {
    let dir = TempDir::new();
    let file = PatchFile::resolve(&dir.0, "p1", "v1.bps", HandleTrust::External).expect("file");
    assert!(matches!(file.read(), Err(E::InvalidInput(_))));

    // Legal file names leave little room for a longer temporary one.
    let long = PatchFile(dir.0.join(format!("{}.bps", "a".repeat(245))));
    long.write_new(b"long").expect("long name");

    file.write_new(b"first").expect("write");
    file.write_new(b"first").expect("identical retry");
    assert!(matches!(file.write_new(b"other"), Err(E::InvalidInput(_))));
    assert_eq!(file.read(), Ok(b"first".to_vec()));

    let big = PatchFile::resolve(&dir.0, "p1", "big.bps", HandleTrust::External).expect("file");
    File::create(big.path())
        .and_then(|f| f.set_len(MAX_PATCH_BYTES as u64 + 1))
        .expect("sparse file");
    assert!(matches!(big.read(), Err(E::InvalidInput(_))));

    let folder = PatchFile::resolve(&dir.0, "p1", "d.bps", HandleTrust::External).expect("file");
    fs::create_dir(folder.path()).expect("create dir");
    assert!(matches!(folder.read(), Err(E::InvalidInput(_))));
}

#[test]
fn a_file_created_while_the_patch_is_written_is_kept() {
    let dir = TempDir::new();
    let file = PatchFile::resolve(&dir.0, "p1", "v1.bps", HandleTrust::External).expect("file");
    let folder = file.path().parent().expect("folder").to_path_buf();
    fs::create_dir(&folder).expect("create dir");

    let writer = {
        let file = file.clone();
        std::thread::spawn(move || file.write_new(&vec![0xAA; 32 * 1024 * 1024]))
    };
    // The temporary file appearing means the write is under way.
    while !writer.is_finished() && fs::read_dir(&folder).expect("list").next().is_none() {
        std::thread::yield_now();
    }
    let rival = File::create_new(file.path()).and_then(|mut f| f.write_all(b"rival"));
    let written = writer.join().expect("writer");

    if rival.is_ok() {
        assert!(matches!(written, Err(E::InvalidInput(_))), "{written:?}");
        assert_eq!(file.read(), Ok(b"rival".to_vec()));
    } else {
        assert_eq!(written, Ok(()));
    }
    let mut entries = fs::read_dir(&folder).expect("list");
    assert!(!entries.any(|e| e.expect("entry").path().extension() == Some("tmp".as_ref())));
}

#[test]
fn a_failed_swap_keeps_the_old_file_and_its_folder_clean() {
    let dir = TempDir::new();
    let file = PatchFile(dir.0.join("old.bps"));
    fs::write(file.path(), b"old").expect("write old");
    let staged = file.stage(b"new").expect("stage");
    fs::remove_file(&staged.tmp).expect("lose the staged copy");
    assert!(matches!(staged.replace(), Err(E::Io(_))));
    assert_eq!(file.read(), Ok(b"old".to_vec()));

    let folder = PatchFile(dir.0.join("folder.bps"));
    fs::create_dir(folder.path()).expect("create dir");
    let staged = folder.stage(b"new").expect("stage");
    assert!(matches!(staged.replace(), Err(E::Io(_))));
    assert_eq!(fs::read_dir(&dir.0).expect("list").count(), 2);
}

#[test]
fn a_planted_file_is_never_written_through_or_removed() {
    let dir = TempDir::new();
    let file = PatchFile(dir.0.join("out.bps"));
    let planted = dir.0.join("planted.tmp");
    fs::write(&planted, b"keep").expect("plant");

    assert!(file.write_via(planted.clone(), b"patch").is_err());
    let direct = create_exclusive(&planted, b"patch").expect_err("taken");
    assert_eq!(direct.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&planted).expect("read"), b"keep");
    assert!(!file.path().exists());
}
