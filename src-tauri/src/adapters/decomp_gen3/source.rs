//! One look at a folder: each part is read at most once per request.

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use super::budget::Budget;
use super::c_scan::CSource;
use super::c_uses::Texts;
use super::json::Json;
use super::labels::words;
use super::layout::{unmatched, Layout, LAYOUTS, MAP_GROUPS};
use super::macro_calls::Macros;
use crate::sdk::{AuthoringDiagnostic, DiagnosticSeverity, FilePatch, StagedFiles, WorkspaceFiles, WorkspaceResult};
use super::made_names::MadeNames;
use super::problem::{Details, keep, line_of, missing_file, problem, unreadable};
use super::script_files::ScriptFiles;
use super::symbols::Symbols;
use super::text::Charmap;

pub(super) struct Source<'f> {
    pub files: &'f dyn WorkspaceFiles,
    pub layout: Layout,
    maps: OnceCell<Vec<MapFile>>,
    symbols: OnceCell<Symbols>,
    charmap: OnceCell<Charmap>,
    scripts: OnceCell<ScriptFiles>,
    texts: OnceCell<Texts>,
    macros: OnceCell<Macros>,
    made_names: OnceCell<MadeNames>,
    /// Shared by everything that writes macros out or works out what names stand for.
    pub budget: Rc<Budget>,
    /// What a check couldn't be sure of, for the person to look at.
    notes: RefCell<Vec<AuthoringDiagnostic>>,
}

/// One map's `map.json`.
#[derive(Debug, Clone)]
pub(super) struct MapFile {
    pub folder: String,
    pub path: String,
    pub text: String,
    /// The `MAP_` name.
    pub id: String,
    /// Its group, and its place in it.
    pub place: (i64, i64),
    pub layout: Option<String>,
    /// The map whose people, doors and triggers this one uses.
    pub shares: Option<String>,
    /// The map whose scripts this one runs instead of its own.
    pub scripts_from: Option<String>,
}

impl MapFile {
    /// Whether another map's `shared_..._map` means this one.
    pub fn is_called(&self, name: &str) -> bool {
        self.folder == name || self.id == name
    }

    pub fn shares_with(&self, owner: &Self) -> bool {
        self.shares
            .as_ref()
            .is_some_and(|name| owner.is_called(name))
    }

    pub fn json(&self) -> Json<'_> {
        Json {
            path: &self.path,
            text: &self.text,
        }
    }
}

impl<'f> Source<'f> {
    pub fn open(files: &'f dyn WorkspaceFiles) -> WorkspaceResult<Self> {
        Ok(Self {
            files,
            layout: Layout::detect(files).map_err(unmatched)?,
            maps: OnceCell::new(),
            symbols: OnceCell::new(),
            charmap: OnceCell::new(),
            scripts: OnceCell::new(),
            texts: OnceCell::new(),
            macros: OnceCell::new(),
            made_names: OnceCell::new(),
            budget: Rc::default(),
            notes: RefCell::default(),
        })
    }

    pub fn open_to_edit(files: &'f dyn WorkspaceFiles) -> WorkspaceResult<Self> {
        let source = Self::open(files)?;
        source.layout.refuse_edits()?;
        Ok(source)
    }

    pub fn read(&self, path: &str) -> WorkspaceResult<String> {
        self.read_if_any(path)?
            .ok_or_else(|| vec![missing_file(path)])
    }

    /// `None` when there is no such file. Text that isn't UTF-8 would be damaged by an edit.
    pub fn read_if_any(&self, path: &str) -> WorkspaceResult<Option<String>> {
        let Some(bytes) = self.files.read(path)? else {
            return Ok(None);
        };
        String::from_utf8(bytes.to_vec())
            .map(Some)
            .map_err(|_| vec![unreadable(path, 1, "this file isn't UTF-8 text")])
    }

    pub fn symbols(&self) -> WorkspaceResult<&Symbols> {
        once(&self.symbols, || Symbols::load(self.files))
    }

