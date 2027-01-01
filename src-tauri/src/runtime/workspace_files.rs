//! Reads a registered source folder without leaving it, and holds changes that aren't on disk.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::source_workspace::{resolve_confined_path, SourceWorkspaceError};
use crate::sdk::{
    AuthoringDiagnostic, DiagnosticSeverity, FilePatch, WorkspaceFiles, WorkspaceResult,
};

const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
const MAX_FILES: usize = 20_000;

/// What a file held on disk, or `None` when there was none.
type OnDisk = Option<Arc<[u8]>>;

pub(super) struct FolderFiles {
    root: PathBuf,
    disk: RefCell<BTreeMap<String, OnDisk>>,
    total: Cell<u64>,
    staged: BTreeMap<String, Arc<[u8]>>,
}

fn problem(code: &str, path: &str, message: String, fix: &str) -> Vec<AuthoringDiagnostic> {
    vec![AuthoringDiagnostic {
        code: code.into(),
        severity: DiagnosticSeverity::Error,
        resource_ref: None,
        field_path: None,
        message,
        constraints: BTreeMap::from([("file".into(), path.into())]),
        suggested_fix: Some(fix.into()),
    }]
}

fn cannot_read(path: &str, why: impl std::fmt::Display) -> Vec<AuthoringDiagnostic> {
    let message = format!("Cartridge can't read {path}: {why}");
    problem(
        "SOURCE_READ_FAILED",
        path,
        message,
        "Check the file and its permissions.",
    )
}

fn outside(path: &str, error: SourceWorkspaceError) -> Vec<AuthoringDiagnostic> {
    match error {
        SourceWorkspaceError::PathEscape { reason, .. } => {
            let message = format!("{path} isn't inside the source folder: {reason}");
            problem(
                "PATH_OUTSIDE_FOLDER",
                path,
                message,
                "Keep every file of the project in its own folder.",
            )
        }
        other => cannot_read(path, other),
    }
}

impl FolderFiles {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            disk: RefCell::default(),
            total: Cell::new(0),
            staged: BTreeMap::new(),
        }
    }

    /// The same folder with nothing staged.
    pub fn before(&self) -> Self {
        Self {
            root: self.root.clone(),
            disk: self.disk.clone(),
            total: self.total.clone(),
            staged: BTreeMap::new(),
        }
    }

    /// The staged files with what each held before, in path order.
    pub fn changes(&self) -> WorkspaceResult<Vec<(&str, OnDisk, &[u8])>> {
        let mut all = Vec::new();
        for (path, new) in &self.staged {
            let old = self.on_disk(path)?;
            if old.as_deref() != Some(new.as_ref()) {
                all.push((path.as_str(), old, new.as_ref()));
            }
        }
        Ok(all)
    }

    /// Takes all of the patches or none, so a refused resource leaves nothing behind.
    pub fn stage(&mut self, patches: Vec<FilePatch>) -> WorkspaceResult<()> {
        let mut problems = Vec::new();
        for patch in &patches {
            let path = &patch.rel_path;
            match resolve_confined_path(&self.root, path) {
                Err(error) => problems.extend(outside(path, error)),
                // Writing through a link would change a file nobody named.
                Ok(at) if at.full_path() != self.root.join(path) => {
                    let message = format!("{path} is a link to another file.");
                    problems.extend(problem(
                        "LINKED_FILE",
                        path,
                        message,
                        "Replace the link with a real file.",
                    ));
                }
                Ok(_) => {}
            }
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        let new = patches
            .into_iter()
            .map(|p| (p.rel_path, Arc::from(p.content)));
        self.staged.extend(new);
        Ok(())
    }

    fn on_disk(&self, path: &str) -> WorkspaceResult<OnDisk> {
        if let Some(known) = self.disk.borrow().get(path) {
            return Ok(known.clone());
        }
        if self.disk.borrow().len() >= MAX_FILES {
            return Err(cannot_read(
                path,
                format!("this request needs more than {MAX_FILES} files"),
            ));
        }
        let at = resolve_confined_path(&self.root, path).map_err(|e| outside(path, e))?;
        let bytes = self.read_bounded(path, at.full_path())?;
        self.disk.borrow_mut().insert(path.into(), bytes.clone());
        Ok(bytes)
    }

    fn read_bounded(&self, path: &str, at: &Path) -> WorkspaceResult<OnDisk> {
        match fs::metadata(at) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(cannot_read(path, e)),
            // Opening a pipe could wait forever.
            Ok(about) if !about.is_file() => return Err(cannot_read(path, "it isn't a file")),
            Ok(_) => {}
        }
        let left = MAX_TOTAL_BYTES.saturating_sub(self.total.get());
        let most = MAX_FILE_BYTES.min(left);
        let mut bytes = Vec::new();
        let file = fs::File::open(at).map_err(|e| cannot_read(path, e))?;
        file.take(most.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|e| cannot_read(path, e))?;
        if bytes.len() as u64 > most {
            return Err(cannot_read(
                path,
                format!("it is larger than the {most} bytes left to read"),
            ));
        }
        self.total
            .set(self.total.get().saturating_add(bytes.len() as u64));
        Ok(Some(bytes.into()))
    }
}

impl WorkspaceFiles for FolderFiles {
    fn read(&self, path: &str) -> WorkspaceResult<Option<Arc<[u8]>>> {
        match self.staged.get(path) {
            Some(new) => Ok(Some(Arc::clone(new))),
            None => self.on_disk(path),
        }
    }

    fn list(&self, dir: &str) -> WorkspaceResult<Vec<String>> {
        let at = resolve_confined_path(&self.root, dir).map_err(|e| outside(dir, e))?;
        let mut names = std::collections::BTreeSet::new();
        match fs::read_dir(at.full_path()) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(cannot_read(dir, e)),
            Ok(entries) => {
                for entry in entries.take(MAX_FILES) {
                    let entry = entry.map_err(|e| cannot_read(dir, e))?;
                    names.extend(entry.file_name().into_string().ok());
                }
            }
        }
        if names.len() >= MAX_FILES {
            return Err(cannot_read(
                dir,
                format!("it holds {MAX_FILES} files or more"),
            ));
        }
        let inside = format!("{dir}/");
        let staged = self
            .staged
            .keys()
            .filter_map(|path| path.strip_prefix(&inside));
        names.extend(
            staged
                .filter_map(|rest| rest.split('/').next())
                .map(String::from),
        );
        Ok(names.into_iter().collect())
    }

    fn exists(&self, path: &str) -> bool {
        self.staged.contains_key(path)
            || resolve_confined_path(&self.root, path).is_ok_and(|at| at.full_path().is_file())
    }
}
