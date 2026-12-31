//! What each item of a C list sets once its macros are written out, which can be more than one field.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use super::c_scan::{Built, CSource, Token, TokenKind};
use super::c_uses::Texts;
use super::labels::join_lines;
use super::macro_calls::Macros;
use super::source::Source;
use super::symbols::Symbols;
use super::write_out::Writer;

/// What an item sets besides its own field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Extra {
    fields: BTreeSet<String>,
    /// Why nobody can tell what else it sets.
    pub unclear: Option<String>,
}

impl Extra {
    pub fn may_set(&self, field: &str) -> bool {
        self.unclear.is_some() || self.fields.contains(field)
    }

    fn unclear(why: impl Into<String>) -> Self {
        Self {
            fields: BTreeSet::new(),
            unclear: Some(why.into()),
        }
    }
}

/// Every macro one C list can use: those of any header, and of each C file that includes the list.
#[derive(Debug)]
pub(super) struct Reach {
    macros: Macros,
    /// The macros that open or close a bracket without its other half.
    uneven: BTreeSet<String>,
    files: BTreeMap<String, Rc<str>>,
    /// Names that are variables or `enum` members, not macros.
    declared: OnceCell<BTreeSet<String>>,
    /// Whether some file wasn't searched.
    incomplete: bool,
    /// Whether a C file that includes the list was found.
    is_included: bool,
}

impl Reach {
    pub fn of(source: &Source<'_>, list: &str, texts: &Texts) -> Self {
        let mut files = BTreeMap::new();
        let includers = including(texts, list);
        let is_included = !includers.is_empty();
        let is_start =
            |path: &str| path.ends_with(".h") || path == list || includers.contains(path);
        let mut next = Vec::new();
        for (path, text) in texts.c.iter().filter(|(path, _)| is_start(path)) {
            next.push(path.clone());
            files.insert(path.clone(), Rc::clone(text));
        }
        let known = Known::of(texts);
        let mut missing = BTreeSet::new();
        while let Some(path) = next.pop() {
            let text = files.get(&path).map_or("", |text| &**text);
            let mut new = Vec::new();
            for name in includes(text).flatten() {
                if known.ending_with(name).any(|path| files.contains_key(path)) {
                    continue;
                }
                let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
                if !missing.contains(&(folder.to_string(), name.to_string())) {
                    match read_included(source, folder, name) {
                        Some(found) => new.push(found),
                        None => _ = missing.insert((folder.into(), name.into())),
                    }
                }
            }
            for (path, text) in new {
                files.entry(path).or_insert_with_key(|path| {
                    next.push(path.clone());
                    text
                });
            }
        }
        let mut macros = Macros::with(Rc::clone(&source.budget));
        for (path, text) in &files {
            add_defines(&mut macros, path, text);
        }
        macros.find_opens();
        Self {
            uneven: macros.leading_to(&|found| !is_even(&found.body)),
            macros,
            files,
            declared: OnceCell::new(),
            incomplete: !texts.all_c,
            is_included,
        }
    }

    pub fn may_miss_a_list(&self) -> bool {
        self.incomplete && !self.is_included
    }

    /// What an item sets besides its first field, if anything.
    pub fn extra(&self, symbols: &Symbols, c: &CSource<'_>, item: &[Token]) -> Option<Extra> {
        let (mut text, mut depth) = (String::new(), 0_usize);
        for token in item.iter().filter(|t| t.kind != TokenKind::Directive) {
            let word = c.str(token);
            if self.uneven.contains(word) {
                let why = format!("uses {word}, which has a bracket without its other half");
                return Some(Extra::unclear(why));
            }
            // A comma in a `{ }` starts an item of its own.
            depth -= usize::from(token.kind == TokenKind::Mark(b'}') && depth > 0);
            if depth == 0 {
                text.push_str(word);
                text.push(' ');
            }
            depth += usize::from(token.kind == TokenKind::Mark(b'{'));
        }
        self.macros.budget.start();
        let mut writer = Writer::new(&self.macros, "", false);
        let ways = writer.in_c(&text);
        if writer.unclear {
            return Some(Extra::unclear(
                "has macros that couldn't be written out in full",
            ));
        }
        let mut all = Extra::default();
        for way in ways {
            let found = self.fields(symbols, &way);
            all.fields.extend(found.fields);
            all.unclear = all.unclear.or(found.unclear);
        }
        (all != Extra::default()).then_some(all)
    }

