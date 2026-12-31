//! Everything the game is built from, and which files name something.

use std::collections::{BTreeMap, BTreeSet};

use super::c_scan::{Built, CSource};
use super::labels::words;
use super::layout::ALL_SCRIPTS;
use super::macro_calls::{Macros, Piece};
use super::problem::{problem, Details};
use super::script_files::ScriptFiles;
use super::source::Source;
use crate::sdk::{AuthoringDiagnostic, DiagnosticSeverity, WorkspaceResult};

const MOST_FILES: usize = 3_000;
const MOST_FOLDERS: usize = 300;
const DEEPEST_FOLDER: usize = 16;
const MOST_BYTES: usize = 64 * 1024 * 1024;

/// The text of the project: the one place every search for a use looks in.
#[derive(Debug, Default)]
pub(super) struct Texts {
    /// Map scripts, and every other assembly file with what it includes.
    pub scripts: ScriptFiles,
    /// Each C or data file, by path.
    pub c: Vec<(String, String)>,
    /// Some file is missing or can't be read, or there are too many.
    pub incomplete: bool,
}

impl Texts {
    pub fn load(source: &Source<'_>) -> WorkspaceResult<Self> {
        let mut texts = Self::default();
        let mut roots = Vec::new();
        texts.incomplete = !each_file(source, |path, text| match text {
            Some(text) => texts.c.push((path.into(), text)),
            None => roots.push(path.to_string()),
        });
        // What the others include comes in its place there.
        roots.sort_by_key(|path| !path.ends_with(".s"));
        texts.scripts = source.known_scripts()?.and(source, &roots);
        texts.incomplete |= !texts.scripts.unread.is_empty();
        Ok(texts)
    }
}

/// Gives each file C code or data is in, and the path of each assembly file.
/// Says whether that was all of them.
fn each_file(source: &Source<'_>, mut look: impl FnMut(&str, Option<String>)) -> bool {
    let mut all = true;
    let mut folders = ["data", "asm", "include", "src"].map(String::from).to_vec();
    let (mut seen, mut files, mut bytes) = (0, 0, 0_usize);
    while let Some(folder) = folders.pop() {
        seen += 1;
        // A link to a folder above it would go down forever.
        let too_far = seen > MOST_FOLDERS || folder.matches('/').count() > DEEPEST_FOLDER;
        let inside = source.files.list(&folder).ok().filter(|_| !too_far);
        let Some(inside) = inside else {
            all = false;
            continue;
        };
        for name in inside {
            let path = format!("{folder}/{name}");
            let ends = |ends: &[&str]| ends.iter().any(|end| name.ends_with(end));
            // The rest of `data` is what these files include.
            if folder == "data" && (!ends(&[".s"]) || path == ALL_SCRIPTS) {
                continue;
            }
            let is_c = ends(&[".c", ".h", ".json"]);
            if !is_c && !ends(&[".s", ".inc", ".pory"]) {
                if !source.files.exists(&path) {
                    folders.push(path);
                }
                continue;
            }
            files += 1;
            if files > MOST_FILES || bytes > MOST_BYTES {
                return false;
            }
            if !is_c {
                look(&path, None);
                continue;
            }
            let Ok(Some(text)) = source.files.read(&path) else {
                all = false;
                continue;
            };
            bytes = bytes.saturating_add(text.len());
            look(&path, Some(String::from_utf8_lossy(&text).into_owned()));
        }
    }
    all
}

/// The C and data files that use one of these names.
pub(super) fn find(texts: &Texts, names: &BTreeSet<&str>) -> Vec<String> {
    let files = texts.c.iter();
    let files = files.filter(|(path, text)| !names_in(path, text, names, false).is_empty());
    files.map(|(path, _)| path.clone()).collect()
}

/// Which of these names C code or data already has, and where. What a search can't see is
/// noted for the person.
pub(super) fn taken(
    source: &Source<'_>,
    names: &BTreeSet<&str>,
) -> WorkspaceResult<BTreeMap<String, String>> {
    let texts = source.texts()?;
    let mut found = BTreeMap::new();
    for (path, text) in &texts.c {
        for name in names_in(path, text, names, true) {
            found.entry(name.into()).or_insert_with(|| path.clone());
        }
    }
    let free = names.iter().copied().filter(|n| !found.contains_key(*n));
    for note in unseen(source, &free.collect())? {
        source.note(note);
    }
    Ok(found)
}

