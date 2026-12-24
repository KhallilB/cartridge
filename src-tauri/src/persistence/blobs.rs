use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};

use crate::persistence::store::{PersistenceError as E, StoreResult};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Validated 64-char lowercase hex SHA-256 digest.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BlobDigest(String);

impl BlobDigest {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Content-addressed immutable blob store at `<root>/blobs/sha256/`.
#[derive(Debug, Clone)]
pub struct BlobStore {
    root: PathBuf,
}

impl BlobStore {
    pub fn open(root_dir: &Path) -> StoreResult<Self> {
        let root = root_dir.join("blobs").join("sha256");
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    pub fn write_atomic(&self, bytes: &[u8]) -> StoreResult<BlobDigest> {
        let hex = sha256_hex(bytes);
        let target = self.root.join(&hex);
        if let Ok(meta) = fs::metadata(&target) {
            if meta.is_file() && meta.len() == bytes.len() as u64 {
                return Ok(BlobDigest(hex));
            }
            let actual = sha256_hex(&fs::read(&target)?);
            return Err(E::BlobIntegrityMismatch {
                expected: hex,
                actual,
            });
        }
        replace_file(&self.root, &hex, bytes)?;
        Ok(BlobDigest(hex))
    }

    /// For a first look: the bytes may be damaged.
    pub fn read_unverified(&self, sha256: &str) -> StoreResult<Vec<u8>> {
        if !is_valid_hex(sha256) {
            return Err(E::InvalidInput("invalid sha256".into()));
        }
        Ok(fs::read(self.root.join(sha256))?)
    }

    pub fn read_verified(&self, sha256: &str) -> StoreResult<Vec<u8>> {
        if !is_valid_hex(sha256) {
            return Err(E::InvalidInput("invalid sha256".into()));
        }
        let bytes = fs::read(self.root.join(sha256)).map_err(missing_is_not_found)?;
        let actual = sha256_hex(&bytes);
        if actual != sha256 {
            return Err(E::BlobIntegrityMismatch {
                expected: sha256.into(),
                actual,
            });
        }
        Ok(bytes)
    }

    /// How many bytes it holds, without reading or checking them.
    pub fn size(&self, sha256: &str) -> StoreResult<usize> {
        if !is_valid_hex(sha256) {
            return Err(E::InvalidInput("invalid sha256".into()));
        }
        let meta = fs::metadata(self.root.join(sha256)).map_err(missing_is_not_found)?;
        usize::try_from(meta.len()).map_err(|e| E::InvalidInput(e.to_string()))
    }

    pub fn exists(&self, sha256: &str) -> bool {
        is_valid_hex(sha256) && self.root.join(sha256).is_file()
    }
}

fn missing_is_not_found(e: io::Error) -> E {
    match e.kind() {
        io::ErrorKind::NotFound => E::NotFound,
        _ => e.into(),
    }
}

/// Writes `dir/name` via temp file, sync, and atomic rename; readers see the old or new bytes only.
pub(crate) fn replace_file(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".tmp-{name}-{}-{seq}", std::process::id()));
    if let Err(err) = write_tmp(&tmp, bytes).and_then(|()| fs::rename(&tmp, dir.join(name))) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Ok(dir) = File::open(dir) {
        if let Err(e) = dir.sync_all() {
            if !matches!(
                e.kind(),
                io::ErrorKind::InvalidInput | io::ErrorKind::PermissionDenied
            ) {
                return Err(e);
            }
        }
    }
    Ok(())
}

fn write_tmp(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut f = OpenOptions::new().write(true).create_new(true).open(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

fn is_valid_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(64);
    for b in Sha256::digest(bytes) {
        let _ = write!(hex, "{b:02x}");
    }
    hex
}