    /// What an item with its macros written out sets, apart from its first field.
    fn fields(&self, symbols: &Symbols, text: &str) -> Extra {
        const ODD: &str = "has something else after a comma";
        let Ok(c) = CSource::scan("", text) else {
            return Extra::unclear("can't be followed once its macros are written out");
        };
        let mut found = Extra::default();
        let (mut depth, mut braces) = (0_usize, 0_usize);
        for (n, token) in c.tokens.iter().enumerate() {
            let after = c.tokens.get(n + 1..).unwrap_or_default();
            let before = n.checked_sub(1).and_then(|n| c.tokens.get(n));
            match token.kind {
                TokenKind::Mark(b'(' | b'[' | b'{') => depth += 1,
                TokenKind::Mark(b')' | b']' | b'}') if depth == 0 => return Extra::unclear(ODD),
                TokenKind::Mark(b')' | b']' | b'}') => depth -= 1,
                TokenKind::Mark(b',') if depth == 0 && !after.is_empty() => {
                    let Some(name) = field_name(&c, after) else {
                        return Extra::unclear(ODD);
                    };
                    found.fields.extend(self.names_of(name));
                }
                TokenKind::Mark(b'.') if n == 0 => {
                    let name = field_name(&c, &c.tokens).unwrap_or_default();
                    let names = self.names_of(name).into_iter();
                    found.fields.extend(names.filter(|new| new != name));
                }
                TokenKind::Name if braces == 0 => {
                    let is_field = before.is_some_and(|t| t.kind == TokenKind::Mark(b'.'));
                    let calls = after
                        .first()
                        .is_some_and(|t| t.kind == TokenKind::Mark(b'('));
                    let name = c.str(token);
                    if !is_field && self.is_lost(symbols, name, calls) {
                        return Extra::unclear(self.why_lost(name));
                    }
                }
                _ => {}
            }
            braces += usize::from(token.kind == TokenKind::Mark(b'{'));
            braces = braces.saturating_sub(usize::from(token.kind == TokenKind::Mark(b'}')));
        }
        if depth > 0 {
            return Extra::unclear(ODD);
        }
        found
    }

    /// Every name a field may have once `#define` is done with it.
    fn names_of(&self, field: &str) -> Vec<String> {
        let mut writer = Writer::new(&self.macros, "", true);
        let ways = writer.in_c(field).into_iter();
        ways.map(|way| way.trim().to_string()).collect()
    }

    /// Whether a name is a macro whose text nobody could find.
    fn is_lost(&self, symbols: &Symbols, name: &str, calls: bool) -> bool {
        use super::macro_text::Kind;
        const BUILT_IN: &[&str] = &[
            "_", "sizeof", "offsetof", "typeof", "defined", "TRUE", "FALSE", "NULL", "const",
            "struct", "union", "enum", "void", "char", "short", "int", "long", "signed",
            "unsigned",
        ];
        // The compiler brings names such as `size_t` and `__builtin_...` itself.
        let reserved = |b: &u8| *b == b'_' || b.is_ascii_uppercase();
        let second = name
            .strip_prefix('_')
            .and_then(|rest| rest.as_bytes().first());
        let is_own = name.ends_with("_t") || second.is_some_and(reserved);
        if is_own || BUILT_IN.contains(&name) || name.starts_with("INCBIN_") {
            return false;
        }
        match self.macros.in_c(name) {
            // One still here with its brackets leads back to itself.
            Some((_, all)) => calls && all.iter().any(|m| m.kind == Kind::Call),
            None => !symbols.may_have(name) && !self.declared().contains(name),
        }
    }

    fn why_lost(&self, name: &str) -> String {
        if self.macros.in_c(name).is_some() {
            return format!("uses {name}, which leads back to itself");
        }
        if self.incomplete {
            return format!("uses {name}, and not every file could be searched for it");
        }
        format!("uses {name}, which isn't defined in this folder")
    }

    fn declared(&self) -> &BTreeSet<String> {
        self.declared.get_or_init(|| {
            let mut all = BTreeSet::new();
            for (path, text) in &self.files {
                if let Ok(c) = CSource::scan(path, text) {
                    all.extend(declared(&c).map(String::from));
                }
            }
            all
        })
    }
}

/// The name in `.name =`.
fn field_name<'a>(c: &CSource<'a>, tokens: &[Token]) -> Option<&'a str> {
    let [dot, name, equals, ..] = tokens else {
        return None;
    };
    let is_field = dot.kind == TokenKind::Mark(b'.')
        && name.kind == TokenKind::Name
        && equals.kind == TokenKind::Mark(b'=');
    is_field.then(|| c.str(name))
}

/// Each member of an `enum`, and each type, field and variable. One all in capitals may be
/// a macro, so it counts only when it is given a value or a size.
fn declared<'c>(c: &'c CSource<'_>) -> impl Iterator<Item = &'c str> {
    let (mut in_enum, mut open, mut depth) = (false, false, 0_usize);
    let after = c.tokens.iter().skip(1).map(|t| t.kind);
    let after = after.chain([TokenKind::Directive]);
    c.tokens
        .iter()
        .zip(after)
        .filter_map(move |(token, after)| {
            match token.kind {
                TokenKind::Mark(b'{') => {
                    depth += 1;
                    open |= std::mem::take(&mut in_enum);
                }
                TokenKind::Mark(b'}') => {
                    depth = depth.saturating_sub(1);
                    open = false;
                }
                TokenKind::Mark(b';' | b'(' | b')') => in_enum = false,
                TokenKind::Name if token.built != Built::Never => {
                    let name = c.str(token);
                    in_enum |= name == "enum";
                    let has_value = matches!(after, TokenKind::Mark(b'[' | b'='));
                    let is_plain = name.bytes().any(|b| b.is_ascii_lowercase());
                    // One in a `struct` is a field, which `sizeof` can name.
                    let is_field = matches!(after, TokenKind::Mark(b';' | b'['));
                    let is_variable = match is_plain {
                        true => depth == 0 || is_field,
                        false => depth == 0 && has_value,
                    };
                    let ends = matches!(after, TokenKind::Mark(b',' | b'=' | b'}'));
                    let is_member = open && (ends || after == TokenKind::Directive);
                    return (is_variable || is_member).then_some(name);
                }
                _ => {}
            }
            None
        })
}