    pub fn note(&self, note: AuthoringDiagnostic) {
        let mut notes = self.notes.borrow_mut();
        if !notes.contains(&note) {
            notes.push(note);
        }
    }

    /// Adds what was found out about the names a change uses.
    pub fn noting(&self, mut staged: StagedFiles) -> StagedFiles {
        let known = self.symbols.get();
        staged
            .diagnostics
            .extend(known.map(Symbols::warnings).unwrap_or_default());
        staged
            .diagnostics
            .extend(self.notes.borrow().iter().cloned());
        staged
            .diagnostics
            .extend(self.budget.ran_out().then(stopped));
        staged
    }

    pub fn charmap(&self) -> WorkspaceResult<&Charmap> {
        once(&self.charmap, || Charmap::load(self))
    }

    /// Everything the game is built from, read once: each question about a use asks this.
    pub fn texts(&self) -> WorkspaceResult<&Texts> {
        once(&self.texts, || Texts::load(self))
    }

    /// Every assembly and script file, refused when a map could run one that can't be read.
    pub fn scripts(&self) -> WorkspaceResult<&ScriptFiles> {
        let known = self.known_scripts()?;
        if known.unread.is_empty() {
            return Ok(&self.texts()?.scripts);
        }
        Err(known.unread.clone())
    }

    /// What every macro and name in the project stands for.
    pub fn macros(&self) -> WorkspaceResult<&Macros> {
        once(&self.macros, || {
            Ok(Macros::of(self.texts()?, Rc::clone(&self.budget)))
        })
    }

    /// Every name that macros put together out of parts.
    pub fn made_names(&self) -> WorkspaceResult<&MadeNames> {
        once(&self.made_names, || {
            Ok(MadeNames::find(self.texts()?, self.macros()?))
        })
    }

    /// The map scripts that can be read, to show them or to find one.
    pub fn known_scripts(&self) -> WorkspaceResult<&ScriptFiles> {
        once(&self.scripts, || ScriptFiles::load(self))
    }

    /// Every map the game includes, in its own order.
    pub fn maps(&self) -> WorkspaceResult<&[MapFile]> {
        once(&self.maps, || self.load_maps()).map(Vec::as_slice)
    }

    pub fn map(&self, id: &str) -> WorkspaceResult<Option<&MapFile>> {
        Ok(self.maps()?.iter().find(|m| m.id == id))
    }

    fn load_maps(&self) -> WorkspaceResult<Vec<MapFile>> {
        let text = self.read(MAP_GROUPS)?;
        let json = Json {
            path: MAP_GROUPS,
            text: &text,
        };
        let groups = json.root()?;
        let strings = |raw: Option<&str>| -> WorkspaceResult<Vec<String>> {
            serde_json::from_str(raw.unwrap_or("null"))
                .map_err(|_| vec![unreadable(MAP_GROUPS, 1, "a list of names was expected")])
        };
        let mut folders = Vec::new();
        let by_name: BTreeMap<_, _> = groups
            .members
            .iter()
            .map(|(k, v)| (&**k, v.get()))
            .collect();
        for (at, group) in (0..).zip(strings(groups.raw("group_order"))?) {
            let here = (0..).zip(strings(by_name.get(&*group).copied())?);
            folders.extend(here.map(|(n, folder)| (folder, (at, n))));
        }
        let (mut maps, mut problems) = (Vec::with_capacity(folders.len()), Vec::new());
        for (folder, place) in folders {
            maps.extend(keep(&mut problems, self.load_map(folder, place)));
        }
        problems.is_empty().then_some(maps).ok_or(problems)
    }

