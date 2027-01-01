//! The game's scripts as one text, in the order its main file puts the others.

use std::collections::{BTreeMap, BTreeSet};

use super::commands::statements;
use super::labels::{first_word, Block, ScriptFile};
use super::macro_text::without_macros;
use super::script_files::{parts, Part, ScriptFiles};

pub(super) struct Order<'s> {
    pub all: ScriptFile,
    scripts: &'s ScriptFiles,
    /// Which file the text from each place on is from.
    from: Vec<(usize, &'s str)>,
    seen: BTreeSet<&'s str>,
    /// Each Poryscript block, by its file and label.
    pory: BTreeMap<(&'s str, &'s str), &'s str>,
}

impl<'s> Order<'s> {
    /// `root` is the file the others are included from.
    pub fn read(scripts: &'s ScriptFiles, root: &str) -> Self {
        let mut order = Self {
            all: ScriptFile::new(root, String::new()),
            scripts,
            from: Vec::new(),
            seen: BTreeSet::new(),
            pory: BTreeMap::new(),
        };
        order.add(root);
        // A file nothing includes comes after no other.
        for root in &scripts.roots {
            order.all.text.push_str("Cartridge_Not_Included::\n\tend\n");
            order.add(root);
        }
        order.all = ScriptFile::new(root, order.all.text);
        order
    }

    /// Adds a file's text, with that of each file it includes where it includes it.
    fn add(&mut self, path: &str) {
        let scripts = self.scripts;
        let Some(file) = scripts.included(path) else {
            return;
        };
        if !self.seen.insert(&file.path) {
            return;
        }
        let made = file.path.ends_with(".pory").then(|| compiled(file));
        for block in file.blocks.iter().filter(|_| made.is_some()) {
            let text = file.masked.get(block.span.clone()).unwrap_or_default();
            let key = (&*file.path, &*block.label);
            self.pory.entry(key).or_insert(text);
        }
        let file_as_built = made.as_ref().unwrap_or(file);
        let masked = without_macros(&file_as_built.masked);
        let mut at = 0;
        self.from.push((self.all.text.len(), &file.path));
        for (line, part) in parts(&file_as_built.text) {
            let shown = masked.get(at..at + line.len()).unwrap_or_default();
            at += line.len();
            match part {
                Part::File(path) => {
                    self.add(path);
                    self.from.push((self.all.text.len(), &file.path));
                }
                Part::Header => {}
                Part::Text => self.add_line(shown),
            }
        }
        self.all.text.push('\n');
    }

    /// Adds a masked line with each of its labels at the start of one.
    fn add_line(&mut self, line: &str) {
        if !line.contains(':') || line.trim_start().starts_with('#') {
            return self.all.text.push_str(line);
        }
        for statement in line.split([';', '\n']) {
            let after = statements(statement).next().unwrap_or_default();
            let labels = statement.trim().strip_suffix(after).unwrap_or_default();
            let labels = labels.split(':').map(str::trim).filter(|l| !l.is_empty());
            for label in labels {
                self.all.text.push_str(&format!("{label}:\n"));
            }
            self.all.text.push_str(&format!("\t{after}\n"));
        }
    }

    /// The file a place in the text came from.
    pub fn file_at(&self, at: usize) -> &'s str {
        let after = self.from.partition_point(|(start, _)| *start <= at);
        let last = after.checked_sub(1).and_then(|n| self.from.get(n));
        last.map_or("", |(_, path)| path)
    }

    /// The lines of a block. For Poryscript those are in the file, as only its name is here.
    pub fn script(&self, block: &Block) -> String {
        let path = self.file_at(block.span.start);
        let pory = self.pory.get(&(path, &*block.label)).copied();
        let text = pory.or_else(|| self.all.text.get(block.span.clone()));
        text.unwrap_or_default().into()
    }
}

/// A Poryscript file's labels as assembly. It ends its own blocks, but not those in `raw`.
fn compiled(file: &ScriptFile) -> ScriptFile {
    let blocks = file.blocks.iter().map(|block| {
        let text = file.text.get(block.span.clone()).unwrap_or_default();
        if first_word(text).1.starts_with(':') {
            format!("{text}\n")
        } else {
            format!("{}::\n\tend\n", block.label)
        }
    });
    ScriptFile::new("", blocks.collect())
}
