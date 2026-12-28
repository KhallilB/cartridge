use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::mcp::protocol::MCP_PROTOCOL_VERSION;
use crate::mcp::McpError;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionManifest {
    pub port: u16,
    pub token: String,
    pub pid: u32,
    pub protocol_version: String,
}

impl SessionManifest {
    pub(crate) fn new(port: u16, token: String) -> Self {
        Self {
            port,
            token,
            pid: std::process::id(),
            protocol_version: MCP_PROTOCOL_VERSION.into(),
        }
    }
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

/// Generates a 256-bit OS CSPRNG bearer token encoded as 64 lowercase hex characters.
pub fn generate_session_token() -> Result<String, McpError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| McpError::Random(e.to_string()))?;
    Ok(hex_encode(&bytes))
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for &b in bytes {
        out.push(HEX[usize::from(b >> 4)] as char);
        out.push(HEX[usize::from(b & 0x0f)] as char);
    }
    out
}

/// Owns the `0600` session discovery manifest on disk and removes it on drop.
pub struct ManifestGuard {
    path: PathBuf,
    payload_sha256: [u8; 32],
    removed: bool,
}

impl ManifestGuard {
    pub fn write_atomic(dir: &Path, filename: &str, m: &SessionManifest) -> Result<Self, McpError> {
        fs::create_dir_all(dir)?;
        let payload =
            serde_json::to_vec_pretty(m).map_err(|e| McpError::Serialize(e.to_string()))?;
        let payload_sha256: [u8; 32] = Sha256::digest(&payload).into();
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).map_err(|e| McpError::Random(e.to_string()))?;
        let tmp = dir.join(format!(
            ".{filename}.{}.{}.tmp",
            std::process::id(),
            hex_encode(&nonce)
        ));
        let dest = dir.join(filename);

        let res = (|| -> Result<(), McpError> {
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                // Born 0600 with O_EXCL so the token is never world-readable or symlinked.
                opts.mode(0o600);
            }
            let mut file = opts.open(&tmp)?;
            file.write_all(&payload)?;
            file.sync_all()?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(fs::Permissions::from_mode(0o600))?;
            }
            drop(file);
            rename_replacing(&tmp, &dest)?;
            Ok(())
        })();
        if let Err(err) = res {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
        Ok(Self {
            path: dest,
            payload_sha256,
            removed: false,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn remove(&mut self) {
        if !self.removed {
            // Only unlink if the file still matches what this handle wrote.
            if let Ok(existing) = fs::read(&self.path) {
                let digest: [u8; 32] = Sha256::digest(&existing).into();
                if digest == self.payload_sha256 {
                    let _ = fs::remove_file(&self.path);
                }
            }
            self.removed = true;
        }
    }
}

impl Drop for ManifestGuard {
    fn drop(&mut self) {
        self.remove();
    }
}

fn rename_replacing(tmp: &Path, dest: &Path) -> Result<(), std::io::Error> {
    match fs::rename(tmp, dest) {
        Ok(()) => Ok(()),
        #[cfg(windows)]
        Err(_) => {
            let _ = fs::remove_file(dest);
            fs::rename(tmp, dest)
        }
        #[cfg(not(windows))]
        Err(err) => Err(err),
    }
}
