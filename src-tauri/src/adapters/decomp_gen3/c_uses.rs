//! Which C files name something, so a change to it can point them out.

use std::collections::BTreeSet;

use super::c_scan::CSource;
use super::problem::{problem, Details};
use super::source::Source;
use crate::sdk::{AuthoringDiagnostic, DiagnosticSeverity};

const MOST_FILES: usize = 3_000;
const MOST_FOLDERS: usize = 300;
const DEEPEST_FOLDER: usize = 16;
const MOST_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Default)]
pub(super) struct CUses {
    pub files: Vec<String>,
    /// The search gave up before it had seen every file.
    pub incomplete: bool,
}

/// Looks through every C and data file under `src` and `include`.
pub(super) fn find(source: &Source<'_>, names: &BTreeSet<&str>) -> CUses {
    search(source, names, false)
}

/// Whether a new name is free. A search that can't finish is noted for the person.
pub(super) fn is_free(source: &Source<'_>, name: &str) -> bool {
    let found = search(source, &[name].into(), true);
    if found.incomplete && found.files.is_empty() {
        source.note(incomplete(name));
    }
    found.files.is_empty()
}

/// With `defined`, the file that defines a name counts too.
fn search(source: &Source<'_>, names: &BTreeSet<&str>, defined: bool) -> CUses {
    let mut found = CUses::default();
    let mut folders = vec!["include".to_string(), "src".to_string()];
    let (mut seen, mut files, mut bytes) = (0, 0, 0_usize);
    while let Some(folder) = folders.pop() {
        seen += 1;
        // A link to a folder above it would go down forever.
        let too_far = seen > MOST_FOLDERS || folder.matches('/').count() > DEEPEST_FOLDER;
        let inside = source.files.list(&folder).ok().filter(|_| !too_far);
        let Some(inside) = inside else {
            found.incomplete = true;
            continue;
        };
        for name in inside {
            let path = format!("{folder}/{name}");
            if ![".c", ".h", ".json"].iter().any(|end| name.ends_with(end)) {
                if !source.files.exists(&path) {
                    folders.push(path);
                }
                continue;
            }
            files += 1;
            if files > MOST_FILES || bytes > MOST_BYTES {
                found.incomplete = true;
                return found;
            }
            let Ok(Some(text)) = source.files.read(&path) else {
                found.incomplete = true;
                continue;
            };
            bytes = bytes.saturating_add(text.len());
            let text = String::from_utf8_lossy(&text);
            if names_any(&text, names, (name.ends_with(".json"), defined)) {
                found.files.push(path);
            }
        }
    }
    found
}

fn names_any(text: &str, names: &BTreeSet<&str>, (is_data, defined): (bool, bool)) -> bool {
    if !names.iter().any(|name| text.contains(name)) {
        return false;
    }
    if is_data {
        let mut words = text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        return words.any(|word| names.contains(word));
    }
    // A file that can't be followed may well use it.
    let Ok(c) = CSource::scan(text) else {
        return true;
    };
    let in_token = |token| {
        let all = c.names_in(token);
        // The header that defines a name isn't using it.
        let defines = !defined && all.first() == Some(&"define");
        let mut used = all.iter().skip(if defines { 2 } else { 0 });
        used.any(|name| names.contains(name))
    };
    c.tokens.iter().any(in_token)
}

pub(super) fn incomplete(what: &str) -> AuthoringDiagnostic {
    problem(
        "C_SEARCH_INCOMPLETE",
        None,
        format!("Not every C file could be searched, so others may still use {what}."),
        format!("Search src and include for {what} before building."),
    )
    .severity(DiagnosticSeverity::Warning)
}
