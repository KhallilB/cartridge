//! Keeps a project from getting a version that can't be opened again.

use std::collections::BTreeSet;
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
            let project = s.get_project(&pid)?;
            // A bad header is found without hashing the game, which is slow for a big one.
            let opens = |sha256: &str| {
                let rom = s.blobs().read_unverified(sha256);
                rom.is_ok_and(|rom| {
                    platform
                        .probe_header(&rom)
                        .is_ok_and(|h| h.sha256 == sha256)
                })
            };
            let versions = s.list_revisions(&pid)?;
            let mut tried = BTreeSet::new();
            let mut games = versions.iter().rev();
            let newest = games.find(|v| tried.insert(&v.blob_sha256) && opens(&v.blob_sha256));
            // Opening any version also needs the original game.
            let original = s.blobs().read_verified(&project.base_blob_sha256);
            let newest = newest.filter(|_| original.is_ok());
            Ok((project.head_rev, newest.map(|v| v.rev)))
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
