use std::fmt;
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::ShimError;

pub const APP_IDENTIFIER: &str = "dev.cartridge.workbench";
pub const MANIFEST_FILENAME: &str = "mcp-session.json";
pub const MANIFEST_ENV_VAR: &str = "CARTRIDGE_MCP_MANIFEST";
pub const MAX_MANIFEST_BYTES: usize = 16 * 1024;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionManifest {
    pub port: u16,
    pub token: String,
    pub pid: u32,
    pub protocol_version: String,
}

impl fmt::Debug for SessionManifest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionManifest")
            .field("port", &self.port)
            .field("token", &"[REDACTED]")
            .field("pid", &self.pid)
            .field("protocol_version", &self.protocol_version)
            .finish()
    }
}

pub trait ManifestLoader {
    fn load(&self) -> Result<SessionManifest, ShimError>;
}

#[derive(Debug, Clone)]
pub struct FsManifestLoader(PathBuf);

impl FsManifestLoader {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }
}

impl ManifestLoader for FsManifestLoader {
    fn load(&self) -> Result<SessionManifest, ShimError> {
        load_manifest_from_path(&self.0)
    }
}

pub fn resolve_manifest_path(cli_override: Option<&Path>) -> Result<PathBuf, ShimError> {
    if let Some(path) = cli_override {
        return Ok(path.to_path_buf());
    }
    if let Some(env_path) = std::env::var_os(MANIFEST_ENV_VAR).filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(env_path));
    }
    default_app_data_dir().map(|dir| dir.join(MANIFEST_FILENAME))
}

fn default_app_data_dir() -> Result<PathBuf, ShimError> {
    let env_req = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| ShimError::ManifestMissing(format!("{k} is not set")))
    };
    #[cfg(target_os = "macos")]
    return Ok(env_req("HOME")?
        .join("Library/Application Support")
        .join(APP_IDENTIFIER));
    #[cfg(target_os = "windows")]
    return Ok(env_req("APPDATA")?.join(APP_IDENTIFIER));
    #[cfg(all(unix, not(target_os = "macos")))]
    return Ok(env_req("XDG_DATA_HOME")
        .unwrap_or_else(|_| env_req("HOME").unwrap_or_default().join(".local/share"))
        .join(APP_IDENTIFIER));
}

pub fn load_manifest_from_path(path: &Path) -> Result<SessionManifest, ShimError> {
    let lstat = fs::symlink_metadata(path).map_err(|e| map_open_err(path, e))?;
    if lstat.file_type().is_symlink() || !lstat.file_type().is_file() {
        return Err(ShimError::ManifestInvalid(
            "manifest must be a regular file".into(),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if lstat.mode() & 0o077 != 0 {
            return Err(ShimError::ManifestInvalid(
                "manifest permissions too permissive".into(),
            ));
        }
    }
    let file = File::open(path).map_err(|e| map_open_err(path, e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let fstat = file
            .metadata()
            .map_err(|e| ShimError::ManifestInvalid(format!("stat failed: {e}")))?;
        if !fstat.file_type().is_file()
            || fstat.mode() & 0o077 != 0
            || (fstat.dev(), fstat.ino()) != (lstat.dev(), lstat.ino())
        {
            return Err(ShimError::ManifestInvalid(
                "manifest changed during open".into(),
            ));
        }
    }
    let mut raw = Vec::new();
    let limit = u64::try_from(MAX_MANIFEST_BYTES.saturating_add(1)).unwrap_or(u64::MAX);
    file.take(limit)
        .read_to_end(&mut raw)
        .map_err(|e| ShimError::ManifestInvalid(format!("read failed: {e}")))?;
    if raw.len() > MAX_MANIFEST_BYTES {
        return Err(ShimError::ManifestInvalid(
            "manifest exceeds size limit".into(),
        ));
    }
    let m: SessionManifest = serde_json::from_slice(&raw)
        .map_err(|_| ShimError::ManifestInvalid("malformed manifest JSON".into()))?;
    if m.port == 0
        || m.protocol_version.trim().is_empty()
        || m.token.is_empty()
        || !m.token.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(ShimError::ManifestInvalid("invalid manifest fields".into()));
    }
    Ok(m)
}

fn map_open_err(path: &Path, err: std::io::Error) -> ShimError {
    if err.kind() == ErrorKind::NotFound {
        ShimError::ManifestMissing(format!("manifest not found at {}", path.display()))
    } else {
        ShimError::ManifestInvalid(format!("cannot access manifest: {err}"))
    }
}
