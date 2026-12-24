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
    if sha256_hex(base) != base_sha256 {
        return Err(E::ArtifactMismatch(
            "Cartridge's copy of the original game is damaged".into(),
        ));
    }
    let patch = create_bps(base, target);
    let rebuilt = apply_to_source(base, &patch, target.len())?;
    if sha256_hex(&rebuilt) != target_sha256 {
        return Err(E::ArtifactMismatch(
            "The patch didn't rebuild the game exactly".into(),
        ));
    }
    Ok(patch)
}

/// Applies an untrusted patch to `source`, refusing targets larger than `max_target` bytes.
pub fn apply_to_source(source: &[u8], patch: &[u8], max_target: usize) -> StoreResult<Vec<u8>> {
    apply_bps_bounded(source, patch, max_target).map_err(|e| match e {
        BpsError::SourceSizeMismatch | BpsError::SourceCrcMismatch => {
            E::ArtifactMismatch("This patch was made for a different game file".into())
        }
        BpsError::TargetTooLarge => {
            E::InvalidInput("This patch would make the game too large".into())
        }
        BpsError::InvalidMagic => E::InvalidInput("This isn't a BPS patch".into()),
        _ => E::InvalidInput("This patch is damaged".into()),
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
        let is_bps = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("bps"));
        if trust == HandleTrust::LocalUi && path.is_absolute() && is_bps {
            return Ok(Self(path.to_path_buf()));
        }
        Err(E::InvalidInput(
            "Give the patch a plain file name, such as 'my-hack.bps'".into(),
        ))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn read(&self) -> StoreResult<Vec<u8>> {
        let unreadable =
            |e: io::Error| E::InvalidInput(format!("{} can't be read: {e}", self.0.display()));
        // Check before open(): opening a FIFO would block.
        if !fs::metadata(&self.0).map_err(unreadable)?.is_file() {
            return Err(E::InvalidInput("This patch isn't a file".into()));
        }
        let mut bytes = Vec::new();
        File::open(&self.0)
            .map_err(unreadable)?
            .take(MAX_PATCH_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(unreadable)?;
        if bytes.len() > MAX_PATCH_BYTES {
            return Err(E::InvalidInput(format!(
                "This patch is larger than {MAX_PATCH_BYTES} bytes"
            )));
        }
        Ok(bytes)
    }

    /// Writes a new file; an existing file is kept, and is an error unless its bytes are identical.
    pub fn write_new(&self, bytes: &[u8]) -> StoreResult<()> {
        self.write_via(self.temp_path()?, bytes)
    }

    /// Writes `bytes` beside the destination, leaving any file there alone until `replace`.
    pub fn stage(&self, bytes: &[u8]) -> StoreResult<StagedPatch> {
        Ok(self.stage_at(self.temp_path()?, bytes)?)
    }

    fn temp_path(&self) -> StoreResult<PathBuf> {
        let folder = self.0.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(folder)?;
        // Random, so a file left by a crashed export never blocks a later one.
        let mut seed = [0u8; 8];
        getrandom::fill(&mut seed).map_err(|e| E::Io(e.to_string()))?;
        Ok(folder.join(format!(".cartridge-{:016x}.tmp", u64::from_be_bytes(seed))))
    }

    fn stage_at(&self, tmp: PathBuf, bytes: &[u8]) -> io::Result<StagedPatch> {
        // Exclusive create: a planted link must not redirect the write.
        let file = File::create_new(&tmp)?;
        let staged = StagedPatch {
            tmp,
            dest: self.0.clone(),
        };
        write_synced(file, bytes)?;
        Ok(staged)
    }

    /// Links last, so an interrupted export leaves no file under the final name.
    fn write_via(&self, tmp: PathBuf, bytes: &[u8]) -> StoreResult<()> {
        let staged = self.stage_at(tmp, bytes)?;
        match publish_new(&staged.tmp, &self.0, bytes) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if self.read()? == bytes {
                    return Ok(());
                }
                Err(E::InvalidInput(
                    "Another patch already has this name. Delete it or pick another name.".into(),
                ))
            }
            other => Ok(other?),
        }
    }
}

/// A fully written patch waiting beside its destination; dropping it removes the temporary file.
#[derive(Debug)]
pub struct StagedPatch {
    tmp: PathBuf,
    dest: PathBuf,
}

impl StagedPatch {
    /// Swaps the patch in atomically: a failure leaves the old file as it was.
    pub fn replace(self) -> StoreResult<()> {
        Ok(fs::rename(&self.tmp, &self.dest)?)
    }
}

impl Drop for StagedPatch {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.tmp);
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

/// Fallback for filesystems without hard links, such as exFAT; a crash here leaves a partial file.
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
mod tests;
