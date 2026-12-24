//! Latest in-game battery save of each project, one checksummed file per project (ADR-0009).

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::persistence::blobs::{replace_file, sha256_hex};
use crate::persistence::store::{PersistenceError, StoreResult};

// The last byte is the format version.
const MAGIC: [u8; 8] = *b"CRTSAVE1";
const HASH_BYTES: usize = 32;
// The largest GBA save chip is 128 KiB; anything far above that is not a save.
const MAX_SAVE_BYTES: usize = 256 * 1024;
const MAX_FILE_BYTES: usize = MAGIC.len() + 2 * HASH_BYTES + MAX_SAVE_BYTES;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredSave {
    Missing,
    /// The file failed verification and was renamed aside.
    Damaged,
    Found(Vec<u8>),
}

#[derive(Debug, Clone)]
pub struct BatterySaveStore {
    dir: PathBuf,
}

impl BatterySaveStore {
    pub fn open(root_dir: &Path) -> StoreResult<Self> {
        let dir = root_dir.join("battery-saves");
        fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    /// An I/O error is not a missing save: treating it as one would let a blank save replace it.
    pub fn read(&self, project_id: &str) -> StoreResult<StoredSave> {
        let name = file_name(project_id);
        let path = self.dir.join(&name);
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(StoredSave::Missing),
            Err(e) => return Err(e.into()),
        };
        let mut bytes = Vec::new();
        file.take(MAX_FILE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        if let Some(save) = decode(project_id, &bytes) {
            return Ok(StoredSave::Found(save.to_vec()));
        }
        let aside = (1u32..)
            .map(|n| self.dir.join(format!("{name}.damaged-{n}")))
            .find(|p| !p.exists())
            .ok_or_else(|| PersistenceError::Io("too many damaged saves".into()))?;
        fs::rename(&path, aside)?;
        Ok(StoredSave::Damaged)
    }

    pub fn write(&self, project_id: &str, save: &[u8]) -> StoreResult<()> {
        if !(1..=MAX_SAVE_BYTES).contains(&save.len()) {
            return Err(PersistenceError::InvalidInput(format!(
                "battery save of {} bytes",
                save.len()
            )));
        }
        let id_hash = Sha256::digest(project_id);
        let save_hash = Sha256::digest(save);
        let file = [&MAGIC[..], &id_hash[..], &save_hash[..], save].concat();
        Ok(replace_file(&self.dir, &file_name(project_id), &file)?)
    }
}

/// Hashed because project ids are caller-supplied and may hold path separators.
fn file_name(project_id: &str) -> String {
    format!("{}.save", sha256_hex(project_id.as_bytes()))
}

fn decode<'a>(project_id: &str, file: &'a [u8]) -> Option<&'a [u8]> {
    let rest = file.strip_prefix(&MAGIC)?;
    let (id_hash, rest) = rest.split_at_checked(HASH_BYTES)?;
    let (save_hash, save) = rest.split_at_checked(HASH_BYTES)?;
    let valid = (1..=MAX_SAVE_BYTES).contains(&save.len())
        && id_hash == &Sha256::digest(project_id)[..]
        && save_hash == &Sha256::digest(save)[..];
    valid.then_some(save)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::persistence::store::PersistenceError;

    struct TempStore(PathBuf, BatterySaveStore);

    impl TempStore {
        fn new(label: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("cartridge-sav-{label}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            let store = BatterySaveStore::open(&root).expect("open store");
            Self(root, store)
        }

        fn files(&self) -> Vec<PathBuf> {
            let mut files: Vec<PathBuf> = fs::read_dir(self.0.join("battery-saves"))
                .expect("list saves")
                .map(|e| e.expect("entry").path())
                .collect();
            files.sort();
            files
        }
    }

    impl Drop for TempStore {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn latest_battery_save_is_kept_per_project() {
        let t = TempStore::new("latest");
        // Ids that would escape the folder or collide on case-insensitive disks.
        let ids = ["p1", "P1", "../p1", "/p1", "a/b", "nul", ""];
        for (n, id) in (0u8..).zip(ids) {
            assert_eq!(t.1.read(id), Ok(StoredSave::Missing), "{id:?}");
            t.1.write(id, &[0xEE; 64]).expect("first write");
            t.1.write(id, &[n; 32]).expect("second write");
        }
        let reopened = BatterySaveStore::open(&t.0).expect("reopen");
        for (n, id) in (0u8..).zip(ids) {
            assert_eq!(reopened.read(id), Ok(StoredSave::Found(vec![n; 32])));
        }
        assert_eq!(t.files().len(), ids.len());
    }

    #[test]
    fn damaged_battery_save_files_are_set_aside_unchanged() {
        let t = TempStore::new("damaged");
        t.1.write("other", &[7; 64]).expect("write other");
        let other = fs::read(&t.files()[0]).expect("read other");
        fs::remove_file(&t.files()[0]).expect("remove other");
        t.1.write("p1", &[1; 64]).expect("write");
        let path = t.files()[0].clone();
        let good = fs::read(&path).expect("read");

        let mut flipped = good.clone();
        *flipped.last_mut().expect("byte") ^= 1;
        let mut newer_format = good.clone();
        newer_format[7] ^= 1;
        let cases = [
            Vec::new(),
            good[..good.len() - 1].to_vec(),
            good[..good.len() - 64].to_vec(),
            flipped,
            newer_format,
            other,
            vec![0; 1024 * 1024],
        ];
        for (n, bytes) in cases.iter().enumerate() {
            fs::write(&path, bytes).expect("damage");
            assert_eq!(t.1.read("p1"), Ok(StoredSave::Damaged), "case {n}");
            assert_eq!(t.1.read("p1"), Ok(StoredSave::Missing), "case {n}");
        }
        let kept: Vec<Vec<u8>> = t
            .files()
            .iter()
            .map(|p| fs::read(p).expect("kept file"))
            .collect();
        assert_eq!(kept.len(), cases.len());
        assert!(cases.iter().all(|c| kept.contains(c)));
    }

    #[test]
    fn unreadable_battery_save_is_an_error_not_a_blank_save() {
        let t = TempStore::new("unreadable");
        t.1.write("p1", &[1; 64]).expect("write");
        let path = t.files()[0].clone();
        fs::remove_file(&path).expect("remove");
        fs::create_dir(&path).expect("block the path");
        assert!(matches!(t.1.read("p1"), Err(PersistenceError::Io(_))));
        assert!(t.1.write("p1", &[2; 64]).is_err());
        // A save the reader would reject must not reach the disk.
        assert!(t.1.write("p2", &[]).is_err());
        assert!(t.1.write("p2", &vec![0; 1024 * 1024]).is_err());
        assert_eq!(t.files(), [path]);
    }
}