/// Adds each macro a build may have. In a file that can't be followed, any line may count.
fn add_defines(macros: &mut Macros, path: &str, text: &str) {
    let Ok(c) = CSource::scan(path, text) else {
        return macros.add_defines(path, &join_lines(text));
    };
    let lines = c.tokens.iter();
    let lines = lines.filter(|t| t.kind == TokenKind::Directive && t.built != Built::Never);
    for line in lines {
        if c.directive(line).is_some_and(|(word, _)| word == "define") {
            macros.add_defines(path, &join_lines(c.str(line)));
        }
    }
}

fn is_even(body: &str) -> bool {
    let Ok(c) = CSource::scan("", body) else {
        return false;
    };
    let mut open = Vec::new();
    for token in &c.tokens {
        match token.kind {
            TokenKind::Mark(b'(') => open.push(b')'),
            TokenKind::Mark(b'[') => open.push(b']'),
            TokenKind::Mark(b'{') => open.push(b'}'),
            TokenKind::Mark(mark @ (b')' | b']' | b'}')) if open.pop() != Some(mark) => {
                return false;
            }
            _ => {}
        }
    }
    open.is_empty()
}

/// What each `#include` names. `None` is one only a build can work out.
fn includes(text: &str) -> impl Iterator<Item = Option<&str>> {
    text.lines().filter_map(|line| {
        let line = line.trim_start().strip_prefix('#')?.trim_start();
        let name = line.strip_prefix("include")?.trim_start();
        let quoted = name.strip_prefix('"').and_then(|n| n.split_once('"'));
        let angled = || name.strip_prefix('<').and_then(|n| n.split_once('>'));
        Some(quoted.or_else(angled).map(|(name, _)| name))
    })
}

/// The files of a folder by the last part of their path.
struct Known<'t>(BTreeMap<&'t str, Vec<&'t str>>);

impl<'t> Known<'t> {
    fn of(texts: &'t Texts) -> Self {
        let mut all = BTreeMap::<_, Vec<_>>::new();
        for (path, _) in &texts.c {
            let name = path.rsplit('/').next().unwrap_or(path);
            all.entry(name).or_default().push(path.as_str());
        }
        Self(all)
    }

    /// Each file an `#include` of this could mean, whatever folders a build looks in.
    fn ending_with<'s>(&'s self, name: &'s str) -> impl Iterator<Item = &'t str> + 's {
        let rest = without_dots(name);
        let last = rest.rsplit('/').next().unwrap_or(rest);
        let all = self.0.get(last).into_iter().flatten().copied();
        all.filter(move |path| {
            let before = path.strip_suffix(rest);
            before.is_some_and(|before| before.is_empty() || before.ends_with('/'))
        })
    }
}

fn without_dots(name: &str) -> &str {
    let mut rest = name;
    while let Some(new) = rest.strip_prefix("../").or_else(|| rest.strip_prefix("./")) {
        rest = new;
    }
    rest
}

/// Each file that gets this list, through however many others.
fn including<'t>(texts: &'t Texts, list: &str) -> BTreeSet<&'t str> {
    let known = Known::of(texts);
    let mut by = BTreeMap::<&str, Vec<&str>>::new();
    let mut next = vec![list];
    for (path, text) in &texts.c {
        for name in includes(text) {
            match name {
                Some(name) => {
                    for included in known.ending_with(name) {
                        by.entry(included).or_default().push(path);
                    }
                }
                None => by.entry(list).or_default().push(path),
            }
        }
    }
    let mut found = BTreeSet::new();
    while let Some(path) = next.pop() {
        for includer in by.remove(path).unwrap_or_default() {
            if found.insert(includer) {
                next.push(includer);
            }
        }
    }
    found
}

/// A file the search doesn't cover, such as a `.def` or a library's header.
fn read_included(source: &Source<'_>, folder: &str, name: &str) -> Option<(String, Rc<str>)> {
    let rest = without_dots(name);
    let mut folders = vec![folder];
    folders.extend(
        folder
            .match_indices('/')
            .rev()
            .filter_map(|(at, _)| folder.get(..at)),
    );
    folders.extend(["include", "src", "", "gflib"]);
    folders.into_iter().find_map(|folder| {
        let path = match folder {
            "" => rest.to_string(),
            folder => format!("{folder}/{rest}"),
        };
        let text = source.files.read(&path).ok()??;
        Some((path, String::from_utf8_lossy(&text).into()))
    })
}
