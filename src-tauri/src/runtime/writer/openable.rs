//! Keeps a project from getting a version that can't be opened again.

use std::sync::Arc;

use super::{rom_after, ProjectWriter};
use crate::persistence::store::{
    NewProposal, PersistenceError, ProjectStore, StoreResult, VersionRule,
};
use crate::runtime::registry::RuntimeError;
use crate::sdk::{PlatformAdapter, PlatformError};

/// Asks of a new version what opening a project asks of its latest one.
pub struct MustOpen(pub Arc<dyn PlatformAdapter>);

impl VersionRule for MustOpen {
    fn check(&self, rom: &[u8]) -> StoreResult<()> {
        let header = self.0.probe_header(rom);
        header
            .map(drop)
            .map_err(|why| PersistenceError::InvalidInput(say(&why)))
    }

    fn result_of(&self, store: &ProjectStore, suggestion: &NewProposal) -> Option<Vec<u8>> {
        let payload = serde_json::from_str(&suggestion.patch_json).ok()?;
        let made_for = suggestion.expected_revision;
        rom_after(store, &suggestion.project_id, made_for, payload).ok()
    }
}

impl ProjectWriter {
    /// The latest version and the newest one that opens, if any does.
    pub async fn newest_openable(
        &self,
        pid: &str,
        platform: Arc<dyn PlatformAdapter>,
    ) -> Result<(i64, Option<i64>), RuntimeError> {
        let pid = pid.to_owned();
        self.exec(move |s, _| {
            let latest = s.get_project(&pid)?.head_rev;
            let opens = |sha256: &str| {
                let rom = s.blobs().read_verified(sha256);
                rom.is_ok_and(|rom| platform.probe_header(&rom).is_ok())
            };
            let versions = s.list_revisions(&pid)?;
            let newest = versions.iter().rev().find(|v| opens(&v.blob_sha256));
            Ok((latest, newest.map(|v| v.rev)))
        })
        .await
    }
}

fn say(why: &PlatformError) -> String {
    let why = match why {
        PlatformError::InvalidHeaderChecksum { expected, actual } => format!(
            "The start of a game has a check value for its title and codes. It would need to be 0x{expected:02X}, but it would be 0x{actual:02X}"
        ),
        other => other.to_string(),
    };
    format!("This project couldn't be opened again after this, so nothing was changed. {why}")
}
