//! Every script file the game builds from, however many files include each other.

use std::collections::{BTreeMap, BTreeSet};

use super::labels::{first_word, mask, refuse_unclosed, script_path, Block, ScriptFile};
use super::layout::{ALL_SCRIPTS, EVENT_MACROS};
use super::problem::{line_of, unreadable};
use super::source::Source;
use crate::sdk::{AuthoringDiagnostic, WorkspaceResult};

/// How deep files that include each other are followed.
const MOST_DEEP: usize = 16;

/// Hand-written script files, by path: a `.pory` stands in for the `.inc` made from it.
#[derive(Debug, Default, Clone)]
pub(super) struct ScriptFiles {
    pub files: Vec<ScriptFile>,
    /// The files looked in first, which include the others.
    pub roots: Vec<String>,
    /// The file each label is in.
    labels: BTreeMap<String, usize>,
    /// Each file that is missing or can't be read to its end.
    pub unread: Vec<AuthoringDiagnostic>,
}

impl ScriptFiles {
    pub fn load(source: &Source<'_>) -> WorkspaceResult<Self> {
        let mut found = Found::new(source);
        found.follow(ALL_SCRIPTS);
        found.follow(EVENT_MACROS);
        let mut paths = Vec::new();
        for map in source.maps()? {
            let folder = format!("data/maps/{}", map.folder);
            paths.push(script_path(source, &folder, "scripts"));
        }
        for name in source.files.list("data/scripts")? {
            let stem = name.strip_suffix(".inc");
            if let Some(stem) = stem.or_else(|| name.strip_suffix(".pory")) {
                paths.push(script_path(source, "data/scripts", stem));
            }
        }
        // Not every map has a file of its own.
        for path in paths.iter().filter(|path| source.files.exists(path)) {
            found.follow(path);
        }
        Ok(found.finish())
    }

    /// These files, with others the game is built from and what they include.
    pub fn and(&self, source: &Source<'_>, roots: &[String]) -> Self {
        let mut found = Found::new(source);
        for file in &self.files {
            found.seen.insert(file.path.clone());
            found.files.insert(file.path.clone(), file.clone());
        }
        found.roots.clone_from(&self.roots);
        for root in roots {
            found.follow(root);
        }
        found.finish()
    }

    /// The file an `.include` of this path brings in.
    pub fn included(&self, path: &str) -> Option<&ScriptFile> {
        let made_from = path.strip_suffix(".inc").map(|stem| format!("{stem}.pory"));
        let is_it = |f: &&ScriptFile| f.path == path || Some(&f.path) == made_from.as_ref();
        self.files.iter().find(is_it)
    }

    pub fn find(&self, label: &str) -> Option<(&ScriptFile, &Block)> {
        let file = self.files.get(*self.labels.get(label)?)?;
        Some((file, file.blocks.iter().find(|b| b.label == label)?))
    }

    pub fn labels(&self) -> impl Iterator<Item = &str> {
        self.labels.keys().map(String::as_str)
    }
}

struct Found<'s, 'f> {
    source: &'s Source<'f>,
    files: BTreeMap<String, ScriptFile>,
    roots: Vec<String>,
    seen: BTreeSet<String>,
    unread: Vec<AuthoringDiagnostic>,
}

impl<'s, 'f> Found<'s, 'f> {
    fn new(source: &'s Source<'f>) -> Self {
        Self {
            source,
            files: BTreeMap::new(),
            roots: Vec::new(),
            seen: BTreeSet::new(),
            unread: Vec::new(),
        }
    }

    fn follow(&mut self, root: &str) {
        self.roots.push(root.into());
        let mut next = vec![(root.to_string(), 0, (root.to_string(), 1))];
        while let Some((path, deep, (from, line))) = next.pop() {
            let path = match path.strip_suffix(".inc").and_then(|s| s.rsplit_once('/')) {
                Some((dir, stem)) => script_path(self.source, dir, stem),
                None => path,
            };
            if is_made(&path) || !self.seen.insert(path.clone()) {
                continue;
            }
            let mut refuse = |why: String| self.unread.push(unreadable(&from, line, why));
            if deep > MOST_DEEP {
                refuse(format!("{path} is included too deep to be followed"));
                continue;
            }
            let text = match self.source.read_if_any(&path) {
                Ok(Some(text)) => text,
                Ok(None) => {
                    let what = if path.is_empty() { "a file" } else { &path };
                    refuse(format!(
                        "{what} is included here but can't be found, so its scripts can't be checked"
                    ));
                    continue;
                }
                Err(problems) => {
                    self.unread.extend(problems);
                    continue;
                }
            };
            let pory = path.ends_with(".pory");
            self.unread.extend(
                refuse_unclosed(&path, &text, pory)
                    .err()
                    .unwrap_or_default(),
            );
            let mut at = 0;
            for (line, part) in parts(&text) {
                if let Part::File(file) = part {
                    let place = (path.clone(), line_of(&text, at));
                    next.push((file.into(), deep + 1, place));
                }
                at += line.len();
            }
            let file = ScriptFile::new(&path, text);
            self.files.insert(path, file);
        }
    }

    fn finish(self) -> ScriptFiles {
        let files: Vec<_> = self.files.into_values().collect();
        let mut labels = BTreeMap::new();
        for (n, file) in files.iter().enumerate() {
            for block in &file.blocks {
                labels.entry(block.label.clone()).or_insert(n);
            }
        }
        ScriptFiles {
            files,
            roots: self.roots,
            labels,
            unread: self.unread,
        }
    }
}

/// Whether the map tool makes this file, only from what the maps already say.
fn is_made(path: &str) -> bool {
    let name = path
        .strip_prefix("data/maps/")
        .map(|p| p.rsplit('/').next());
    let made = [
        "events.inc",
        "headers.inc",
        "header.inc",
        "connections.inc",
        "groups.inc",
    ];
    name.flatten().is_some_and(|name| made.contains(&name))
        || path
            .strip_prefix("data/layouts/")
            .is_some_and(|p| p.ends_with(".inc"))
}

/// What a line of a script file brings in.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Part<'t> {
    Text,
    /// A C header, which holds no scripts.
    Header,
    /// Empty when the line doesn't say which file in plain text.
    File(&'t str),
}

/// Each line, and the file it includes.
pub(super) fn parts(text: &str) -> impl Iterator<Item = (&str, Part<'_>)> {
    let shown = mask(text, &["@", "//"]);
    let at: Vec<_> = shown.split_inclusive('\n').map(include_at).collect();
    text.split_inclusive('\n').zip(at).map(|(line, at)| {
        let Some(at) = at else {
            return (line, Part::Text);
        };
        let rest = line.get(at..).unwrap_or_default();
        let quoted = rest.split('"').nth(1).unwrap_or_default();
        let is_header = quoted.ends_with(".h") || rest.contains('<');
        let file = if is_header {
            Part::Header
        } else {
            Part::File(quoted)
        };
        (line, file)
    })
}

/// Where a line's `.include` or `#include` is, with comments and quoted text blank in `shown`.
fn include_at(shown: &str) -> Option<usize> {
    let directive = shown.trim_start().strip_prefix('#');
    if directive.is_some_and(|d| first_word(d).0 == "include") {
        return shown.find("include");
    }
    let shown = shown.to_ascii_lowercase();
    let at = shown.find(".include")?;
    (first_word(shown.get(at..)?).0 == ".include").then_some(at)
}
