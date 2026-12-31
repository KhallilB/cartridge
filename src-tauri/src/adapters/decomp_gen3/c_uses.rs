//! Everything the game is built from, and which files name something.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

use super::c_scan::{is_word, Built, CSource};
use super::commands::is_set;
use super::labels::{first_word, words};
use super::layout::ALL_SCRIPTS;
use super::problem::{problem, Details};
use super::script_files::ScriptFiles;
use super::source::Source;
use super::symbols::{Symbols, CONSTANTS_DIR};
use crate::sdk::{AuthoringDiagnostic, DiagnosticSeverity, WorkspaceResult};

/// Room for a project twice as large as the largest one timed, in under 10 seconds an edit.
pub(super) const MOST_FILES: usize = 8_000;
pub(super) const MOST_FOLDERS: usize = 1_000;
const DEEPEST_FOLDER: usize = 16;
const MOST_BYTES: usize = 96 * 1024 * 1024;

/// The text of the project: the one place every search for a use looks in.
#[derive(Debug, Default)]
pub(super) struct Texts {
    /// Map scripts, and every other assembly file with what it includes.
    pub scripts: ScriptFiles,
    /// Each C or data file, by path.
    pub c: Vec<(String, Rc<str>)>,
    /// Some file is missing or can't be read, or there are too many.
    pub incomplete: bool,
    /// Whether every C and data file was read, whatever became of the scripts.
    pub all_c: bool,
}

impl Texts {
    pub fn load(source: &Source<'_>) -> WorkspaceResult<Self> {
        let mut texts = Self::default();
        let mut roots = Vec::new();
        texts.all_c = each_file(source, |path, text| match text {
            Some(text) => texts.c.push((path.into(), text.into())),
            None => roots.push(path.to_string()),
        });
        // What the others include comes in its place there.
        roots.sort_by_key(|path| !path.ends_with(".s") && !path.ends_with(".S"));
        texts.scripts = source.known_scripts()?.and(source, &roots);
        texts.incomplete = !texts.all_c || !texts.scripts.unread.is_empty();
        Ok(texts)
    }
}

