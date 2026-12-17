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
pub struct FsManifestLoader {
    path: PathBuf,
}

impl FsManifestLoader {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl ManifestLoader for FsManifestLoader {
    fn load(&self) -> Result<SessionManifest, ShimError> {
        load_manifest_from_path(&self.path)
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
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .ok_or_else(|| ShimError::ManifestMissing("HOME is not set".into()))?;
        Ok(PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join(APP_IDENTIFIER))
    }
    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .ok_or_else(|| ShimError::ManifestMissing("APPDATA is not set".into()))?;
        Ok(PathBuf::from(appdata).join(APP_IDENTIFIER))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(xdg).join(APP_IDENTIFIER));
        }
        let home = std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .ok_or_else(|| ShimError::ManifestMissing("HOME is not set".into()))?;
        Ok(PathBuf::from(home)
            .join(".local")
            .join("share")
            .join(APP_IDENTIFIER))
    }
}

pub fn load_manifest_from_path(path: &Path) -> Result<SessionManifest, ShimError> {
    let lstat = fs::symlink_metadata(path).map_err(|err| map_open_err(path, err))?;
    if lstat.file_type().is_symlink() {
        return Err(ShimError::ManifestInvalid(
            "manifest must not be a symlink".into(),
        ));
    }
    if !lstat.file_type().is_file() {
        return Err(ShimError::ManifestInvalid(
            "manifest must be a regular file".into(),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if lstat.mode() & 0o077 != 0 {
            return Err(ShimError::ManifestInvalid(
                "manifest permissions must not be group/world accessible".into(),
            ));
        }
    }

    let file = File::open(path).map_err(|err| map_open_err(path, err))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let fstat = file
            .metadata()
            .map_err(|err| ShimError::ManifestInvalid(format!("failed to stat manifest: {err}")))?;
        if !fstat.file_type().is_file()
            || fstat.mode() & 0o077 != 0
            || (fstat.dev(), fstat.ino()) != (lstat.dev(), lstat.ino())
        {
            return Err(ShimError::ManifestInvalid(
                "manifest failed post-open security verification".into(),
            ));
        }
    }

    let mut raw = Vec::new();
    let limit = u64::try_from(MAX_MANIFEST_BYTES.saturating_add(1)).unwrap_or(u64::MAX);
    file.take(limit)
        .read_to_end(&mut raw)
        .map_err(|err| ShimError::ManifestInvalid(format!("failed to read manifest: {err}")))?;
    if raw.len() > MAX_MANIFEST_BYTES {
        return Err(ShimError::ManifestInvalid(
            "manifest exceeds maximum size".into(),
        ));
    }

    let manifest: SessionManifest = serde_json::from_slice(&raw)
        .map_err(|_| ShimError::ManifestInvalid("malformed manifest JSON".into()))?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

fn validate_manifest(m: &SessionManifest) -> Result<(), ShimError> {
    if m.port == 0 {
        return Err(ShimError::ManifestInvalid(
            "manifest port must be non-zero".into(),
        ));
    }
    if m.token.is_empty() || !m.token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(ShimError::ManifestInvalid(
            "manifest token must be non-empty printable ASCII".into(),
        ));
    }
    if m.protocol_version.trim().is_empty() {
        return Err(ShimError::ManifestInvalid(
            "manifest protocol_version must be non-empty".into(),
        ));
    }
    Ok(())
}

fn map_open_err(path: &Path, err: std::io::Error) -> ShimError {
    if err.kind() == ErrorKind::NotFound {
        ShimError::ManifestMissing(format!("manifest not found at {}", path.display()))
    } else {
        ShimError::ManifestInvalid(format!("cannot access manifest: {err}"))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "cartridge-shim-manifest-{tag}-{}-{}",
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

    fn write_manifest(path: &Path, content: &str, mode: u32) {
        fs::write(path, content).expect("write manifest");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("chmod");
        }
        #[cfg(not(unix))]
        let _ = mode;
    }

    #[test]
    fn loads_valid_0600_manifest_and_redacts_debug() {
        let dir = TempDir::new("valid");
        let path = dir.0.join(MANIFEST_FILENAME);
        let secret = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        write_manifest(
            &path,
            &format!(
                r#"{{"port":45123,"token":"{secret}","pid":4242,"protocol_version":"2025-03-26"}}"#
            ),
            0o600,
        );

        let loaded = load_manifest_from_path(&path).expect("load valid manifest");
        assert_eq!(loaded.port, 45123);
        assert_eq!(loaded.token, secret);
        assert_eq!(loaded.pid, 4242);
        assert_eq!(loaded.protocol_version, "2025-03-26");

        let debug = format!("{loaded:?}");
        assert!(!debug.contains(secret), "debug must redact token: {debug}");
        assert!(debug.contains("[REDACTED]"));
    }

    #[test]
    fn rejects_missing_manifest_as_app_offline() {
        let dir = TempDir::new("missing");
        let err = load_manifest_from_path(&dir.0.join("absent.json")).unwrap_err();
        assert_eq!(err.machine_code(), "APP_OFFLINE");
    }

    #[test]
    fn rejects_corrupt_unknown_field_zero_port_and_crlf_token() {
        let dir = TempDir::new("invalid");

        let corrupt = dir.0.join("corrupt.json");
        write_manifest(&corrupt, "{not json", 0o600);
        assert_eq!(
            load_manifest_from_path(&corrupt)
                .unwrap_err()
                .machine_code(),
            "MANIFEST_INVALID"
        );

        let extra = dir.0.join("extra.json");
        write_manifest(
            &extra,
            r#"{"port":1234,"token":"abc","pid":1,"protocol_version":"2025-03-26","extra":true}"#,
            0o600,
        );
        assert_eq!(
            load_manifest_from_path(&extra).unwrap_err().machine_code(),
            "MANIFEST_INVALID"
        );

        let zero_port = dir.0.join("zero-port.json");
        write_manifest(
            &zero_port,
            r#"{"port":0,"token":"abc","pid":1,"protocol_version":"2025-03-26"}"#,
            0o600,
        );
        assert_eq!(
            load_manifest_from_path(&zero_port)
                .unwrap_err()
                .machine_code(),
            "MANIFEST_INVALID"
        );

        let crlf_token = dir.0.join("crlf.json");
        write_manifest(
            &crlf_token,
            r#"{"port":1234,"token":"abc\r\nX-Evil: 1","pid":1,"protocol_version":"2025-03-26"}"#,
            0o600,
        );
        assert_eq!(
            load_manifest_from_path(&crlf_token)
                .unwrap_err()
                .machine_code(),
            "MANIFEST_INVALID"
        );

        let non_ascii = dir.0.join("non-ascii.json");
        write_manifest(
            &non_ascii,
            r#"{"port":1234,"token":"tok-é","pid":1,"protocol_version":"2025-03-26"}"#,
            0o600,
        );
        assert_eq!(
            load_manifest_from_path(&non_ascii)
                .unwrap_err()
                .machine_code(),
            "MANIFEST_INVALID"
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_loose_permissions_and_symlinks_on_unix() {
        use std::os::unix::fs::symlink;

        let dir = TempDir::new("unix-sec");
        let loose = dir.0.join("loose.json");
        write_manifest(
            &loose,
            r#"{"port":1234,"token":"secret","pid":1,"protocol_version":"2025-03-26"}"#,
            0o644,
        );
        let err = load_manifest_from_path(&loose).unwrap_err();
        assert_eq!(err.machine_code(), "MANIFEST_INVALID");

        let target = dir.0.join("real.json");
        write_manifest(
            &target,
            r#"{"port":1234,"token":"secret","pid":1,"protocol_version":"2025-03-26"}"#,
            0o600,
        );
        let link = dir.0.join("link.json");
        symlink(&target, &link).expect("create symlink");
        let err = load_manifest_from_path(&link).unwrap_err();
        assert_eq!(err.machine_code(), "MANIFEST_INVALID");
    }

    #[test]
    fn resolve_manifest_path_prefers_cli_override() {
        let custom = PathBuf::from("/tmp/custom-cartridge-manifest.json");
        let resolved = resolve_manifest_path(Some(&custom)).expect("resolve cli override");
        assert_eq!(resolved, custom);
    }
}
