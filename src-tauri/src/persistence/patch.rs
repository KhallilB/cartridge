//! Verified BPS artifacts and the patch files Cartridge may touch.

use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

use crate::persistence::blobs::sha256_hex;
use crate::persistence::bps::{apply_bps_bounded, create_bps, BpsError};
use crate::persistence::store::{PersistenceError as E, StoreResult};

/// Twice the GBA ROM ceiling: copy-heavy patches can outgrow their target.
pub const MAX_PATCH_BYTES: usize = 64 * 1024 * 1024;

/// Encodes `base -> target` and returns it only if re-applying it reproduces `target_sha256`.
pub fn encode_verified(
    base: &[u8],
    base_sha256: &str,
    target: &[u8],
    target_sha256: &str,
) -> StoreResult<Vec<u8>> {
    let actual_base = sha256_hex(base);
    if actual_base != base_sha256 {
        return Err(E::ArtifactMismatch(format!(
            "base is {actual_base}, expected {base_sha256}"
        )));
    }
    let patch = create_bps(base, target);
    let rebuilt = sha256_hex(&apply_to_source(base, &patch, target.len())?);
    if rebuilt != target_sha256 {
        return Err(E::ArtifactMismatch(format!(
            "patch rebuilds {rebuilt}, expected {target_sha256}"
        )));
    }
    Ok(patch)
}

/// Applies an untrusted patch to `source`, refusing targets larger than `max_target` bytes.
pub fn apply_to_source(source: &[u8], patch: &[u8], max_target: usize) -> StoreResult<Vec<u8>> {
    apply_bps_bounded(source, patch, max_target).map_err(|e| match e {
        BpsError::SourceSizeMismatch | BpsError::SourceCrcMismatch => {
            E::ArtifactMismatch("patch was made for a different source ROM".into())
        }
        other => E::InvalidInput(other.to_string()),
    })
}

/// Who supplied a patch handle; only the local UI may name a path outside the project folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandleTrust {
    LocalUi,
    External,
}

/// A `.bps` location that passed the trust check for its caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchFile(PathBuf);

impl PatchFile {
    pub fn resolve(
        root: &Path,
        project_id: &str,
        handle: &str,
        trust: HandleTrust,
    ) -> StoreResult<Self> {
        if is_bare_name(handle) {
            // Project ids are free text; hashing keeps them from steering the folder.
            let folder = root.join(sha256_hex(project_id.as_bytes()));
            return Ok(Self(folder.join(handle)));
        }
        let path = Path::new(handle);
        let is_bps = path.extension().is_some_and(|e| e == "bps");
        if trust == HandleTrust::LocalUi && path.is_absolute() && is_bps {
            return Ok(Self(path.to_path_buf()));
        }
        Err(E::InvalidInput(
            "patch handle must be a plain name like 'my-hack.bps'".into(),
        ))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn read(&self) -> StoreResult<Vec<u8>> {
        let unreadable = |e: io::Error| E::InvalidInput(format!("cannot read patch: {e}"));
        // Check before open(): opening a FIFO would block.
        if !fs::metadata(&self.0).map_err(unreadable)?.is_file() {
            return Err(E::InvalidInput("patch is not a regular file".into()));
        }
        let mut bytes = Vec::new();
        File::open(&self.0)
            .map_err(unreadable)?
            .take(MAX_PATCH_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(unreadable)?;
        if bytes.len() > MAX_PATCH_BYTES {
            return Err(E::InvalidInput(format!(
                "patch exceeds {MAX_PATCH_BYTES} bytes"
            )));
        }
        Ok(bytes)
    }

    /// Writes a new file; an existing file is kept, and is an error unless its bytes are identical.
    pub fn write_new(&self, bytes: &[u8]) -> StoreResult<()> {
        if let Some(folder) = self.0.parent() {
            fs::create_dir_all(folder)?;
        }
        // Link last, so an interrupted export never claims the final name.
        let tmp = self
            .0
            .with_extension(format!("bps.{}.tmp", std::process::id()));
        let published = File::create(&tmp)
            .and_then(|f| write_synced(f, bytes))
            .and_then(|()| publish_new(&tmp, &self.0, bytes));
        let _ = fs::remove_file(&tmp);
        match published {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if self.read()? == bytes {
                    return Ok(());
                }
                Err(E::InvalidInput(
                    "a different patch already uses this name".into(),
                ))
            }
            other => Ok(other?),
        }
    }
}

fn write_synced(mut file: File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes)?;
    file.sync_all()
}

/// Claims `dest` atomically; unlike `rename`, fails with `AlreadyExists` if the name is taken.
fn publish_new(tmp: &Path, dest: &Path, bytes: &[u8]) -> io::Result<()> {
    match fs::hard_link(tmp, dest) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => create_exclusive(dest, bytes),
        linked => linked,
    }
}

/// Fallback for filesystems without hard links, such as exFAT.
fn create_exclusive(dest: &Path, bytes: &[u8]) -> io::Result<()> {
    let written = write_synced(File::create_new(dest)?, bytes);
    if written.is_err() {
        let _ = fs::remove_file(dest);
    }
    written
}

fn is_bare_name(handle: &str) -> bool {
    handle.len() <= 128
        && !handle.starts_with('.')
        && handle.ends_with(".bps")
        && !is_windows_device(handle)
        && handle
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b' '))
}

/// Windows opens names like `NUL.bps` as devices; refused everywhere so handles stay portable.
fn is_windows_device(handle: &str) -> bool {
    let stem = handle.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix)
            .is_some_and(|n| n.len() == 1 && n.bytes().all(|b| b.is_ascii_digit()))
    };
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT")
}

#[cfg(test)]
mod tests {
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
        for bad in [damaged.as_slice(), &patch[..10], &bomb] {
            assert!(matches!(
                apply_to_source(&base, bad, MAX_TARGET),
                Err(E::InvalidInput(_))
            ));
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
        for handle in ["../escape.bps", "/tmp/rom.gba"] {
            assert!(resolve("p1", handle, HandleTrust::LocalUi).is_err());
        }
    }

    #[test]
    fn patch_files_never_overwrite_and_reject_unreadable_sources() {
        let dir = TempDir::new();
        let file = PatchFile::resolve(&dir.0, "p1", "v1.bps", HandleTrust::External).expect("file");
        assert!(matches!(file.read(), Err(E::InvalidInput(_))));

        file.write_new(b"first").expect("write");
        file.write_new(b"first").expect("identical retry");
        assert!(matches!(file.write_new(b"other"), Err(E::InvalidInput(_))));
        assert_eq!(file.read(), Ok(b"first".to_vec()));

        let big = PatchFile::resolve(&dir.0, "p1", "big.bps", HandleTrust::External).expect("file");
        File::create(big.path())
            .and_then(|f| f.set_len(MAX_PATCH_BYTES as u64 + 1))
            .expect("sparse file");
        assert!(matches!(big.read(), Err(E::InvalidInput(_))));

        let folder =
            PatchFile::resolve(&dir.0, "p1", "d.bps", HandleTrust::External).expect("file");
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
}