/// Says when some file can't be searched, or puts a name together out of parts.
pub(super) fn unseen(
    source: &Source<'_>,
    names: &BTreeSet<&str>,
) -> WorkspaceResult<Vec<AuthoringDiagnostic>> {
    let (texts, macros) = (source.texts()?, source.macros()?);
    let mut notes: Vec<_> = names.iter().take(1).map(|name| incomplete(name)).collect();
    notes.retain(|_| texts.incomplete);
    for (name, file) in joined(texts, macros, names) {
        let message = format!("{file} joins parts into names, and one could be {name}.");
        let fix = format!("Look in {file} for what makes {name} before building.");
        let note = problem("NAME_MAY_BE_JOINED", None, message, fix);
        let note = note.with("symbol", name).with("used_by", file);
        notes.push(note.severity(DiagnosticSeverity::Warning));
    }
    Ok(notes)
}

/// The names a macro could put together out of what it is given, and where the macro is.
fn joined<'m>(
    texts: &Texts,
    macros: &'m Macros,
    names: &BTreeSet<&str>,
) -> BTreeMap<String, &'m str> {
    let mut made = BTreeMap::new();
    for (by, all) in macros.joining() {
        let could = |known: &dyn Fn(&str) -> bool| {
            let made = |name: &&&str| all.iter().any(|pieces| fits(name, pieces, known));
            names.iter().filter(made).copied().collect::<Vec<_>>()
        };
        if could(&|_| true).is_empty() {
            continue;
        }
        let given = macros.given(texts, &by.name);
        for name in could(&|part| given.contains(part)) {
            made.entry(name.to_string()).or_insert(by.file.as_str());
        }
    }
    made
}

/// Whether these pieces can make up the whole name.
fn fits(name: &str, pieces: &[Piece], known: &dyn Fn(&str) -> bool) -> bool {
    let mut starts = BTreeSet::from([0]);
    for piece in pieces {
        let mut next = BTreeSet::new();
        for at in starts {
            let rest = name.get(at..).unwrap_or_default();
            match piece {
                Piece::Text(text) if rest.starts_with(text) => {
                    next.insert(at + text.len());
                }
                Piece::Text(_) => {}
                Piece::Given => next.extend((1..=rest.len()).filter_map(|end| {
                    let part = rest.get(..end)?;
                    known(part).then_some(at + end)
                })),
            }
        }
        starts = next;
    }
    starts.contains(&name.len())
}

/// With `defined`, the file that defines a name counts too.
fn names_in<'n>(
    path: &str,
    text: &str,
    names: &BTreeSet<&'n str>,
    defined: bool,
) -> BTreeSet<&'n str> {
    let known = |word: &str| names.get(word).copied();
    let maybe: BTreeSet<_> = names.iter().copied().filter(|n| text.contains(n)).collect();
    if maybe.is_empty() {
        return maybe;
    }
    if path.ends_with(".json") {
        return words(text).filter_map(known).collect();
    }
    // A file that can't be followed may well use it.
    let Ok(c) = CSource::scan(text) else {
        return maybe;
    };
    let built = c.tokens.iter().filter(|t| t.built != Built::Never);
    let used = built.flat_map(|token| {
        let all = c.names_in(token);
        // The header that defines a name isn't using it.
        let defines = !defined && all.first() == Some(&"define");
        all.into_iter().skip(if defines { 2 } else { 0 })
    });
    used.filter_map(known).collect()
}

fn incomplete(what: &str) -> AuthoringDiagnostic {
    problem(
        "C_SEARCH_INCOMPLETE",
        None,
        format!("Not every file could be searched, so others may still use {what}."),
        format!("Search asm, data, src and include for {what} before building."),
    )
    .severity(DiagnosticSeverity::Warning)
}