/// Gives each file C code or data is in, and the path of each assembly file.
/// Says whether that was all of them.
fn each_file(source: &Source<'_>, mut look: impl FnMut(&str, Option<String>)) -> bool {
    let mut all = true;
    // The headers a list needs are near the top, so those come before what is deep in a folder.
    let mut folders = VecDeque::from(["include", "src", "data", "asm"].map(String::from));
    let (mut seen, mut files, mut bytes) = (0, 0, 0_usize);
    while let Some(folder) = folders.pop_front() {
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
            if folder == "data" && (!ends(&[".s", ".S"]) || path == ALL_SCRIPTS) {
                continue;
            }
            let is_c = ends(&[".c", ".h", ".json"]);
            if !is_c && !ends(&[".s", ".S", ".inc", ".pory"]) {
                if !source.files.exists(&path) {
                    folders.push_back(path);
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

/// One of these new names that something in the project already has, and where.
pub(super) fn first_taken(
    source: &Source<'_>,
    names: &BTreeSet<&str>,
) -> WorkspaceResult<Option<(String, String)>> {
    let in_c = taken(source, names)?.pop_first();
    let in_scripts = || in_scripts(source.texts().ok()?, names);
    Ok(in_c.or_else(|| in_scripts().map(|(name, path)| (name.into(), path.into()))))
}

/// The first script or other assembly file that has one of these names, whatever it is there.
pub(super) fn in_scripts<'t, 'n>(
    texts: &'t Texts,
    names: &BTreeSet<&'n str>,
) -> Option<(&'n str, &'t str)> {
    texts.scripts.files.iter().find_map(|file| {
        let name = words(&file.masked).find_map(|word| names.get(word).copied());
        name.map(|name| (name, file.path.as_str()))
    })
}

/// Also knows the names with these prefixes that C code outside the constants gives a number.
pub(super) fn add_numbered(
    source: &Source<'_>,
    prefixes: &[&str],
    known: &mut Symbols,
) -> WorkspaceResult<()> {
    let in_constants = |path: &str| {
        let name = path.strip_prefix(CONSTANTS_DIR);
        name.is_some_and(|name| name.matches('/').count() == 1)
    };
    let texts = source.texts()?;
    for (path, text) in &texts.c {
        let is_c = !path.ends_with(".json");
        if is_c && !in_constants(path) && prefixes.iter().any(|p| text.contains(p)) {
            known.add_from(path, text, prefixes);
        }
    }
    if let Some(prefix) = prefixes.first().filter(|_| texts.incomplete) {
        source.note(incomplete(prefix));
    }
    Ok(())
}

/// Says when some file can't be searched, or puts a name together out of parts.
pub(super) fn unseen(
    source: &Source<'_>,
    names: &BTreeSet<&str>,
) -> WorkspaceResult<Vec<AuthoringDiagnostic>> {
    let (texts, made) = (source.texts()?, source.made_names()?);
    let mut notes: Vec<_> = names.iter().take(1).map(|name| incomplete(name)).collect();
    notes.retain(|_| texts.incomplete);
    for name in names {
        let Some(file) = made.maker(source.macros()?, name) else {
            continue;
        };
        let message = format!("{file} joins parts into names, and one could be {name}.");
        let fix = format!("Look in {file} for what makes {name} before building.");
        let note = problem("NAME_MAY_BE_JOINED", None, message, fix);
        let note = note.with("symbol", *name).with("used_by", file);
        notes.push(note.severity(DiagnosticSeverity::Warning));
    }
    Ok(notes)
}

/// With `defined`, the file that defines a name counts too.
fn names_in<'n>(
    path: &str,
    text: &str,
    names: &BTreeSet<&'n str>,
    defined: bool,
) -> BTreeSet<&'n str> {
    let known = |word: &str| names.get(word).copied();
    // Looking for each of many names would read the text as often.
    let maybe: BTreeSet<_> = match names.len() {
        0..=8 => names.iter().copied().filter(|n| text.contains(n)).collect(),
        _ => words(text).filter_map(known).collect(),
    };
    let is_json = path.ends_with(".json");
    let mut lines = String::new();
    if !is_json && text.contains("asm") {
        lines = in_asm(text);
    }
    if path.ends_with(".h") && !maybe.is_empty() {
        lines += &in_macros(text);
    }
    let used: BTreeSet<_> = words(&lines).filter_map(known).collect();
    if !used.is_empty() {
        let in_code = in_code(text, names, maybe, defined);
        return used.into_iter().chain(in_code).collect();
    }
    if is_json {
        return words(text).filter_map(known).collect();
    }
    in_code(text, names, maybe, defined)
}

fn in_code<'n>(
    text: &str,
    names: &BTreeSet<&'n str>,
    maybe: BTreeSet<&'n str>,
    defined: bool,
) -> BTreeSet<&'n str> {
    let known = |word: &str| names.get(word).copied();
    if maybe.is_empty() {
        return maybe;
    }
    // A file that can't be followed may well use it.
    let Ok(c) = CSource::scan("", text) else {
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

/// The lines of a header that are for the assembler, where quotes hold no text.
fn in_macros(text: &str) -> String {
    let mut depth = 0_usize;
    let inside = text.split_inclusive('\n').filter(|line| {
        let (word, _) = first_word(line);
        depth += usize::from(word.eq_ignore_ascii_case(".macro"));
        let inside = depth > 0 || is_set(word);
        depth = depth.saturating_sub(usize::from(word.eq_ignore_ascii_case(".endm")));
        inside
    });
    inside.collect()
}

/// The assembly inside each `asm("...")` of a C file, with strings next to each other as one.
fn in_asm(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some(at) = rest.find("asm") {
        let before = rest.get(..at).unwrap_or_default().trim_end_matches('_');
        let starts = !before.bytes().next_back().is_some_and(is_word);
        rest = rest.get(at + 3..).unwrap_or_default();
        let mut after = rest.trim_start_matches('_').trim_start();
        for how in ["__volatile__", "volatile", "inline", "goto"] {
            after = after.strip_prefix(how).unwrap_or(after).trim_start();
        }
        if !starts || !after.starts_with('(') {
            continue;
        }
        let (mut quoted, mut escaped, mut depth) = (false, false, 0_usize);
        let end = after.char_indices().find(|(_, c)| {
            let ends = !escaped && *c == '"';
            escaped = quoted && *c == '\\' && !escaped;
            quoted ^= ends;
            if quoted && !ends {
                out.push(*c);
            } else if !quoted && !ends && !c.is_whitespace() {
                out.push(' ');
                depth += usize::from(*c == '(');
                depth = depth.saturating_sub(usize::from(*c == ')'));
            }
            !quoted && (depth == 0 || *c == ';')
        });
        out.push('\n');
        rest = end.and_then(|(end, _)| after.get(end..)).unwrap_or("");
    }
    out
}

/// Said when a C file that wasn't searched may give this list macros of its own.
pub(super) fn list_not_found(list: &str) -> AuthoringDiagnostic {
    problem(
        "C_SEARCH_INCOMPLETE",
        None,
        format!("Not every file could be searched, and none that was includes {list}."),
        format!("Check that what includes {list} doesn't change what its macros mean."),
    )
    .severity(DiagnosticSeverity::Warning)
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
