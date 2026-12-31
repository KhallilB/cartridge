//! One look at a folder: each part is read at most once per request.

use std::cell::OnceCell;

use super::json::Json;
use super::labels::ScriptFiles;
use super::layout::{unmatched, Layout, LAYOUTS, MAP_GROUPS};
use super::problem::{keep, missing_file, unreadable};
use super::symbols::Symbols;
use crate::sdk::{FilePatch, StagedFiles, WorkspaceFiles, WorkspaceResult};

pub(super) struct Source<'f> {
    pub files: &'f dyn WorkspaceFiles,
    pub layout: Layout,
    maps: OnceCell<Vec<MapFile>>,
    symbols: OnceCell<Symbols>,
    scripts: OnceCell<ScriptFiles>,
}

/// One map's `map.json`.
#[derive(Debug, Clone)]
pub(super) struct MapFile {
    pub folder: String,
    pub path: String,
    pub text: String,
    /// The `MAP_` name.
    pub id: String,
    pub layout: Option<String>,
    /// The folder of the map whose people, doors and triggers this one uses.
    pub shares: Option<String>,
}

impl MapFile {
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
            scripts: OnceCell::new(),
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

    /// Adds what was found out about the names a change uses.
    pub fn noting(&self, mut staged: StagedFiles) -> StagedFiles {
        let known = self.symbols.get();
        staged
            .diagnostics
            .extend(known.map(Symbols::warnings).unwrap_or_default());
        staged
    }

    pub fn scripts(&self) -> WorkspaceResult<&ScriptFiles> {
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
        for group in strings(groups.raw("group_order"))? {
            folders.extend(strings(groups.raw(&group))?);
        }
        let (mut maps, mut problems) = (Vec::with_capacity(folders.len()), Vec::new());
        for folder in folders {
            maps.extend(keep(&mut problems, self.load_map(folder)));
        }
        problems.is_empty().then_some(maps).ok_or(problems)
    }

    fn load_map(&self, folder: String) -> WorkspaceResult<MapFile> {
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
        Ok(MapFile {
            folder,
            path,
            text,
            id,
            layout,
            shares,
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