    fn load_map(&self, folder: String, place: (i64, i64)) -> WorkspaceResult<MapFile> {
        if folder.is_empty() || !folder.bytes().all(super::c_scan::is_word) {
            let why = format!("{folder:?} isn't a map folder's name");
            return Err(vec![unreadable(MAP_GROUPS, 1, why)]);
        }
        let path = format!("data/maps/{folder}/map.json");
        let text = self.read(&path)?;
        let json = Json {
            path: &path,
            text: &text,
        };
        let root = json.root()?;
        let id = root
            .text("id")
            .ok_or_else(|| vec![unreadable(&path, 1, "this map has no \"id\"")])?;
        if !super::c_scan::is_name(&id) {
            let why = format!("{id:?} isn't a name the game's code can use");
            return Err(vec![unreadable(&path, 1, why)]);
        }
        let (layout, shares) = (root.text("layout"), root.text("shared_events_map"));
        let scripts_from = root.text("shared_scripts_map");
        Ok(MapFile {
            folder,
            path,
            text,
            id,
            place,
            layout,
            shares,
            scripts_from,
        })
    }

    /// How many squares across and down a map is.
    pub fn map_size(&self, map: &MapFile) -> WorkspaceResult<(i64, i64)> {
        let text = self.read(LAYOUTS)?;
        let json = Json {
            path: LAYOUTS,
            text: &text,
        };
        for raw in json.array(json.root()?.raw("layouts").unwrap_or("[]"))? {
            let layout = json.object(raw)?;
            if map.layout.is_none() || layout.text("id") != map.layout {
                continue;
            }
            let side = |key| {
                layout
                    .value(key)
                    .and_then(|v| v.as_i64())
                    .filter(|&n| n > 0)
            };
            if let (Some(width), Some(height)) = (side("width"), side("height")) {
                return Ok((width, height));
            }
        }
        let why = format!("the size of {} isn't in this file", map.id);
        Err(vec![unreadable(LAYOUTS, 1, why)])
    }
}

fn once<T>(cell: &OnceCell<T>, load: impl FnOnce() -> WorkspaceResult<T>) -> WorkspaceResult<&T> {
    if let Some(value) = cell.get() {
        return Ok(value);
    }
    let value = load()?;
    Ok(cell.get_or_init(|| value))
}

pub(super) fn whole_file(path: &str, text: String) -> FilePatch {
    FilePatch {
        rel_path: path.into(),
        expected_sha256: None,
        content: text.into_bytes(),
    }
}

/// Said once for the whole edit, since any answer after this may be missing something.
fn stopped() -> AuthoringDiagnostic {
    problem(
        "MACROS_NOT_FOLLOWED",
        None,
        "This project's macros take too much work to write out. Cartridge stopped before it had \
         looked at every use of what you changed.",
        "Look for other uses yourself, and build the project before you go on.",
    )
    .severity(DiagnosticSeverity::Warning)
}

pub(super) fn scan<'a>(path: &'a str, text: &'a str) -> WorkspaceResult<CSource<'a>> {
    CSource::scan(path, text).map_err(|(at, why)| vec![unreadable(path, line_of(text, at), why)])
}

/// Also knows which macros it can use set more than their own value, or can't be found.
pub(super) fn scan_to_edit<'a>(
    source: &Source<'_>,
    path: &'a str,
    text: &'a str,
) -> WorkspaceResult<CSource<'a>> {
    let mut c = scan(path, text)?;
    let (symbols, texts) = (source.symbols()?, source.texts()?);
    let mut extras = symbols.macros.clone();
    extras.add(&c);
    let name = path.rsplit('/').next().unwrap_or(path);
    for (other, text) in texts.c.iter().filter(|(other, _)| other != path) {
        // Any header could be in reach, but only C code that includes this file.
        if other.ends_with(".h") || (other.ends_with(".c") && text.contains(name)) {
            extras.add_from(text);
        }
    }
    let mut lost = extras.not_found(&c, symbols);
    for (other, text) in &texts.c {
        if other != path && !lost.is_empty() {
            words(text).for_each(|word| _ = lost.remove(word));
        }
    }
    extras.refuse(lost);
    extras.follow();
    c.extras = extras;
    Ok(c)
}
